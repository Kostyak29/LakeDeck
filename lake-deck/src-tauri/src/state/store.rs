use crate::hardware::circuitpy::{detect_circuitpy_mount, load_full_state_from_rp2040};
use crate::state::models::{
    ActionInstance, AppSettings, AppStateData, FolderNode, Page, Profile, SlotConfig, KEY_COUNT,
};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use dashmap::DashMap;
use directories::ProjectDirs;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use tempfile::NamedTempFile;
use tokio::sync::Notify;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

const MAX_BACKUPS: usize = 10;

pub struct StateStore {
    pub data_dir: PathBuf,
    pub state_path: PathBuf,
    pub backups_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub plugins_dir: PathBuf,
    pub logs_dir: PathBuf,
    state: RwLock<AppStateData>,
    /// Navigation folder stack (list of FolderNode IDs) for current active profile/page
    folder_stack: RwLock<Vec<String>>,
    /// Runtime per-context image/title overrides pushed by third-party plugins
    pub runtime_overrides: DashMap<String, RuntimeActionOverride>,
    /// Active key press states (bitmask 0..9)
    pub pressed_keys: RwLock<u16>,
    /// Signals background worker to flush local `state.json` (debounced 250ms)
    pub local_dirty: AtomicBool,
    pub local_notify: Arc<Notify>,
    /// Signals background worker to flush ALL settings to RP2040 flash (trailing 2000ms debounce)
    pub rp2040_dirty: AtomicBool,
    pub rp2040_notify: Arc<Notify>,
    /// Timestamp of latest edit (for true trailing debounce)
    pub last_edit_ms: AtomicI64,
    last_backup_ms: AtomicI64,
    cached_backups: RwLock<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeActionOverride {
    pub title: Option<String>,
    pub image_data_uri: Option<String>,
    pub badge: Option<RuntimeBadge>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RuntimeBadge {
    pub kind: String, // "ok" | "alert"
    pub expires_at_ms: i64,
}

impl StateStore {
    pub fn init() -> Result<Self> {
        let proj = ProjectDirs::from("dev", "lake", "LakeDeck")
            .ok_or_else(|| anyhow!("Could not resolve platform app data directory"))?;
        let data_dir = proj.data_local_dir().to_path_buf();
        Self::init_at_dir_with_rp2040(data_dir, true)
    }

    pub fn init_at_dir(data_dir: PathBuf) -> Result<Self> {
        Self::init_at_dir_with_rp2040(data_dir, false)
    }

    pub fn init_at_dir_with_rp2040(data_dir: PathBuf, auto_load_rp2040: bool) -> Result<Self> {
        let state_path = data_dir.join("state.json");
        let backups_dir = data_dir.join("backups");
        let assets_dir = data_dir.join("assets");
        let plugins_dir = data_dir.join("plugins");
        let logs_dir = data_dir.join("logs").join("plugins");

        for d in [&data_dir, &backups_dir, &assets_dir, &plugins_dir, &logs_dir] {
            fs::create_dir_all(d)
                .with_context(|| format!("Failed to create directory {}", d.display()))?;
        }

        let local_loaded = if state_path.exists() {
            match fs::read_to_string(&state_path)
                .ok()
                .and_then(|s| serde_json::from_str::<AppStateData>(&s).ok())
            {
                Some(data) if !data.profiles.is_empty() => Some(data),
                _ => {
                    tracing::warn!("Corrupt state.json detected, attempting backup restore");
                    Self::try_restore_latest_backup(&backups_dir)
                }
            }
        } else {
            None
        };

        let mut initial_dirty = false;
        let loaded = if auto_load_rp2040 {
            if let Some(mount) = detect_circuitpy_mount() {
                match load_full_state_from_rp2040(&mount, &assets_dir) {
                    Ok(Some(rp_state)) => {
                        tracing::info!(
                            "Loaded ALL settings from RP2040 flash ({}/lake_state.json)",
                            mount.display()
                        );
                        rp_state
                    }
                    _ => {
                        initial_dirty = true;
                        local_loaded.unwrap_or_else(AppStateData::starter_default)
                    }
                }
            } else {
                local_loaded.unwrap_or_else(AppStateData::starter_default)
            }
        } else {
            local_loaded.unwrap_or_else(AppStateData::starter_default)
        };

        let initial_backups = Self::read_backups_from_disk(&backups_dir);
        let store = Self {
            data_dir,
            state_path,
            backups_dir,
            assets_dir,
            plugins_dir,
            logs_dir,
            state: RwLock::new(loaded),
            folder_stack: RwLock::new(Vec::new()),
            runtime_overrides: DashMap::new(),
            pressed_keys: RwLock::new(0),
            local_dirty: AtomicBool::new(false),
            local_notify: Arc::new(Notify::new()),
            rp2040_dirty: AtomicBool::new(initial_dirty),
            rp2040_notify: Arc::new(Notify::new()),
            last_edit_ms: AtomicI64::new(Utc::now().timestamp_millis()),
            last_backup_ms: AtomicI64::new(0),
            cached_backups: RwLock::new(initial_backups),
        };
        store.save_atomic()?;
        if initial_dirty {
            store.rp2040_notify.notify_one();
        }
        Ok(store)
    }

    pub fn mark_rp2040_dirty(&self) {
        self.last_edit_ms.store(Utc::now().timestamp_millis(), Ordering::SeqCst);
        self.rp2040_dirty.store(true, Ordering::SeqCst);
        self.rp2040_notify.notify_one();
    }

    pub fn flush_local_if_dirty(&self) -> Result<()> {
        if self.local_dirty.swap(false, Ordering::SeqCst) {
            self.save_atomic()?;
        }
        Ok(())
    }

    /// Replace full in-memory state + local mirror WITHOUT re-marking RP2040 dirty.
    pub fn replace_state(&self, new_state: AppStateData) -> Result<()> {
        *self.state.write().unwrap() = new_state;
        self.clear_folder_stack();
        self.save_atomic()
    }

    fn try_restore_latest_backup(backups_dir: &Path) -> Option<AppStateData> {
        let mut entries: Vec<PathBuf> = fs::read_dir(backups_dir)
            .ok()?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        entries.sort();
        entries.reverse();
        for p in entries {
            if let Ok(text) = fs::read_to_string(&p) {
                if let Ok(data) = serde_json::from_str::<AppStateData>(&text) {
                    if !data.profiles.is_empty() {
                        tracing::info!("Restored state from backup {}", p.display());
                        return Some(data);
                    }
                }
            }
        }
        None
    }

    pub fn snapshot(&self) -> AppStateData {
        self.state.read().unwrap().clone()
    }

    pub fn folder_stack(&self) -> Vec<String> {
        self.folder_stack.read().unwrap().clone()
    }

    pub fn settings(&self) -> AppSettings {
        self.state.read().unwrap().settings.clone()
    }

    pub fn active_profile(&self) -> Profile {
        let st = self.state.read().unwrap();
        st.profiles
            .iter()
            .find(|p| p.id == st.active_profile_id)
            .cloned()
            .unwrap_or_else(|| st.profiles[0].clone())
    }

    pub fn active_page_index(&self) -> usize {
        let st = self.state.read().unwrap();
        let prof = st
            .profiles
            .iter()
            .find(|p| p.id == st.active_profile_id)
            .unwrap_or(&st.profiles[0]);
        st.active_page_index.min(prof.pages.len().saturating_sub(1))
    }

    pub fn pressed_mask(&self) -> u16 {
        *self.pressed_keys.read().unwrap()
    }

    pub fn set_key_pressed(&self, key_idx: u8, pressed: bool) {
        if key_idx < KEY_COUNT as u8 {
            let mut m = self.pressed_keys.write().unwrap();
            if pressed {
                *m |= 1 << key_idx;
            } else {
                *m &= !(1 << key_idx);
            }
        }
    }

    pub fn update<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut AppStateData) -> R,
    {
        let now = Utc::now().timestamp_millis();
        let result = {
            let mut guard = self.state.write().unwrap();
            let res = f(&mut guard);
            guard.saved_at_ms = now;
            res
        };
        // Non-blocking: disk & RP2040 workers flush with trailing debounce so UI is instant!
        self.last_edit_ms.store(now, Ordering::SeqCst);
        self.local_dirty.store(true, Ordering::SeqCst);
        self.local_notify.notify_one();
        self.rp2040_dirty.store(true, Ordering::SeqCst);
        self.rp2040_notify.notify_one();
        Ok(result)
    }

    /// Update state & flush debounced local `state.json` WITHOUT marking RP2040 flash dirty
    /// or pushing a live KMK config rebuild (for pure runtime navigation like switching pages).
    pub fn update_local_only<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut AppStateData) -> R,
    {
        let now = Utc::now().timestamp_millis();
        let result = {
            let mut guard = self.state.write().unwrap();
            let res = f(&mut guard);
            guard.saved_at_ms = now;
            res
        };
        self.last_edit_ms.store(now, Ordering::SeqCst);
        self.local_dirty.store(true, Ordering::SeqCst);
        self.local_notify.notify_one();
        Ok(result)
    }

    pub fn save_atomic(&self) -> Result<()> {
        let json = {
            let guard = self.state.read().unwrap();
            serde_json::to_vec(&*guard)?
        };

        // Write to NamedTempFile in the same directory so persist() is atomic (no fsync stall)
        let mut tmp = NamedTempFile::new_in(&self.data_dir)?;
        tmp.write_all(&json)?;
        tmp.persist(&self.state_path)
            .map_err(|e| anyhow!("Failed to persist state.json: {}", e))?;

        // Rotating backup at most once every 5 minutes (plus initial startup backup)
        let now_ms = Utc::now().timestamp_millis();
        let prev = self.last_backup_ms.load(Ordering::SeqCst);
        if prev == 0 || now_ms.saturating_sub(prev) >= 300_000 {
            self.last_backup_ms.store(now_ms, Ordering::SeqCst);
            let stamp = Utc::now().format("%Y%m%d-%H%M%S").to_string();
            let backup_path = self.backups_dir.join(format!("state-{stamp}.json"));
            if !backup_path.exists() {
                let _ = fs::write(&backup_path, &json);
                if let Ok(rd) = fs::read_dir(&self.backups_dir) {
                    let mut files: Vec<PathBuf> = rd
                        .filter_map(|e| e.ok().map(|x| x.path()))
                        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
                        .collect();
                    files.sort();
                    while files.len() > MAX_BACKUPS {
                        let old = files.remove(0);
                        let _ = fs::remove_file(old);
                    }
                }
                *self.cached_backups.write().unwrap() =
                    Self::read_backups_from_disk(&self.backups_dir);
            }
        }
        Ok(())
    }

    fn read_backups_from_disk(backups_dir: &Path) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(backups_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        files.sort();
        files.reverse();
        files
    }

    pub fn list_backups(&self) -> Vec<String> {
        self.cached_backups.read().unwrap().clone()
    }

    /// Resolve effective 9 slots for current profile/page/folder, applying:
    /// - Automatic Back button at slot 0 inside any folder (FreeDeck-style)
    /// - Sticky actions overlaid onto root pages (when not inside a folder)
    pub fn effective_slots(&self) -> Vec<SlotConfig> {
        let prof = self.active_profile();
        let page_idx = self.active_page_index();
        let stack = self.folder_stack();

        let base_slots: Vec<SlotConfig> = if stack.is_empty() {
            prof.pages
                .get(page_idx)
                .map(|p| p.slots.clone())
                .unwrap_or_else(|| vec![SlotConfig::Empty; KEY_COUNT])
        } else {
            let mut cur = prof.pages[page_idx].slots.as_slice();
            let mut found = None;
            for fid in &stack {
                let next = cur.iter().find_map(|s| match s {
                    SlotConfig::Folder { folder } if folder.id == *fid => Some(folder.slots.as_slice()),
                    _ => None,
                });
                if let Some(n) = next {
                    cur = n;
                    found = Some(n);
                } else {
                    break;
                }
            }
            found
                .map(|s| s.to_vec())
                .unwrap_or_else(|| vec![SlotConfig::Empty; KEY_COUNT])
        };

        let mut out = base_slots;
        while out.len() < KEY_COUNT {
            out.push(SlotConfig::Empty);
        }
        out.truncate(KEY_COUNT);

        if !stack.is_empty() {
            out[0] = SlotConfig::Action {
                action: Box::new(ActionInstance::new_builtin(
                    "builtin.back",
                    "Back",
                    "BACK",
                    "#382c1e",
                    serde_json::json!({}),
                )),
            };
        } else {
            for (idx, sticky_action) in &prof.sticky_slots {
                if *idx < KEY_COUNT {
                    out[*idx] = SlotConfig::Action {
                        action: Box::new(sticky_action.clone()),
                    };
                }
            }
        }
        out
    }

    pub fn current_breadcrumb(&self) -> Vec<(String, String)> {
        let prof = self.active_profile();
        let page_idx = self.active_page_index();
        let stack = self.folder_stack();
        let mut crumbs = Vec::new();
        let mut cur = prof
            .pages
            .get(page_idx)
            .map(|p| p.slots.as_slice())
            .unwrap_or(&[]);
        for fid in &stack {
            if let Some(folder) = cur.iter().find_map(|s| match s {
                SlotConfig::Folder { folder } if folder.id == *fid => Some(folder.as_ref()),
                _ => None,
            }) {
                crumbs.push((folder.id.clone(), folder.name.clone()));
                cur = folder.slots.as_slice();
            } else {
                break;
            }
        }
        crumbs
    }

    pub fn enter_folder(&self, folder_id: String) {
        self.folder_stack.write().unwrap().push(folder_id);
    }

    pub fn exit_folder(&self) -> bool {
        self.folder_stack.write().unwrap().pop().is_some()
    }

    pub fn clear_folder_stack(&self) {
        self.folder_stack.write().unwrap().clear();
    }

    pub fn switch_profile(&self, profile_id: &str) -> Result<Profile> {
        let prof = self.update(|st| {
            if st.profiles.iter().any(|p| p.id == profile_id) {
                st.active_profile_id = profile_id.to_string();
                st.active_page_index = 0;
                true
            } else {
                false
            }
        })?;
        if !prof {
            return Err(anyhow!("Profile not found: {profile_id}"));
        }
        self.clear_folder_stack();
        Ok(self.active_profile())
    }

    pub fn switch_page(&self, page_index: usize) -> Result<usize> {
        let new_idx = self.update_local_only(|st| {
            let prof = st
                .profiles
                .iter()
                .find(|p| p.id == st.active_profile_id)
                .unwrap_or(&st.profiles[0]);
            let clamped = page_index.min(prof.pages.len().saturating_sub(1));
            st.active_page_index = clamped;
            clamped
        })?;
        self.clear_folder_stack();
        Ok(new_idx)
    }

    pub fn with_active_slots_mut<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut Vec<SlotConfig>) -> R,
    {
        let stack = self.folder_stack();
        self.update(|st| {
            let active_id = st.active_profile_id.clone();
            let page_idx = st.active_page_index;
            let prof = st
                .profiles
                .iter_mut()
                .find(|p| p.id == active_id)
                .expect("active profile exists");
            let p_idx = page_idx.min(prof.pages.len().saturating_sub(1));
            fn descend_and_apply<F, R>(slots: &mut Vec<SlotConfig>, stack: &[String], f: F) -> R
            where
                F: FnOnce(&mut Vec<SlotConfig>) -> R,
            {
                if let Some((fid, rest)) = stack.split_first() {
                    if let Some(idx) = slots.iter().position(|s| match s {
                        SlotConfig::Folder { folder } => folder.id == *fid,
                        _ => false,
                    }) {
                        if let SlotConfig::Folder { folder } = &mut slots[idx] {
                            return descend_and_apply(&mut folder.slots, rest, f);
                        }
                    }
                }
                while slots.len() < KEY_COUNT {
                    slots.push(SlotConfig::Empty);
                }
                f(slots)
            }
            descend_and_apply(&mut prof.pages[p_idx].slots, &stack, f)
        })
    }

    pub fn set_slot(&self, slot_index: usize, slot: SlotConfig) -> Result<()> {
        if slot_index >= KEY_COUNT {
            return Err(anyhow!("Slot index out of range: {slot_index}"));
        }
        let stack = self.folder_stack();
        if !stack.is_empty() && slot_index == 0 {
            return Err(anyhow!("Slot 1 inside a folder is reserved for Back"));
        }
        // If user clears or replaces a sticky slot at root, clear sticky flag only if requested via set_sticky
        self.with_active_slots_mut(|slots| {
            slots[slot_index] = slot;
        })
    }

    pub fn swap_slots(&self, from: usize, to: usize) -> Result<()> {
        if from >= KEY_COUNT || to >= KEY_COUNT || from == to {
            return Ok(());
        }
        let stack = self.folder_stack();
        if !stack.is_empty() && (from == 0 || to == 0) {
            return Err(anyhow!("Slot 1 inside a folder is reserved for Back"));
        }
        self.with_active_slots_mut(|slots| {
            slots.swap(from, to);
        })
    }

    pub fn toggle_sticky(&self, slot_index: usize) -> Result<bool> {
        if slot_index >= KEY_COUNT {
            return Err(anyhow!("Slot out of range"));
        }
        let effective = self.effective_slots();
        let action_opt = match &effective[slot_index] {
            SlotConfig::Action { action } => Some((**action).clone()),
            _ => None,
        };
        self.update(|st| {
            let active_id = st.active_profile_id.clone();
            let prof = st
                .profiles
                .iter_mut()
                .find(|p| p.id == active_id)
                .unwrap();
            match prof.sticky_slots.entry(slot_index) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    e.remove();
                    false
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    if let Some(act) = action_opt {
                        e.insert(act);
                        true
                    } else {
                        false
                    }
                }
            }
        })
    }

    pub fn create_folder_at(&self, slot_index: usize, name: &str) -> Result<FolderNode> {
        let folder = FolderNode::new(name);
        self.set_slot(
            slot_index,
            SlotConfig::Folder {
                folder: Box::new(folder.clone()),
            },
        )?;
        Ok(folder)
    }

    pub fn find_action_by_context(&self, context_id: &str) -> Option<ActionInstance> {
        let st = self.state.read().unwrap();
        for p in &st.profiles {
            for a in [
                p.encoder.plugin_action.as_ref(),
                p.encoder.left.as_ref(),
                p.encoder.right.as_ref(),
                p.encoder.press.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                if a.id == context_id {
                    return Some(a.clone());
                }
            }
            for act in p.sticky_slots.values() {
                if act.id == context_id {
                    return Some(act.clone());
                }
            }
            for page in &p.pages {
                if let Some(a) = find_action_in_slots(&page.slots, context_id) {
                    return Some(a);
                }
            }
        }
        None
    }

    pub fn update_action_by_context<F>(&self, context_id: &str, f: F) -> Result<bool>
    where
        F: FnMut(&mut ActionInstance),
    {
        self.update(|st| {
            let mut f = f;
            for p in &mut st.profiles {
                for a in [
                    p.encoder.plugin_action.as_mut(),
                    p.encoder.left.as_mut(),
                    p.encoder.right.as_mut(),
                    p.encoder.press.as_mut(),
                ]
                .into_iter()
                .flatten()
                {
                    if a.id == context_id {
                        f(a);
                        return true;
                    }
                }
                if let Some(a) = p.sticky_slots.values_mut().find(|a| a.id == context_id) {
                    f(a);
                    return true;
                }
                for page in &mut p.pages {
                    if update_action_in_slots(&mut page.slots, context_id, &mut f) {
                        return true;
                    }
                }
            }
            false
        })
    }

    pub fn get_global_settings(&self, plugin_uuid: &str) -> Value {
        self.state
            .read()
            .unwrap()
            .plugin_global_settings
            .get(plugin_uuid)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}))
    }

    pub fn set_global_settings(&self, plugin_uuid: &str, settings: Value) -> Result<()> {
        self.update(|st| {
            st.plugin_global_settings
                .insert(plugin_uuid.to_string(), settings);
        })
    }

    /// Copy an external media/audio file into managed assets dir so profiles remain portable.
    pub fn import_asset_file(&self, src_path: &Path) -> Result<PathBuf> {
        let ext = src_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin");
        let name = format!("{}.{}", Uuid::new_v4(), ext);
        let dest = self.assets_dir.join(name);
        fs::copy(src_path, &dest)
            .with_context(|| format!("Failed to copy asset {}", src_path.display()))?;
        Ok(dest)
    }

    /// Export a profile and all referenced local media/audio assets into a single `.lakeprofile` ZIP.
    pub fn export_profile_zip(&self, profile_id: &str, dest_zip: &Path) -> Result<()> {
        let mut profile = self
            .snapshot()
            .profiles
            .into_iter()
            .find(|p| p.id == profile_id)
            .ok_or_else(|| anyhow!("Profile not found"))?;

        let mut asset_map: Vec<(String, String)> = Vec::new(); // (orig_path, zip_entry_name)
        collect_and_rewrite_assets(&mut profile, &mut asset_map);

        let file = File::create(dest_zip)?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        for (orig, entry) in &asset_map {
            if let Ok(bytes) = fs::read(orig) {
                zip.start_file(format!("assets/{entry}"), opts)?;
                zip.write_all(&bytes)?;
            }
        }
        let prof_json = serde_json::to_vec_pretty(&profile)?;
        zip.start_file("profile.json", opts)?;
        zip.write_all(&prof_json)?;
        zip.finish()?;
        Ok(())
    }

    /// Import a `.lakeprofile` ZIP archive and remap bundled assets into managed `assets_dir`.
    pub fn import_profile_zip(&self, src_zip: &Path) -> Result<Profile> {
        let file = File::open(src_zip)?;
        let mut archive = ZipArchive::new(file)?;
        let mut profile_json = String::new();
        {
            let mut pf = archive.by_name("profile.json")?;
            pf.read_to_string(&mut profile_json)?;
        }
        let mut profile: Profile = serde_json::from_str(&profile_json)?;
        profile.id = Uuid::new_v4().to_string();

        let mut remapped: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let name = entry.name().to_string();
            if let Some(rel) = name.strip_prefix("assets/") {
                if rel.is_empty() || rel.contains("..") || rel.contains('/') || rel.contains('\\') {
                    continue;
                }
                let ext = Path::new(rel)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("bin");
                let new_name = format!("{}.{}", Uuid::new_v4(), ext);
                let out_path = self.assets_dir.join(&new_name);
                let mut out_file = File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out_file)?;
                remapped.insert(format!("asset://{rel}"), out_path.to_string_lossy().to_string());
            }
        }
        apply_asset_remap(&mut profile, &remapped);

        self.update(|st| {
            st.profiles.push(profile.clone());
            st.active_profile_id = profile.id.clone();
            st.active_page_index = 0;
        })?;
        self.clear_folder_stack();
        Ok(profile)
    }

    pub fn add_page(&self, name: &str) -> Result<usize> {
        let idx = self.update(|st| {
            let active_id = st.active_profile_id.clone();
            let prof = st
                .profiles
                .iter_mut()
                .find(|p| p.id == active_id)
                .unwrap();
            prof.pages.push(Page::new(name));
            st.active_page_index = prof.pages.len() - 1;
            st.active_page_index
        })?;
        self.clear_folder_stack();
        Ok(idx)
    }

    pub fn delete_page(&self, page_idx: usize) -> Result<usize> {
        let idx = self.update(|st| {
            let active_id = st.active_profile_id.clone();
            let prof = st
                .profiles
                .iter_mut()
                .find(|p| p.id == active_id)
                .unwrap();
            if prof.pages.len() > 1 && page_idx < prof.pages.len() {
                prof.pages.remove(page_idx);
            }
            st.active_page_index = st.active_page_index.min(prof.pages.len() - 1);
            st.active_page_index
        })?;
        self.clear_folder_stack();
        Ok(idx)
    }

    pub fn rename_page(&self, page_idx: usize, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        self.update(|st| {
            let active_id = st.active_profile_id.clone();
            if let Some(prof) = st.profiles.iter_mut().find(|p| p.id == active_id) {
                if let Some(pg) = prof.pages.get_mut(page_idx) {
                    pg.name = trimmed.to_string();
                }
            }
        })
    }
}

fn find_action_in_slots(slots: &[SlotConfig], id: &str) -> Option<ActionInstance> {
    for s in slots {
        match s {
            SlotConfig::Action { action } => {
                if action.id == id {
                    return Some((**action).clone());
                }
                if let Some(ref lp) = action.long_press {
                    if lp.id == id {
                        return Some((**lp).clone());
                    }
                }
            }
            SlotConfig::Folder { folder } => {
                if let Some(a) = find_action_in_slots(&folder.slots, id) {
                    return Some(a);
                }
            }
            _ => {}
        }
    }
    None
}

fn update_action_in_slots<F>(slots: &mut [SlotConfig], id: &str, f: &mut F) -> bool
where
    F: FnMut(&mut ActionInstance),
{
    for s in slots {
        match s {
            SlotConfig::Action { action } => {
                if action.id == id {
                    f(action);
                    return true;
                }
                if let Some(ref mut lp) = action.long_press {
                    if lp.id == id {
                        f(lp);
                        return true;
                    }
                }
            }
            SlotConfig::Folder { folder } => {
                if update_action_in_slots(&mut folder.slots, id, f) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn rewrite_opt_path(opt: &mut Option<String>, map: &mut Vec<(String, String)>) {
    if let Some(path) = opt.as_ref() {
        if !path.is_empty() && !path.starts_with("data:") && Path::new(path).exists() {
            let entry = if let Some((_, e)) = map.iter().find(|(o, _)| o == path) {
                e.clone()
            } else {
                let ext = Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("bin");
                let e = format!("{}.{}", map.len(), ext);
                map.push((path.clone(), e.clone()));
                e
            };
            *opt = Some(format!("asset://{entry}"));
        }
    }
}

fn collect_action_assets(action: &mut ActionInstance, map: &mut Vec<(String, String)>) {
    for vis in &mut action.states {
        rewrite_opt_path(&mut vis.image_path, map);
    }
    if let Some(p) = action.settings.get("path").and_then(|v| v.as_str()).map(String::from) {
        let mut opt = Some(p);
        rewrite_opt_path(&mut opt, map);
        if let Some(new_p) = opt {
            action.settings["path"] = Value::String(new_p);
        }
    }
    if let Some(ref mut lp) = action.long_press {
        collect_action_assets(lp, map);
    }
}

fn collect_slots_assets(slots: &mut [SlotConfig], map: &mut Vec<(String, String)>) {
    for s in slots {
        match s {
            SlotConfig::Action { action } => collect_action_assets(action, map),
            SlotConfig::Folder { folder } => {
                rewrite_opt_path(&mut folder.visual.image_path, map);
                collect_slots_assets(&mut folder.slots, map);
            }
            SlotConfig::Empty => {}
        }
    }
}

fn collect_and_rewrite_assets(profile: &mut Profile, map: &mut Vec<(String, String)>) {
    rewrite_opt_path(&mut profile.oled.media_path, map);
    rewrite_opt_path(&mut profile.oled.screensaver_media_path, map);
    for page in &mut profile.pages {
        rewrite_opt_path(&mut page.wallpaper.image_path, map);
        collect_slots_assets(&mut page.slots, map);
    }
    for act in profile.sticky_slots.values_mut() {
        for vis in &mut act.states {
            rewrite_opt_path(&mut vis.image_path, map);
        }
    }
}

fn remap_opt_path(opt: &mut Option<String>, map: &std::collections::HashMap<String, String>) {
    if let Some(p) = opt.as_ref() {
        if let Some(mapped) = map.get(p) {
            *opt = Some(mapped.clone());
        }
    }
}

fn remap_action_assets(action: &mut ActionInstance, map: &std::collections::HashMap<String, String>) {
    for vis in &mut action.states {
        remap_opt_path(&mut vis.image_path, map);
    }
    if let Some(p) = action.settings.get("path").and_then(|v| v.as_str()) {
        if let Some(mapped) = map.get(p) {
            action.settings["path"] = Value::String(mapped.clone());
        }
    }
    if let Some(ref mut lp) = action.long_press {
        remap_action_assets(lp, map);
    }
}

fn remap_slots_assets(slots: &mut [SlotConfig], map: &std::collections::HashMap<String, String>) {
    for s in slots {
        match s {
            SlotConfig::Action { action } => remap_action_assets(action, map),
            SlotConfig::Folder { folder } => {
                remap_opt_path(&mut folder.visual.image_path, map);
                remap_slots_assets(&mut folder.slots, map);
            }
            SlotConfig::Empty => {}
        }
    }
}

fn apply_asset_remap(profile: &mut Profile, map: &std::collections::HashMap<String, String>) {
    remap_opt_path(&mut profile.oled.media_path, map);
    remap_opt_path(&mut profile.oled.screensaver_media_path, map);
    for page in &mut profile.pages {
        remap_opt_path(&mut page.wallpaper.image_path, map);
        remap_slots_assets(&mut page.slots, map);
    }
    for act in profile.sticky_slots.values_mut() {
        for vis in &mut act.states {
            remap_opt_path(&mut vis.image_path, map);
        }
    }
}

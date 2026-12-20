use crate::hardware::protocol::{Rp2040StorageInfo, OLED_FRAME_BYTES};
use crate::media::dither::encode_bmp_1bit;
use crate::state::models::{ActionInstance, AppStateData, Profile, RgbMode, SlotConfig, KEY_COUNT};
use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const RP2040_STATE_FILE: &str = "lake_state.json";
pub const RP2040_ASSETS_DIR: &str = "lake_assets";
pub const RP2040_URI_PREFIX: &str = "rp2040://lake_assets/";
pub const MIN_FREE_BYTES: u64 = 64 * 1024;
pub const MAX_SINGLE_ASSET_BYTES: u64 = 128 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Rp2040SyncReport {
    pub free_kb: u64,
    pub state_bytes: usize,
    pub assets_synced: usize,
    pub skipped_large_assets: usize,
}

pub fn detect_circuitpy_mount() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from("/Volumes/CIRCUITPY");
        if p.exists() && p.is_dir() {
            return Some(p);
        }
    }
    #[cfg(target_os = "linux")]
    {
        for base in ["/media", "/run/media"] {
            if let Ok(rd) = fs::read_dir(base) {
                for entry in rd.flatten() {
                    let cand = entry.path().join("CIRCUITPY");
                    if cand.exists() {
                        return Some(cand);
                    }
                    if entry.file_name() == "CIRCUITPY" {
                        return Some(entry.path());
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        const DRIVE_REMOVABLE: u32 = 2;

        for letter in b'D'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            let wide: Vec<u16> = std::ffi::OsStr::new(&root)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if unsafe { GetDriveTypeW(wide.as_ptr()) } != DRIVE_REMOVABLE {
                continue;
            }
            let p = PathBuf::from(&root);
            if p.join("boot_out.txt").exists() && p.join("code.py").exists() {
                return Some(p);
            }
        }
    }
    None
}

fn query_fs_space(mount: &Path) -> (u64, u64) {
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("df")
            .args(["-k"])
            .arg(mount)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().nth(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 4 {
                    let total_kb = cols[1].parse::<u64>().unwrap_or(0);
                    let avail_kb = cols[3].parse::<u64>().unwrap_or(0);
                    return (avail_kb * 1024, total_kb * 1024);
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        let wide: Vec<u16> = mount
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok != 0 {
            return (free_avail, total_bytes);
        }
    }
    let _ = mount;
    (0, 0)
}

pub fn query_storage_info(mount: &Path, last_sync_ms: Option<i64>) -> Rp2040StorageInfo {
    let available = mount.exists() && mount.is_dir();
    if !available {
        return Rp2040StorageInfo::default();
    }
    let (free_bytes, total_bytes) = query_fs_space(mount);
    let assets_dir = mount.join(RP2040_ASSETS_DIR);
    let assets_count = fs::read_dir(&assets_dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    !name.starts_with("._") && e.path().is_file()
                })
                .count()
        })
        .unwrap_or(0);

    Rp2040StorageInfo {
        available: true,
        mount_path: Some(mount.to_string_lossy().to_string()),
        has_saved_state: mount.join(RP2040_STATE_FILE).exists(),
        free_bytes,
        total_bytes,
        last_sync_ms,
        assets_count,
    }
}

pub fn translate_combo_to_kmk(combo: &str) -> String {
    let mut parts = Vec::new();
    for raw in combo.split('+') {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_ascii_lowercase();
        let mapped: String = match lower.as_str() {
            "cmdorctrl" => {
                #[cfg(target_os = "macos")]
                {
                    "LGUI".to_string()
                }
                #[cfg(not(target_os = "macos"))]
                {
                    "LCTRL".to_string()
                }
            }
            "ctrl" | "control" | "lctrl" => "LCTRL".to_string(),
            "rctrl" => "RCTRL".to_string(),
            "cmd" | "meta" | "super" | "gui" | "lgui" | "win" => "LGUI".to_string(),
            "rgui" => "RGUI".to_string(),
            "shift" | "lshift" => "LSHIFT".to_string(),
            "rshift" => "RSHIFT".to_string(),
            "alt" | "option" | "lalt" => "LALT".to_string(),
            "ralt" => "RALT".to_string(),
            "space" | "spc" => "SPC".to_string(),
            "enter" | "return" => "ENTER".to_string(),
            "escape" | "esc" => "ESC".to_string(),
            "backspace" | "bspc" => "BSPC".to_string(),
            "delete" | "del" => "DEL".to_string(),
            "tab" => "TAB".to_string(),
            "slash" | "/" => "SLSH".to_string(),
            "minus" | "-" => "MINS".to_string(),
            "equal" | "equals" | "=" => "EQL".to_string(),
            "comma" | "," => "COMM".to_string(),
            "period" | "dot" | "." => "DOT".to_string(),
            "arrowup" | "up" => "UP".to_string(),
            "arrowdown" | "down" => "DOWN".to_string(),
            "arrowleft" | "left" => "LEFT".to_string(),
            "arrowright" | "right" => "RIGHT".to_string(),
            "home" => "HOME".to_string(),
            "end" => "END".to_string(),
            "pageup" | "pgup" => "PGUP".to_string(),
            "pagedown" | "pgdn" => "PGDN".to_string(),
            other if other.len() == 1 => {
                let ch = other.chars().next().unwrap();
                if ch.is_ascii_digit() {
                    format!("N{ch}")
                } else if ch.is_ascii_alphabetic() {
                    ch.to_ascii_uppercase().to_string()
                } else {
                    "NO".to_string()
                }
            }
            other if other.starts_with('f') && other[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
                other.to_ascii_uppercase()
            }
            _ => "NO".to_string(),
        };
        if mapped != "NO" {
            parts.push(mapped);
        }
    }
    if parts.is_empty() {
        "NO".to_string()
    } else {
        parts.join("+")
    }
}

fn translate_action_to_kmk(
    action: Option<&ActionInstance>,
    current_layer: usize,
    total_layers: usize,
) -> Value {
    let Some(a) = action else {
        return json!({"label": "", "type": "key", "value": "NO"});
    };
    let label: String = a.current_visual().title.chars().take(5).collect();
    match a.action_uuid.as_str() {
        "builtin.hotkey" => {
            let combo = a.settings.get("combo").and_then(|v| v.as_str()).unwrap_or("NO");
            let val = translate_combo_to_kmk(combo);
            let ty = if val.contains('+') { "combo" } else { "key" };
            json!({"label": label, "type": ty, "value": val})
        }
        "builtin.text" => {
            let txt = a.settings.get("text").and_then(|v| v.as_str()).unwrap_or("");
            json!({"label": label, "type": "macro", "value": txt})
        }
        "builtin.media" => {
            let cmd = a.settings.get("command").and_then(|v| v.as_str()).unwrap_or("");
            let val = match cmd {
                "play_pause" => "MPLY",
                "next" => "MNXT",
                "prev" => "MPRV",
                "stop" => "MSTP",
                "mute" => "MUTE",
                "vol_up" => "VOLU",
                "vol_down" => "VOLD",
                _ => "NO",
            };
            json!({"label": label, "type": "key", "value": val})
        }
        "builtin.switch_page" => {
            let count = total_layers.max(1);
            let mode = a.settings.get("mode").and_then(|v| v.as_str()).unwrap_or("next");
            let target = match mode {
                "prev" => (current_layer + count - 1) % count,
                "specific" => a.settings.get("page").and_then(|v| v.as_u64()).unwrap_or(0) as usize % count,
                _ => (current_layer + 1) % count,
            };
            json!({"label": label, "type": "layer", "value": target.to_string()})
        }
        "builtin.hardware_rgb" => {
            let cmd = a.settings.get("command").and_then(|v| v.as_str()).unwrap_or("toggle");
            let val = match cmd {
                "toggle" => "RGB_TOG",
                "set_mode" => match a.settings.get("mode").and_then(|v| v.as_str()).unwrap_or("breathing") {
                    "static" => "RGB_MODE_PLAIN",
                    "swirl" => "RGB_MODE_SWIRL",
                    "rainbow" => "RGB_MODE_RAINBOW",
                    "breathing_rainbow" => "RGB_MODE_BREATHE_RAINBOW",
                    _ => "RGB_MODE_BREATHE",
                },
                "brightness_delta" => {
                    if a.settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(15) >= 0 {
                        "RGB_VAI"
                    } else {
                        "RGB_VAD"
                    }
                }
                _ => "RGB_TOG",
            };
            json!({"label": label, "type": "key", "value": val})
        }
        _ => json!({"label": label, "type": "key", "value": "NO"}),
    }
}

fn translate_encoder_kc(action: Option<&ActionInstance>, total_layers: usize) -> String {
    let val = translate_action_to_kmk(action, 0, total_layers);
    val.get("value").and_then(|v| v.as_str()).unwrap_or("NO").to_string()
}

pub fn build_kmk_config_json(profile: &Profile, led_count: u8) -> Value {
    let rgb_mode = match profile.rgb.mode {
        RgbMode::Static => "static",
        RgbMode::Breathing => "breathing",
        RgbMode::Swirl => "swirl",
        RgbMode::Rainbow => "rainbow",
        RgbMode::BreathingRainbow => "breathing_rainbow",
        RgbMode::Knight => "knight",
        RgbMode::DualGradient => "dual_gradient",
        RgbMode::Comet => "comet",
    };
    let oled_mode = match profile.oled.mode {
        crate::state::models::OledMode::CustomText => "text",
        crate::state::models::OledMode::Media => "image",
        _ => "auto",
    };
    let total_layers = profile.pages.len().max(1);

    let layers: Vec<Value> = profile
        .pages
        .iter()
        .enumerate()
        .map(|(li, page)| {
            let keys: Vec<Value> = (0..KEY_COUNT)
                .map(|i| {
                    if let Some(sticky) = profile.sticky_slots.get(&i) {
                        return translate_action_to_kmk(Some(sticky), li, total_layers);
                    }
                    match page.slots.get(i) {
                        Some(SlotConfig::Action { action }) => {
                            translate_action_to_kmk(Some(action), li, total_layers)
                        }
                        Some(SlotConfig::Folder { folder }) => {
                            let lbl: String = folder.name.chars().take(5).collect();
                            json!({"label": format!("[{lbl}]"), "type": "key", "value": "NO"})
                        }
                        _ => json!({"label": "", "type": "key", "value": "NO"}),
                    }
                })
                .collect();
            json!({
                "name": page.name.chars().take(10).collect::<String>(),
                "keys": keys,
                "encoder": {
                    "left": translate_encoder_kc(profile.encoder.left.as_ref(), total_layers),
                    "right": translate_encoder_kc(profile.encoder.right.as_ref(), total_layers),
                    "press": translate_encoder_kc(profile.encoder.press.as_ref(), total_layers),
                }
            })
        })
        .collect();

    json!({
        "rgb": {
            "enabled": profile.rgb.enabled,
            "mode": rgb_mode,
            "hue": profile.rgb.hue,
            "sat": profile.rgb.sat,
            "val": profile.rgb.clamped_val(),
            "speed": profile.rgb.clamped_speed(),
            "reverse": profile.rgb.reverse,
            "reactive_flash": profile.rgb.reactive_flash,
            "breathe_center": profile.rgb.breathe_center.clamp(10, 27),
            "effect_length": profile.rgb.effect_length.clamp(1, 12),
            "hue2": profile.rgb.hue2,
            "sat2": profile.rgb.sat2,
            "led_count": led_count.clamp(1, 64),
        },
        "oled": {
            "mode": oled_mode,
            "flip": profile.oled.flip,
            "brightness": profile.oled.brightness.clamp(5, 100),
            "header": profile.oled.header,
            "smart_header": profile.oled.smart_grid_header,
            "lines": profile.oled.lines,
        },
        "layers": layers,
    })
}

/// Write only when bytes actually changed; avoid sync_all() so macOS doesn't block in U+ state.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(false);
        }
    }
    fs::write(path, bytes).with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(true)
}

/// Write `lake_state.json` onto RP2040 QSPI flash ONLY when semantic content changed,
/// ignoring volatile fields like `saved_at_ms` and `active_page_index` so page switches
/// or timestamp bumps never trigger CPU-halting flash sector erases.
fn write_state_if_changed(path: &Path, new_bytes: &[u8]) -> Result<bool> {
    if let Ok(existing_bytes) = fs::read(path) {
        if existing_bytes == new_bytes {
            return Ok(false);
        }
        if let (Ok(mut old_val), Ok(mut new_val)) = (
            serde_json::from_slice::<Value>(&existing_bytes),
            serde_json::from_slice::<Value>(new_bytes),
        ) {
            if let (Some(om), Some(nm)) = (old_val.as_object_mut(), new_val.as_object_mut()) {
                om.remove("saved_at_ms");
                nm.remove("saved_at_ms");
                om.remove("active_page_index");
                nm.remove("active_page_index");
                if om == nm {
                    return Ok(false);
                }
            }
        }
    }
    fs::write(path, new_bytes).with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(true)
}

struct MirrorCtx<'a> {
    assets_dir: &'a Path,
    referenced: HashSet<String>,
    free_budget: u64,
    synced: usize,
    skipped_large: usize,
}

impl<'a> MirrorCtx<'a> {
    fn mirror_opt_path(&mut self, opt: &mut Option<String>) {
        let Some(orig) = opt.clone() else {
            return;
        };
        if orig.is_empty() || orig.starts_with("data:") {
            return;
        }
        if let Some(fname) = orig.strip_prefix(RP2040_URI_PREFIX) {
            self.referenced.insert(fname.to_string());
            return;
        }
        let src = Path::new(&orig);
        if !src.exists() || !src.is_file() {
            return;
        }
        let Some(fname) = src.file_name().and_then(|n| n.to_str()).map(String::from) else {
            return;
        };
        let Ok(meta) = fs::metadata(src) else {
            return;
        };
        let size = meta.len();
        if size > MAX_SINGLE_ASSET_BYTES {
            self.skipped_large += 1;
            return;
        }
        let dest = self.assets_dir.join(&fname);
        let already_same = fs::metadata(&dest).is_ok_and(|dm| dm.len() == size);
        if already_same {
            self.referenced.insert(fname.clone());
            *opt = Some(format!("{RP2040_URI_PREFIX}{fname}"));
            return;
        }
        // Keep MIN_FREE_BYTES safety margin on RP2040 flash (ignore budget check if fs query returned 0)
        if self.free_budget > 0 && self.free_budget.saturating_sub(size) < MIN_FREE_BYTES {
            self.skipped_large += 1;
            return;
        }
        if fs::create_dir_all(self.assets_dir).is_ok() && fs::copy(src, &dest).is_ok() {
            if self.free_budget > size {
                self.free_budget -= size;
            }
            self.synced += 1;
            self.referenced.insert(fname.clone());
            *opt = Some(format!("{RP2040_URI_PREFIX}{fname}"));
        }
    }

    fn walk_slots(&mut self, slots: &mut [SlotConfig]) {
        for s in slots {
            match s {
                SlotConfig::Action { action } => {
                    for vis in &mut action.states {
                        self.mirror_opt_path(&mut vis.image_path);
                    }
                    if let Some(lp) = action.long_press.as_deref_mut() {
                        for vis in &mut lp.states {
                            self.mirror_opt_path(&mut vis.image_path);
                        }
                    }
                }
                SlotConfig::Folder { folder } => {
                    self.mirror_opt_path(&mut folder.visual.image_path);
                    self.walk_slots(&mut folder.slots);
                }
                SlotConfig::Empty => {}
            }
        }
    }

    fn walk_state(&mut self, state: &mut AppStateData) {
        for prof in &mut state.profiles {
            self.mirror_opt_path(&mut prof.oled.media_path);
            self.mirror_opt_path(&mut prof.oled.screensaver_media_path);
            for page in &mut prof.pages {
                self.mirror_opt_path(&mut page.wallpaper.image_path);
                self.walk_slots(&mut page.slots);
            }
            for act in prof.sticky_slots.values_mut() {
                for vis in &mut act.states {
                    self.mirror_opt_path(&mut vis.image_path);
                }
            }
        }
    }
}

/// Save ALL LAKE Deck settings + portable assets + standalone KMK config.json + oled.bmp onto RP2040 flash.
pub fn save_full_state_to_rp2040(
    mount: &Path,
    state: &AppStateData,
    active_profile: &Profile,
    oled_frame: &[u8; OLED_FRAME_BYTES],
) -> Result<Rp2040SyncReport> {
    if !mount.exists() {
        return Err(anyhow!("CIRCUITPY mount not found at {}", mount.display()));
    }
    let (free_bytes, _) = query_fs_space(mount);
    let assets_dir = mount.join(RP2040_ASSETS_DIR);

    let mut portable = state.clone();
    let mut ctx = MirrorCtx {
        assets_dir: &assets_dir,
        referenced: HashSet::new(),
        free_budget: free_bytes,
        synced: 0,
        skipped_large: 0,
    };
    ctx.walk_state(&mut portable);

    // Prune orphaned assets on RP2040 flash
    if assets_dir.exists() {
        if let Ok(rd) = fs::read_dir(&assets_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if !fname.starts_with("._") && !ctx.referenced.contains(&fname) {
                        let _ = fs::remove_file(p);
                    }
                }
            }
        }
    }

    // Compact JSON saves precious RP2040 flash bytes; skip erase/write if only volatile fields changed
    let state_bytes = serde_json::to_vec(&portable)?;
    write_state_if_changed(&mount.join(RP2040_STATE_FILE), &state_bytes)?;

    // Keep standalone KMK config.json synced
    let kmk_cfg = build_kmk_config_json(active_profile, state.settings.led_count);
    let kmk_bytes = serde_json::to_vec(&kmk_cfg)?;
    write_if_changed(&mount.join("config.json"), &kmk_bytes)?;

    // Only rewrite oled.bmp when standalone OLED image mode uses it (or missing on first setup)
    let bmp_path = mount.join("oled.bmp");
    if active_profile.oled.mode == crate::state::models::OledMode::Media || !bmp_path.exists() {
        let bmp = encode_bmp_1bit(oled_frame);
        write_if_changed(&bmp_path, &bmp)?;
    }

    let (after_free, _) = query_fs_space(mount);
    Ok(Rp2040SyncReport {
        free_kb: after_free / 1024,
        state_bytes: state_bytes.len(),
        assets_synced: ctx.synced,
        skipped_large_assets: ctx.skipped_large,
    })
}

fn restore_opt_path(opt: &mut Option<String>, rp_assets_dir: &Path, local_assets_dir: &Path) {
    let Some(val) = opt.clone() else {
        return;
    };
    if let Some(fname) = val.strip_prefix(RP2040_URI_PREFIX) {
        if fname.contains("..") || fname.contains('/') || fname.contains('\\') {
            return;
        }
        let src = rp_assets_dir.join(fname);
        let dst = local_assets_dir.join(fname);
        if src.exists() && !dst.exists() {
            let _ = fs::create_dir_all(local_assets_dir);
            let _ = fs::copy(&src, &dst);
        }
        *opt = Some(dst.to_string_lossy().to_string());
    }
}

fn restore_slots(slots: &mut [SlotConfig], rp_assets_dir: &Path, local_assets_dir: &Path) {
    for s in slots {
        match s {
            SlotConfig::Action { action } => {
                for vis in &mut action.states {
                    restore_opt_path(&mut vis.image_path, rp_assets_dir, local_assets_dir);
                }
                if let Some(lp) = action.long_press.as_deref_mut() {
                    for vis in &mut lp.states {
                        restore_opt_path(&mut vis.image_path, rp_assets_dir, local_assets_dir);
                    }
                }
            }
            SlotConfig::Folder { folder } => {
                restore_opt_path(&mut folder.visual.image_path, rp_assets_dir, local_assets_dir);
                restore_slots(&mut folder.slots, rp_assets_dir, local_assets_dir);
            }
            SlotConfig::Empty => {}
        }
    }
}

/// Load full AppStateData from RP2040 flash if `lake_state.json` exists, caching assets locally.
pub fn load_full_state_from_rp2040(
    mount: &Path,
    local_assets_dir: &Path,
) -> Result<Option<AppStateData>> {
    let state_path = mount.join(RP2040_STATE_FILE);
    if !state_path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&state_path)
        .with_context(|| format!("Failed to read {}", state_path.display()))?;
    let mut state: AppStateData = serde_json::from_str(&raw)
        .with_context(|| format!("Invalid JSON in {}", state_path.display()))?;
    if state.profiles.is_empty() {
        return Ok(None);
    }

    let rp_assets_dir = mount.join(RP2040_ASSETS_DIR);
    for prof in &mut state.profiles {
        restore_opt_path(&mut prof.oled.media_path, &rp_assets_dir, local_assets_dir);
        restore_opt_path(&mut prof.oled.screensaver_media_path, &rp_assets_dir, local_assets_dir);
        for page in &mut prof.pages {
            restore_opt_path(&mut page.wallpaper.image_path, &rp_assets_dir, local_assets_dir);
            restore_slots(&mut page.slots, &rp_assets_dir, local_assets_dir);
        }
        for act in prof.sticky_slots.values_mut() {
            for vis in &mut act.states {
                restore_opt_path(&mut vis.image_path, &rp_assets_dir, local_assets_dir);
            }
        }
    }
    Ok(Some(state))
}

pub fn sync_profile_to_circuitpy(
    mount: &Path,
    profile: &Profile,
    oled_frame: &[u8; OLED_FRAME_BYTES],
) -> Result<()> {
    if !mount.exists() {
        return Err(anyhow!("CIRCUITPY mount not found at {}", mount.display()));
    }
    let cfg = build_kmk_config_json(profile, 24);
    let json_bytes = serde_json::to_vec(&cfg)?;
    write_if_changed(&mount.join("config.json"), &json_bytes)?;
    let bmp = encode_bmp_1bit(oled_frame);
    write_if_changed(&mount.join("oled.bmp"), &bmp)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareZipEntry {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareZipPreview {
    pub archive_path: String,
    pub valid: bool,
    pub stripped_prefix: Option<String>,
    pub files: Vec<FirmwareZipEntry>,
    pub skipped_protected: Vec<String>,
    pub total_bytes: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareFlashReport {
    pub files_written: usize,
    pub bytes_written: u64,
    pub backup_path: Option<String>,
    pub reboot_triggered: bool,
    pub message: String,
}

fn is_protected_user_path(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower == RP2040_STATE_FILE
        || lower == "config.json"
        || lower == "oled.bmp"
        || lower.starts_with(&format!("{RP2040_ASSETS_DIR}/"))
        || lower == RP2040_ASSETS_DIR
}

fn is_allowed_firmware_ext(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.ends_with(".py")
        || lower.ends_with(".mpy")
        || lower.ends_with(".txt")
        || lower.ends_with(".json")
        || lower.ends_with(".html")
}

struct SanitizedFirmwareZip {
    common_prefix: Option<String>,
    selected: Vec<(usize, String, u64)>,
    skipped_protected: Vec<String>,
}

fn sanitize_zip_entries(zip_path: &Path) -> Result<SanitizedFirmwareZip> {
    let file = fs::File::open(zip_path)
        .with_context(|| format!("Failed to open firmware archive {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("Invalid ZIP archive {}", zip_path.display()))?;

    let mut raw_entries: Vec<(usize, String, u64)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let norm = entry.name().replace('\\', "/");
        if norm.starts_with('/') || norm.contains("..") {
            return Err(anyhow!("Unsafe path in firmware archive: {}", entry.name()));
        }
        if norm.starts_with("__MACOSX/")
            || norm.ends_with("/.DS_Store")
            || norm == ".DS_Store"
            || norm.split('/').any(|seg| seg.starts_with("._"))
        {
            continue;
        }
        raw_entries.push((i, norm, entry.size()));
    }

    // Detect single top-level wrapper folder (e.g. "firmware/code.py"), never stripping "kmk/" or "lib/"
    let common_prefix = if !raw_entries.is_empty()
        && raw_entries.iter().all(|(_, p, _)| p.contains('/'))
    {
        let first = raw_entries[0].1.split('/').next().unwrap_or("");
        let first_lower = first.to_ascii_lowercase();
        if !first.is_empty()
            && first_lower != "kmk"
            && first_lower != "lib"
            && first_lower != RP2040_ASSETS_DIR
            && raw_entries
                .iter()
                .all(|(_, p, _)| p.starts_with(&format!("{first}/")))
        {
            Some(first.to_string())
        } else {
            None
        }
    } else {
        None
    };

    let mut selected = Vec::new();
    let mut skipped_protected = Vec::new();
    for (idx, norm, sz) in raw_entries {
        let rel = if let Some(ref pfx) = common_prefix {
            norm.strip_prefix(&format!("{pfx}/"))
                .unwrap_or(&norm)
                .to_string()
        } else {
            norm
        };
        if rel.is_empty() || rel.starts_with('/') || rel.contains("..") {
            continue;
        }
        if is_protected_user_path(&rel) {
            skipped_protected.push(rel);
            continue;
        }
        if !is_allowed_firmware_ext(&rel) {
            continue;
        }
        selected.push((idx, rel, sz));
    }

    Ok(SanitizedFirmwareZip {
        common_prefix,
        selected,
        skipped_protected,
    })
}

pub fn inspect_firmware_zip(zip_path: &Path) -> Result<FirmwareZipPreview> {
    let SanitizedFirmwareZip {
        common_prefix: stripped_prefix,
        selected,
        skipped_protected,
    } = sanitize_zip_entries(zip_path)?;
    let files: Vec<FirmwareZipEntry> = selected
        .iter()
        .map(|(_, path, size_bytes)| FirmwareZipEntry {
            path: path.clone(),
            size_bytes: *size_bytes,
        })
        .collect();
    let total_bytes: u64 = files.iter().map(|f| f.size_bytes).sum();
    let valid = files.iter().any(|f| {
        let l = f.path.to_ascii_lowercase();
        l == "code.py"
            || l == "lake_host.py"
            || l == "boot.py"
            || l.starts_with("kmk/")
            || l.starts_with("lib/")
    });
    let message = if valid {
        format!(
            "Ready: {} file(s) ({:.1} KB){}",
            files.len(),
            total_bytes as f64 / 1024.0,
            if skipped_protected.is_empty() {
                String::new()
            } else {
                format!(" — {} user file(s) protected", skipped_protected.len())
            }
        )
    } else {
        "Archive does not contain code.py, lake_host.py, boot.py, kmk/, or lib/.".to_string()
    };

    Ok(FirmwareZipPreview {
        archive_path: zip_path.to_string_lossy().to_string(),
        valid,
        stripped_prefix,
        files,
        skipped_protected,
        total_bytes,
        message,
    })
}

pub fn flash_firmware_zip(
    mount: &Path,
    zip_path: &Path,
    backups_dir: &Path,
) -> Result<FirmwareFlashReport> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    if !mount.exists() {
        return Err(anyhow!("CIRCUITPY mount not found at {}", mount.display()));
    }
    let preview = inspect_firmware_zip(zip_path)?;
    if !preview.valid {
        return Err(anyhow!("{}", preview.message));
    }
    let SanitizedFirmwareZip { selected, .. } = sanitize_zip_entries(zip_path)?;

    // Backup existing core firmware scripts into backups_dir before overwriting
    let core_files = ["boot.py", "code.py", "lake_boot.py", "lake_host.py", "lake_rgb.py"];
    let mut backup_path_out: Option<String> = None;
    let existing_core: Vec<&str> = core_files
        .iter()
        .copied()
        .filter(|name| mount.join(name).is_file())
        .collect();
    if !existing_core.is_empty() {
        fs::create_dir_all(backups_dir)?;
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
        let bp = backups_dir.join(format!("firmware-backup-{stamp}.zip"));
        let bf = fs::File::create(&bp)?;
        let mut bw = zip::ZipWriter::new(bf);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for name in existing_core {
            if let Ok(bytes) = fs::read(mount.join(name)) {
                bw.start_file(name, opts)?;
                bw.write_all(&bytes)?;
            }
        }
        bw.finish()?;
        backup_path_out = Some(bp.to_string_lossy().to_string());
    }

    // Extract validated entries onto mount
    let zf = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(zf)?;
    let mut files_written = 0usize;
    let mut bytes_written = 0u64;
    for (idx, rel, _) in selected {
        let mut entry = archive.by_index(idx)?;
        let dest = mount.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        std::io::Read::read_to_end(&mut entry, &mut buf)?;
        fs::write(&dest, &buf)
            .with_context(|| format!("Failed to write firmware file {}", dest.display()))?;
        files_written += 1;
        bytes_written += buf.len() as u64;
    }

    #[cfg(unix)]
    {
        let _ = std::process::Command::new("sync").status();
    }

    Ok(FirmwareFlashReport {
        files_written,
        bytes_written,
        backup_path: backup_path_out,
        reboot_triggered: false,
        message: format!(
            "Flashed {} file(s) ({:.1} KB) to RP2040",
            files_written,
            bytes_written as f64 / 1024.0
        ),
    })
}

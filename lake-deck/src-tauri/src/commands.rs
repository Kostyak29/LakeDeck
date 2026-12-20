use crate::actions::audio::AudioWorker;
use crate::actions::executor::ActionExecutor;
use crate::hardware::circuitpy::{
    build_kmk_config_json, detect_circuitpy_mount, flash_firmware_zip as flash_fw_zip_impl,
    inspect_firmware_zip, load_full_state_from_rp2040, save_full_state_to_rp2040,
    FirmwareFlashReport, FirmwareZipPreview,
};
use crate::hardware::manager::DeviceManager;
use crate::hardware::protocol::DeviceStatus;
use crate::hardware::serial_cdc::list_candidate_ports;
use crate::media::animator::DisplayAnimator;
use crate::media::renderer::{
    encode_png_data_uri, load_static_image, render_key_tile, slice_wallpaper_3x3, KEY_TILE_SIZE,
};
use crate::plugins::manifest::InstalledPlugin;
use crate::plugins::process::PluginProcessManager;
use crate::plugins::ws_server::PluginWsHub;
use crate::state::models::{
    builtin_action_catalog, ActionInstance, AppSettings, AppStateData, BuiltinActionDescriptor,
    DeviceModePreference, OledConfig, Profile, RgbConfig, SlotConfig, WallpaperConfig, KEY_COUNT,
};
use crate::state::store::StateStore;
use crate::system::cli::UDEV_RULES_CONTENT;
use crate::system::tray::rebuild_tray_menu;
use crate::system::updater::{
    check_github_release, download_app_installer, download_firmware_to_temp, OtaCheckResult,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::Utc;
use dashmap::DashMap;
use serde::Serialize;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

pub struct AppServices {
    pub store: Arc<StateStore>,
    pub devices: Arc<DeviceManager>,
    pub animator: Arc<DisplayAnimator>,
    pub executor: Arc<ActionExecutor>,
    pub audio: AudioWorker,
    pub ws_hub: Arc<PluginWsHub>,
    pub plugins: Arc<PluginProcessManager>,
    pub ws_port: RwLock<u16>,
    pub http_port: RwLock<u16>,
    pub tile_cache: DashMap<u64, String>,
    pub wallpaper_cache: std::sync::Mutex<Option<(String, [image::RgbaImage; 9])>>,
    pub cached_ports: RwLock<Vec<String>>,
}

#[derive(Serialize)]
pub struct HydratedSlot {
    pub index: usize,
    pub is_sticky: bool,
    pub is_auto_back: bool,
    pub slot: SlotConfig,
    pub preview_data_uri: String,
    pub animated_gif_url: Option<String>,
    pub badge: Option<String>,
}

#[derive(Serialize)]
pub struct FullUiSnapshot {
    pub state: AppStateData,
    pub active_profile: Profile,
    pub active_page_index: usize,
    pub breadcrumb: Vec<(String, String)>,
    pub effective_slots: Vec<HydratedSlot>,
    pub device: DeviceStatus,
    pub oled_frame_b64: String,
    pub builtin_actions: Vec<BuiltinActionDescriptor>,
    pub plugins: Vec<InstalledPlugin>,
    pub available_ports: Vec<String>,
    pub backups: Vec<String>,
    pub ws_port: u16,
    pub http_port: u16,
    pub data_dir: String,
    pub app_version: String,
}

fn build_snapshot(svc: &AppServices) -> FullUiSnapshot {
    let state = svc.store.snapshot();
    let prof = svc.store.active_profile();
    let page_idx = svc.store.active_page_index();
    let crumbs = svc.store.current_breadcrumb();
    let in_folder = !crumbs.is_empty();
    let raw_slots = svc.store.effective_slots();

    // Pre-slice wallpaper if enabled on current root page
    if svc.tile_cache.len() > 256 {
        svc.tile_cache.clear();
    }
    let wp_key = prof.pages.get(page_idx).and_then(|p| {
        if !in_folder && p.wallpaper.enabled {
            p.wallpaper.image_path.clone()
        } else {
            None
        }
    });
    let wp_slices: Option<[image::RgbaImage; 9]> = wp_key.as_deref().and_then(|path| {
        {
            let guard = svc.wallpaper_cache.lock().unwrap();
            if let Some((cached_key, slices)) = guard.as_ref() {
                if cached_key == path {
                    return Some(slices.clone());
                }
            }
        }
        let img = load_static_image(path, KEY_TILE_SIZE * 3, KEY_TILE_SIZE * 3).ok()?;
        let slices = slice_wallpaper_3x3(&img);
        *svc.wallpaper_cache.lock().unwrap() = Some((path.to_string(), slices.clone()));
        Some(slices)
    });

    let now_ms = Utc::now().timestamp_millis();
    let http_port_val = *svc.http_port.read().unwrap();
    let effective_slots: Vec<HydratedSlot> = raw_slots
        .into_iter()
        .enumerate()
        .map(|(i, slot)| {
            let is_sticky = !in_folder && prof.sticky_slots.contains_key(&i);
            let is_auto_back = in_folder && i == 0;
            let wp_slice = wp_slices.as_ref().map(|arr| &arr[i]);
            let (preview, animated_gif_url, badge) = match &slot {
                SlotConfig::Action { action } => {
                    let mut vis = action.current_visual().clone();
                    let mut badge_out = None;
                    let mut override_img_key: Option<String> = None;
                    if let Some(ov) = svc.store.runtime_overrides.get(&action.id) {
                        if let Some(ref t) = ov.title {
                            vis.title = t.clone();
                        }
                        if let Some(ref uri) = ov.image_data_uri {
                            override_img_key = Some(uri.clone());
                        }
                        if let Some(ref b) = ov.badge {
                            if b.expires_at_ms > now_ms {
                                badge_out = Some(b.kind.clone());
                            }
                        }
                    }
                    // Detect animated GIF inside managed assets_dir for live key preview
                    let gif_url = if override_img_key.is_none() {
                        vis.image_path.as_deref().and_then(|p| {
                            let path = Path::new(p);
                            let is_gif = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
                            if is_gif && path.starts_with(&svc.store.assets_dir) {
                                let fname = path.file_name()?.to_str()?;
                                Some(format!("http://127.0.0.1:{http_port_val}/assets/{fname}"))
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };

                    // Cache rendered PNG tile by hashing all visual inputs!
                    let mut hasher = DefaultHasher::new();
                    i.hash(&mut hasher);
                    wp_key.hash(&mut hasher);
                    vis.title.hash(&mut hasher);
                    vis.show_title.hash(&mut hasher);
                    vis.font.hash(&mut hasher);
                    vis.font_size.hash(&mut hasher);
                    format!("{:?}", vis.text_align).hash(&mut hasher);
                    vis.text_color.hash(&mut hasher);
                    vis.stroke_color.hash(&mut hasher);
                    vis.bg_color.hash(&mut hasher);
                    vis.image_path.hash(&mut hasher);
                    format!("{:?}", vis.adjustments.crop_mode).hash(&mut hasher);
                    override_img_key.hash(&mut hasher);
                    action.plugin_uuid.hash(&mut hasher);
                    action.active_state.hash(&mut hasher);
                    let cache_key = hasher.finish();

                    let uri = if let Some(hit) = svc.tile_cache.get(&cache_key) {
                        hit.clone()
                    } else {
                        let mut media_override = None;
                        if let Some(ref raw_uri) = override_img_key {
                            let resolved = if !raw_uri.starts_with("data:") {
                                action
                                    .plugin_uuid
                                    .as_ref()
                                    .and_then(|puuid| svc.plugins.installed.get(puuid))
                                    .map(|p| p.dir.join(raw_uri.trim_start_matches('/')))
                                    .filter(|cand| cand.exists())
                                    .map(|cand| cand.to_string_lossy().to_string())
                                    .unwrap_or_else(|| raw_uri.clone())
                            } else {
                                raw_uri.clone()
                            };
                            media_override = load_static_image(&resolved, KEY_TILE_SIZE, KEY_TILE_SIZE).ok();
                        }
                        if media_override.is_none() && vis.image_path.is_none() {
                            if let Some(ref puuid) = action.plugin_uuid {
                                if let Some(p) = svc.plugins.installed.get(puuid) {
                                    if let Some(ma) = p.manifest.actions.iter().find(|a| a.uuid == action.action_uuid) {
                                        let icon_rel = ma
                                            .states
                                            .get(action.active_state)
                                            .map(|s| s.image.as_str())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or(ma.icon.as_str());
                                        if !icon_rel.is_empty() {
                                            let cand = p.dir.join(icon_rel);
                                            if cand.exists() {
                                                media_override = load_static_image(&cand.to_string_lossy(), KEY_TILE_SIZE, KEY_TILE_SIZE).ok();
                                            } else {
                                                for ext in ["svg", "png"] {
                                                    let c2 = p.dir.join(format!("{icon_rel}.{ext}"));
                                                    if c2.exists() {
                                                        media_override = load_static_image(&c2.to_string_lossy(), KEY_TILE_SIZE, KEY_TILE_SIZE).ok();
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let tile = render_key_tile(&vis, wp_slice, media_override.as_ref());
                        let encoded = encode_png_data_uri(&tile).unwrap_or_default();
                        svc.tile_cache.insert(cache_key, encoded.clone());
                        encoded
                    };
                    (uri, gif_url, badge_out)
                }
                SlotConfig::Folder { folder } => {
                    let mut hasher = DefaultHasher::new();
                    "folder".hash(&mut hasher);
                    i.hash(&mut hasher);
                    wp_key.hash(&mut hasher);
                    folder.visual.title.hash(&mut hasher);
                    folder.visual.bg_color.hash(&mut hasher);
                    folder.visual.text_color.hash(&mut hasher);
                    folder.visual.font.hash(&mut hasher);
                    folder.visual.font_size.hash(&mut hasher);
                    folder.visual.image_path.hash(&mut hasher);
                    let cache_key = hasher.finish();
                    let uri = if let Some(hit) = svc.tile_cache.get(&cache_key) {
                        hit.clone()
                    } else {
                        let tile = render_key_tile(&folder.visual, wp_slice, None);
                        let encoded = encode_png_data_uri(&tile).unwrap_or_default();
                        svc.tile_cache.insert(cache_key, encoded.clone());
                        encoded
                    };
                    (uri, None, None)
                }
                SlotConfig::Empty => {
                    let mut hasher = DefaultHasher::new();
                    "empty".hash(&mut hasher);
                    i.hash(&mut hasher);
                    wp_key.hash(&mut hasher);
                    let cache_key = hasher.finish();
                    let uri = if let Some(hit) = svc.tile_cache.get(&cache_key) {
                        hit.clone()
                    } else {
                        let empty_vis = crate::state::models::VisualConfig {
                            bg_color: "#181526".to_string(),
                            show_title: false,
                            ..Default::default()
                        };
                        let tile = render_key_tile(&empty_vis, wp_slice, None);
                        let encoded = encode_png_data_uri(&tile).unwrap_or_default();
                        svc.tile_cache.insert(cache_key, encoded.clone());
                        encoded
                    };
                    (uri, None, None)
                }
            };
            HydratedSlot {
                index: i,
                is_sticky,
                is_auto_back,
                slot,
                preview_data_uri: preview,
                animated_gif_url,
                badge,
            }
        })
        .collect();

    let ports = svc.cached_ports.read().unwrap().clone();
    FullUiSnapshot {
        state,
        active_profile: prof,
        active_page_index: page_idx,
        breadcrumb: crumbs,
        effective_slots,
        device: svc.devices.status(),
        oled_frame_b64: B64.encode(svc.devices.current_oled_frame()),
        builtin_actions: builtin_action_catalog(),
        plugins: svc.plugins.list(),
        available_ports: ports,
        backups: svc.store.list_backups(),
        ws_port: *svc.ws_port.read().unwrap(),
        http_port: http_port_val,
        data_dir: svc.store.data_dir.to_string_lossy().to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Fast post-mutation hook: updates OLED asynchronously (dirty-page diff only) and optionally rebuilds tray menu.
/// Does NOT emit "state-updated" because IPC commands already return `FullUiSnapshot` directly!
fn after_mutation(app: &AppHandle, svc: &AppServices, rebuild_tray: bool) {
    svc.animator.request_render(false);
    if rebuild_tray {
        let _ = rebuild_tray_menu(app, &svc.store, &svc.devices);
    }
}

#[tauri::command]
pub fn refresh_serial_ports(svc: State<'_, Arc<AppServices>>) -> Vec<String> {
    let ports = list_candidate_ports();
    *svc.cached_ports.write().unwrap() = ports.clone();
    ports
}

#[tauri::command]
pub async fn reboot_macropad(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
) -> Result<String, String> {
    let msg = svc.devices.reboot_macropad().await?;
    let _ = app.emit("device-status-changed", svc.devices.status());
    Ok(msg)
}

#[tauri::command]
pub fn get_snapshot(svc: State<'_, Arc<AppServices>>) -> FullUiSnapshot {
    build_snapshot(&svc)
}

#[tauri::command]
pub fn set_device_mode(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    mode: DeviceModePreference,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .update(|st| st.settings.preferred_device_mode = mode.clone())
        .map_err(|e| e.to_string())?;
    svc.devices.set_mode_pref(mode);
    svc.animator.render_once(true);
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn set_oled_brightness(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    brightness: u8,
) -> Result<FullUiSnapshot, String> {
    let b = brightness.min(100);
    svc.devices.set_brightness(b);
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.oled.brightness = b;
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn set_oled_brightness_live(
    svc: State<'_, Arc<AppServices>>,
    brightness: u8,
) -> Result<(), String> {
    let b = brightness.min(100);
    svc.devices.set_brightness(b);
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.oled.brightness = b;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn update_rgb_live(
    svc: State<'_, Arc<AppServices>>,
    mut rgb: RgbConfig,
) -> Result<(), String> {
    rgb.val = rgb.clamped_val();
    svc.devices.set_rgb(rgb.clone());
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.rgb = rgb;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn update_oled_live(
    svc: State<'_, Arc<AppServices>>,
    oled: OledConfig,
) -> Result<(), String> {
    svc.devices.set_brightness(oled.brightness);
    svc.devices.set_flip(oled.flip);
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.oled = oled;
            }
        })
        .map_err(|e| e.to_string())?;
    svc.animator.request_render(false);
    Ok(())
}

#[tauri::command]
pub fn set_sleeping(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    sleeping: bool,
) -> FullUiSnapshot {
    svc.devices.set_sleeping(sleeping);
    if !sleeping {
        svc.animator.set_screensaver(false);
        svc.animator.render_once(true);
    }
    after_mutation(&app, &svc, true);
    build_snapshot(&svc)
}

#[tauri::command]
pub fn sync_circuitpy(app: AppHandle, svc: State<'_, Arc<AppServices>>) -> Result<String, String> {
    let mount = detect_circuitpy_mount()
        .ok_or_else(|| "CIRCUITPY drive not found. Plug in RP2040-Zero via USB.".to_string())?;
    let state = svc.store.snapshot();
    let prof = svc.store.active_profile();
    let frame = svc.devices.current_oled_frame();
    let report = save_full_state_to_rp2040(&mount, &state, &prof, &frame)
        .map_err(|e| e.to_string())?;
    let kmk_bytes = serde_json::to_vec(&build_kmk_config_json(&prof, state.settings.led_count))
        .unwrap_or_default();
    svc.devices.push_kmk_config_live(&kmk_bytes);
    svc.store
        .rp2040_dirty
        .store(false, std::sync::atomic::Ordering::SeqCst);
    svc.devices.set_last_rp2040_sync_ms(Utc::now().timestamp_millis());
    svc.devices.refresh_storage_cache();
    svc.devices.emit_status();
    let _ = app.emit("device-status-changed", svc.devices.status());
    let mut msg = format!(
        "Saved ALL settings to RP2040 ({:.1} KB JSON, {} KB free, {} assets synced)",
        report.state_bytes as f32 / 1024.0,
        report.free_kb,
        report.assets_synced
    );
    if report.skipped_large_assets > 0 {
        msg.push_str(&format!(
            " — {} large asset(s) kept on PC",
            report.skipped_large_assets
        ));
    }
    Ok(msg)
}

#[tauri::command]
pub fn load_from_rp2040(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
) -> Result<FullUiSnapshot, String> {
    let mount = detect_circuitpy_mount()
        .ok_or_else(|| "CIRCUITPY drive not found.".to_string())?;
    let Some(rp_state) = load_full_state_from_rp2040(&mount, &svc.store.assets_dir)
        .map_err(|e| e.to_string())?
    else {
        return Err("No lake_state.json found on RP2040 yet.".to_string());
    };
    svc.store.replace_state(rp_state).map_err(|e| e.to_string())?;
    let prof = svc.store.active_profile();
    svc.devices.set_brightness(prof.oled.brightness);
    svc.devices.set_flip(prof.oled.flip);
    svc.devices.set_rgb(prof.rgb.clone());
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn simulate_key_event(svc: State<'_, Arc<AppServices>>, key_idx: u8, down: bool) {
    svc.devices.virtual_dev.simulate_key(key_idx, down);
}

#[tauri::command]
pub fn simulate_encoder_rotate(svc: State<'_, Arc<AppServices>>, delta: i8) {
    svc.devices.virtual_dev.simulate_encoder_rotate(delta);
}

#[tauri::command]
pub fn simulate_encoder_press(svc: State<'_, Arc<AppServices>>, down: bool) {
    svc.devices.virtual_dev.simulate_encoder_press(down);
}

#[tauri::command]
pub fn switch_profile(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    profile_id: String,
) -> Result<FullUiSnapshot, String> {
    let prof = svc.store.switch_profile(&profile_id).map_err(|e| e.to_string())?;
    svc.devices.set_brightness(prof.oled.brightness);
    svc.devices.set_flip(prof.oled.flip);
    svc.devices.set_rgb(prof.rgb.clone());
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn create_profile(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    name: String,
) -> Result<FullUiSnapshot, String> {
    let new_id = Uuid::new_v4().to_string();
    svc.store
        .update(|st| {
            let p = Profile {
                id: new_id.clone(),
                name: if name.trim().is_empty() {
                    "New Profile".to_string()
                } else {
                    name.trim().to_string()
                },
                linked_apps: Vec::new(),
                pages: vec![crate::state::models::Page::new("MAIN")],
                sticky_slots: std::collections::HashMap::new(),
                encoder: Default::default(),
                oled: Default::default(),
                rgb: Default::default(),
            };
            st.profiles.push(p);
            st.active_profile_id = new_id;
            st.active_page_index = 0;
        })
        .map_err(|e| e.to_string())?;
    svc.store.clear_folder_stack();
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn duplicate_profile(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    profile_id: String,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .update(|st| {
            if let Some(orig) = st.profiles.iter().find(|p| p.id == profile_id).cloned() {
                let mut copy = orig;
                copy.id = Uuid::new_v4().to_string();
                copy.name = format!("{} (Copy)", copy.name);
                st.active_profile_id = copy.id.clone();
                st.active_page_index = 0;
                st.profiles.push(copy);
            }
        })
        .map_err(|e| e.to_string())?;
    svc.store.clear_folder_stack();
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_profile_meta(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    profile_id: String,
    name: String,
    linked_apps: Vec<String>,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == profile_id) {
                if !name.trim().is_empty() {
                    p.name = name.trim().to_string();
                }
                p.linked_apps = linked_apps;
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn delete_profile(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    profile_id: String,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .update(|st| {
            if st.profiles.len() > 1 {
                st.profiles.retain(|p| p.id != profile_id);
                if !st.profiles.iter().any(|p| p.id == st.active_profile_id) {
                    st.active_profile_id = st.profiles[0].id.clone();
                    st.active_page_index = 0;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    svc.store.clear_folder_stack();
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn switch_page(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    page_index: usize,
) -> Result<FullUiSnapshot, String> {
    svc.store.switch_page(page_index).map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn add_page(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    name: String,
) -> Result<FullUiSnapshot, String> {
    let lbl = if name.trim().is_empty() {
        format!("PAGE {}", svc.store.active_profile().pages.len() + 1)
    } else {
        name.trim().to_string()
    };
    svc.store.add_page(&lbl).map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn delete_page(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    page_index: usize,
) -> Result<FullUiSnapshot, String> {
    svc.store.delete_page(page_index).map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn rename_page(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    page_index: usize,
    name: String,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .rename_page(page_index, &name)
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn enter_folder(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    folder_id: String,
) -> FullUiSnapshot {
    svc.store.enter_folder(folder_id);
    after_mutation(&app, &svc, false);
    build_snapshot(&svc)
}

#[tauri::command]
pub fn exit_folder(app: AppHandle, svc: State<'_, Arc<AppServices>>) -> FullUiSnapshot {
    svc.store.exit_folder();
    after_mutation(&app, &svc, false);
    build_snapshot(&svc)
}

#[tauri::command]
pub fn set_slot_action(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    slot_index: usize,
    action: ActionInstance,
) -> Result<FullUiSnapshot, String> {
    if action.plugin_uuid.is_some() {
        svc.ws_hub
            .send_will_appear(&action, (slot_index / 3) as u8, (slot_index % 3) as u8);
    }
    svc.store
        .set_slot(
            slot_index,
            SlotConfig::Action {
                action: Box::new(action),
            },
        )
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn create_folder_slot(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    slot_index: usize,
    name: String,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .create_folder_at(slot_index, if name.trim().is_empty() { "FOLDER" } else { &name })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn clear_slot(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    slot_index: usize,
) -> Result<FullUiSnapshot, String> {
    if let Some(SlotConfig::Action { action }) = svc.store.effective_slots().get(slot_index) {
        if action.plugin_uuid.is_some() {
            svc.ws_hub
                .send_will_disappear(action, (slot_index / 3) as u8, (slot_index % 3) as u8);
        }
    }
    svc.store
        .set_slot(slot_index, SlotConfig::Empty)
        .map_err(|e| e.to_string())?;
    if svc.store.folder_stack().is_empty() {
        svc.store
            .update(|st| {
                if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                    p.sticky_slots.remove(&slot_index);
                }
            })
            .map_err(|e| e.to_string())?;
    }
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn swap_slots(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    from: usize,
    to: usize,
) -> Result<FullUiSnapshot, String> {
    svc.store.swap_slots(from, to).map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn toggle_sticky_slot(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    slot_index: usize,
) -> Result<FullUiSnapshot, String> {
    svc.store.toggle_sticky(slot_index).map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_folder_visual(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    slot_index: usize,
    name: String,
    visual: crate::state::models::VisualConfig,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .with_active_slots_mut(|slots| {
            if slot_index < KEY_COUNT {
                if let SlotConfig::Folder { ref mut folder } = slots[slot_index] {
                    folder.name = name;
                    folder.visual = visual;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_action_settings(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    context_id: String,
    action: ActionInstance,
) -> Result<FullUiSnapshot, String> {
    let mut updated = false;
    let action_clone = action.clone();
    svc.store
        .update_action_by_context(&context_id, |target| {
            *target = action_clone.clone();
            updated = true;
        })
        .map_err(|e| e.to_string())?;
    if !updated {
        return Err("Action context not found".to_string());
    }
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_encoder_config(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    encoder: crate::state::models::EncoderConfig,
) -> Result<FullUiSnapshot, String> {
    if let Some(ref pa) = encoder.plugin_action {
        if pa.plugin_uuid.is_some() {
            svc.ws_hub.send_will_appear(pa, 0, 0);
        }
    }
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.encoder = encoder;
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_oled_config(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    oled: OledConfig,
) -> Result<FullUiSnapshot, String> {
    svc.devices.set_brightness(oled.brightness);
    svc.devices.set_flip(oled.flip);
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.oled = oled;
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_rgb_config(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    mut rgb: RgbConfig,
) -> Result<FullUiSnapshot, String> {
    rgb.val = rgb.clamped_val();
    svc.devices.set_rgb(rgb.clone());
    svc.store
        .update(|st| {
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                p.rgb = rgb;
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_page_wallpaper(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    wallpaper: WallpaperConfig,
) -> Result<FullUiSnapshot, String> {
    svc.store
        .update(|st| {
            let pid = st.active_profile_id.clone();
            let page_idx = st.active_page_index;
            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == pid) {
                if let Some(page) = p.pages.get_mut(page_idx) {
                    page.wallpaper = wallpaper;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn update_app_settings(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    settings: AppSettings,
) -> Result<FullUiSnapshot, String> {
    // Apply autostart live
    let autolaunch = app.autolaunch();
    if settings.autostart {
        let _ = autolaunch.enable();
    } else {
        let _ = autolaunch.disable();
    }
    svc.devices.set_mode_pref(settings.preferred_device_mode.clone());
    svc.devices.set_led_count(settings.led_count);
    svc.devices
        .serial
        .set_port_override(settings.serial_port_override.clone());
    svc.store
        .update(|st| st.settings = settings)
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn import_media_file(svc: State<'_, Arc<AppServices>>, path: String) -> Result<String, String> {
    let imported = svc
        .store
        .import_asset_file(Path::new(&path))
        .map_err(|e| e.to_string())?;
    Ok(imported.to_string_lossy().to_string())
}

#[tauri::command]
pub fn test_play_audio(svc: State<'_, Arc<AppServices>>, path: String, volume: f32) {
    svc.audio.play(path, volume);
}

#[tauri::command]
pub fn stop_all_audio(svc: State<'_, Arc<AppServices>>) {
    svc.audio.stop_all();
}

#[tauri::command]
pub async fn test_webhook(settings: Value) -> Result<String, String> {
    let method = settings
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let url = settings.get("url").and_then(|v| v.as_str()).unwrap_or("");
    if url.is_empty() {
        return Err("URL is empty".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = match method.as_str() {
        "POST" => client.post(url),
        "PUT" => client.put(url),
        "DELETE" => client.delete(url),
        _ => client.get(url),
    };
    if let Some(body) = settings.get("body").and_then(|v| v.as_str()) {
        if !body.is_empty() && method != "GET" {
            req = req.body(body.to_string());
        }
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    Ok(format!("HTTP {}", resp.status()))
}

#[tauri::command]
pub fn export_profile(
    svc: State<'_, Arc<AppServices>>,
    profile_id: String,
    dest_path: String,
) -> Result<String, String> {
    svc.store
        .export_profile_zip(&profile_id, Path::new(&dest_path))
        .map_err(|e| e.to_string())?;
    Ok(format!("Exported to {dest_path}"))
}

#[tauri::command]
pub fn import_profile(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    src_path: String,
) -> Result<FullUiSnapshot, String> {
    let prof = svc
        .store
        .import_profile_zip(Path::new(&src_path))
        .map_err(|e| e.to_string())?;
    svc.devices.set_brightness(prof.oled.brightness);
    svc.devices.set_flip(prof.oled.flip);
    svc.devices.set_rgb(prof.rgb.clone());
    after_mutation(&app, &svc, true);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub async fn install_plugin(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    archive_path: String,
) -> Result<FullUiSnapshot, String> {
    svc.plugins
        .install_and_start(Path::new(&archive_path))
        .await
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub async fn set_plugin_enabled(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    uuid: String,
    enabled: bool,
) -> Result<FullUiSnapshot, String> {
    svc.plugins
        .set_enabled(&uuid, enabled)
        .await
        .map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub async fn uninstall_plugin(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    uuid: String,
) -> Result<FullUiSnapshot, String> {
    svc.plugins.uninstall(&uuid).await.map_err(|e| e.to_string())?;
    after_mutation(&app, &svc, false);
    Ok(build_snapshot(&svc))
}

#[tauri::command]
pub fn read_plugin_log(svc: State<'_, Arc<AppServices>>, uuid: String) -> String {
    svc.plugins.read_log(&uuid)
}

#[tauri::command]
pub fn get_udev_rules() -> String {
    UDEV_RULES_CONTENT.to_string()
}

#[tauri::command]
pub async fn trigger_slot_test(svc: State<'_, Arc<AppServices>>, slot_index: u8) -> Result<(), String> {
    svc.executor.handle_key_event(slot_index, true);
    tokio::time::sleep(std::time::Duration::from_millis(90)).await;
    svc.executor.handle_key_event(slot_index, false);
    Ok(())
}

#[tauri::command]
pub async fn trigger_slot_long_test(
    svc: State<'_, Arc<AppServices>>,
    slot_index: u8,
) -> Result<(), String> {
    let slot = svc
        .store
        .effective_slots()
        .get(slot_index as usize)
        .cloned()
        .ok_or_else(|| "Slot out of range".to_string())?;
    let SlotConfig::Action { action } = slot else {
        return Err("No action in this slot".to_string());
    };
    let lp = action
        .long_press
        .ok_or_else(|| "Long press is not enabled for this key".to_string())?;
    svc.executor.execute_action(&lp, Some(slot_index)).await;
    Ok(())
}

#[tauri::command]
pub fn preview_firmware_zip(zip_path: String) -> Result<FirmwareZipPreview, String> {
    inspect_firmware_zip(Path::new(&zip_path)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn flash_firmware_zip(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    zip_path: String,
) -> Result<FirmwareFlashReport, String> {
    let mount = detect_circuitpy_mount()
        .ok_or_else(|| "CIRCUITPY drive not found. Plug in RP2040-Zero via USB.".to_string())?;
    let backups_dir = svc.store.backups_dir.clone();
    let zip_owned = zip_path.clone();
    let mut report = tokio::task::spawn_blocking(move || {
        flash_fw_zip_impl(&mount, Path::new(&zip_owned), &backups_dir)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let rebooted = svc.devices.trigger_soft_reboot();
    report.reboot_triggered = rebooted;
    if rebooted {
        report.message.push_str(" — soft reboot sent");
    } else {
        report
            .message
            .push_str(" — replug or press reset to apply");
    }

    let dev = svc.devices.clone();
    let _ = tokio::task::spawn_blocking(move || dev.refresh_storage_cache()).await;
    let _ = app.emit("device-status-changed", svc.devices.status());
    Ok(report)
}

#[tauri::command]
pub async fn check_github_updates(
    svc: State<'_, Arc<AppServices>>,
    repo: Option<String>,
) -> Result<OtaCheckResult, String> {
    let target_repo = repo
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| svc.store.settings().github_repo);
    if target_repo.trim().is_empty() {
        return Err("Enter your GitHub repository (owner/repo) first.".to_string());
    }
    let dev_status = svc.devices.status();
    let current_fw = if dev_status.real_connected && !dev_status.info.is_virtual {
        Some(format!(
            "{}.{}",
            dev_status.info.fw_major, dev_status.info.fw_minor
        ))
    } else {
        None
    };
    check_github_release(&target_repo, current_fw)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ota_update_firmware(
    app: AppHandle,
    svc: State<'_, Arc<AppServices>>,
    download_url: String,
    asset_name: String,
) -> Result<FirmwareFlashReport, String> {
    let mount = detect_circuitpy_mount()
        .ok_or_else(|| "CIRCUITPY drive not found. Plug in RP2040-Zero via USB.".to_string())?;
    let temp_zip = download_firmware_to_temp(&download_url, &asset_name)
        .await
        .map_err(|e| e.to_string())?;
    let backups_dir = svc.store.backups_dir.clone();
    let zip_path = temp_zip.to_path_buf();
    let mut report = tokio::task::spawn_blocking(move || {
        flash_fw_zip_impl(&mount, &zip_path, &backups_dir)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let rebooted = svc.devices.trigger_soft_reboot();
    report.reboot_triggered = rebooted;
    if rebooted {
        report
            .message
            .push_str(" (OTA from GitHub) — soft reboot sent");
    } else {
        report
            .message
            .push_str(" (OTA from GitHub) — replug USB to apply");
    }

    let dev = svc.devices.clone();
    let _ = tokio::task::spawn_blocking(move || dev.refresh_storage_cache()).await;
    let _ = app.emit("device-status-changed", svc.devices.status());
    Ok(report)
}

#[tauri::command]
pub async fn ota_download_app_update(
    svc: State<'_, Arc<AppServices>>,
    download_url: String,
    asset_name: String,
) -> Result<String, String> {
    let dest = download_app_installer(&download_url, &asset_name, &svc.store.data_dir)
        .await
        .map_err(|e| e.to_string())?;
    let dest_str = dest.to_string_lossy().to_string();
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(&dest)
        .spawn()
        .map_err(|e| format!("Downloaded to {dest_str}, failed to open installer: {e}"))?;
    #[cfg(target_os = "windows")]
    {
        let is_msi = dest
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("msi"));
        let spawn_res = if is_msi {
            std::process::Command::new("msiexec")
                .args(["/i", &dest_str])
                .spawn()
        } else {
            std::process::Command::new("explorer.exe")
                .arg(&dest_str)
                .spawn()
        };
        spawn_res
            .map_err(|e| format!("Downloaded to {dest_str}, failed to launch installer: {e}"))?;
    }
    #[cfg(target_os = "linux")]
    std::process::Command::new("xdg-open")
        .arg(&dest)
        .spawn()
        .map_err(|e| format!("Downloaded to {dest_str}, failed to open installer: {e}"))?;
    Ok(format!("Downloaded and opened: {dest_str}"))
}

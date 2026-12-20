pub mod actions;
pub mod commands;
pub mod hardware;
pub mod media;
pub mod plugins;
pub mod state;
pub mod system;

use crate::actions::audio::AudioWorker;
use crate::actions::executor::ActionExecutor;
use crate::commands::AppServices;
use crate::hardware::circuitpy::{
    build_kmk_config_json, detect_circuitpy_mount, load_full_state_from_rp2040,
    save_full_state_to_rp2040,
};
use crate::hardware::manager::DeviceManager;
use crate::hardware::protocol::HardwareEvent;
use crate::hardware::serial_cdc::list_candidate_ports;
use crate::media::animator::DisplayAnimator;
use crate::plugins::http_server::{start_http_server, HttpApiState};
use crate::plugins::process::PluginProcessManager;
use crate::plugins::ws_server::PluginWsHub;
use crate::state::store::StateStore;
use crate::system::active_app::spawn_active_app_watcher;
use crate::system::idle::spawn_idle_watcher;
use crate::system::tray::{build_tray, rebuild_tray_menu, show_main_window};
use chrono::Utc;
use dashmap::DashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

pub fn run(start_minimized_arg: bool) {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lake_deck=info,lake_deck_lib=info".into()),
        )
        .try_init();

    let store = Arc::new(StateStore::init().expect("initialize StateStore"));
    let settings = store.settings();
    let active_prof = store.active_profile();

    let devices = DeviceManager::new(
        settings.preferred_device_mode.clone(),
        settings.serial_port_override.clone(),
        settings.led_count,
    );
    devices.set_brightness(active_prof.oled.brightness);
    devices.set_flip(active_prof.oled.flip);
    devices.set_rgb(active_prof.rgb.clone());

    let animator = DisplayAnimator::new(store.clone(), devices.clone());
    let audio = AudioWorker::start();
    let ws_hub = PluginWsHub::new(store.clone());
    let executor = ActionExecutor::new(
        store.clone(),
        devices.clone(),
        animator.clone(),
        audio.clone(),
        ws_hub.clone(),
    );
    let plugins = PluginProcessManager::new(store.clone(), settings.ws_port, settings.http_port);
    ws_hub.attach_process_mgr(plugins.clone());

    let services = Arc::new(AppServices {
        store: store.clone(),
        devices: devices.clone(),
        animator: animator.clone(),
        executor: executor.clone(),
        audio,
        ws_hub: ws_hub.clone(),
        plugins: plugins.clone(),
        ws_port: RwLock::new(settings.ws_port),
        http_port: RwLock::new(settings.http_port),
        tile_cache: DashMap::new(),
        wallpaper_cache: std::sync::Mutex::new(None),
        cached_ports: RwLock::new(list_candidate_ports()),
    });

    let services_for_setup = services.clone();
    let should_hide = start_minimized_arg || settings.start_minimized;

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(services.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            services_for_setup.devices.attach_app(handle.clone());
            services_for_setup.executor.attach_app(handle.clone());
            services_for_setup.ws_hub.attach_app(handle.clone());

            build_tray(
                &handle,
                services_for_setup.store.clone(),
                services_for_setup.devices.clone(),
                services_for_setup.animator.clone(),
            )?;

            if should_hide {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            // Start async background services on Tauri's Tokio runtime
            let svc = services_for_setup.clone();
            let app_bg = handle.clone();
            tauri::async_runtime::spawn(async move {
                let ws_port = svc.ws_hub.start_server(settings.ws_port).await;
                *svc.ws_port.write().unwrap() = ws_port;

                let http_port = start_http_server(
                    settings.http_port,
                    HttpApiState {
                        store: svc.store.clone(),
                        devices: svc.devices.clone(),
                        animator: svc.animator.clone(),
                        executor: svc.executor.clone(),
                        plugins: svc.plugins.clone(),
                        ws_port,
                        app_handle: Some(app_bg.clone()),
                    },
                )
                .await;
                *svc.http_port.write().unwrap() = http_port;
                svc.plugins.set_ports(ws_port, http_port);

                svc.plugins.start_all_enabled();
                svc.animator.render_once(true);
                svc.animator.spawn_loop();

                spawn_active_app_watcher(
                    svc.store.clone(),
                    svc.devices.clone(),
                    svc.animator.clone(),
                    svc.ws_hub.clone(),
                    app_bg.clone(),
                );
                spawn_idle_watcher(
                    svc.store.clone(),
                    svc.devices.clone(),
                    svc.animator.clone(),
                );

                // Background storage cache refresher (startup + every 15s, keeps UI status instant)
                let cache_dev = svc.devices.clone();
                let cache_app = app_bg.clone();
                tokio::spawn(async move {
                    loop {
                        let d = cache_dev.clone();
                        let _ = tokio::task::spawn_blocking(move || d.refresh_storage_cache()).await;
                        let _ = cache_app.emit("device-status-changed", cache_dev.status());
                        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    }
                });

                // Background local disk persistence worker (true 250ms trailing debounce)
                let local_store = svc.store.clone();
                tokio::spawn(async move {
                    loop {
                        if local_store.local_dirty.load(Ordering::SeqCst) {
                            loop {
                                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                                let elapsed = Utc::now().timestamp_millis()
                                    - local_store.last_edit_ms.load(Ordering::SeqCst);
                                if elapsed >= 250 {
                                    break;
                                }
                            }
                            let s = local_store.clone();
                            let _ = tokio::task::spawn_blocking(move || s.flush_local_if_dirty()).await;
                        } else {
                            local_store.local_notify.notified().await;
                        }
                    }
                });

                // Background RP2040 Flash Auto-Sync Worker (true 2000ms trailing debounce + LIVE RAM KMK push!)
                let sync_svc = svc.clone();
                let sync_app = app_bg.clone();
                let last_kmk_pushed = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
                let last_kmk_hp = last_kmk_pushed.clone();
                tokio::spawn(async move {
                    loop {
                        if sync_svc.store.rp2040_dirty.load(Ordering::SeqCst) {
                            loop {
                                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                                let elapsed = Utc::now().timestamp_millis()
                                    - sync_svc.store.last_edit_ms.load(Ordering::SeqCst);
                                if elapsed >= 2000 {
                                    break;
                                }
                            }
                            if sync_svc.store.rp2040_dirty.swap(false, Ordering::SeqCst) {
                                let st = sync_svc.store.snapshot();
                                let prof = sync_svc.store.active_profile();
                                // 1. Push live standalone KMK config into RP2040 RAM ONLY when bytes actually changed
                                if let Ok(kmk_bytes) = serde_json::to_vec(&build_kmk_config_json(&prof, st.settings.led_count)) {
                                    let changed = {
                                        let mut prev = last_kmk_pushed.lock().unwrap();
                                        if *prev != kmk_bytes {
                                            *prev = kmk_bytes.clone();
                                            true
                                        } else {
                                            false
                                        }
                                    };
                                    if changed {
                                        sync_svc.devices.push_kmk_config_live(&kmk_bytes);
                                    }
                                }
                                // 2. Persist full state onto CIRCUITPY flash only if semantic content changed
                                if let Some(mount) = detect_circuitpy_mount() {
                                    let frame = sync_svc.devices.current_oled_frame();
                                    let res = tokio::task::spawn_blocking(move || {
                                        save_full_state_to_rp2040(&mount, &st, &prof, &frame)
                                    })
                                    .await;
                                    match res {
                                        Ok(Ok(report)) => {
                                            sync_svc
                                                .devices
                                                .set_last_rp2040_sync_ms(Utc::now().timestamp_millis());
                                            let d = sync_svc.devices.clone();
                                            let _ = tokio::task::spawn_blocking(move || d.refresh_storage_cache()).await;
                                            let _ = sync_app.emit("device-status-changed", sync_svc.devices.status());
                                            tracing::info!(
                                                "Auto-saved ALL settings to RP2040 ({:.1} KB JSON, {} KB free, {} assets)",
                                                report.state_bytes as f32 / 1024.0,
                                                report.free_kb,
                                                report.assets_synced
                                            );
                                        }
                                        Ok(Err(e)) => {
                                            tracing::warn!("RP2040 auto-sync failed: {e}");
                                        }
                                        Err(e) => {
                                            tracing::warn!("RP2040 auto-sync task error: {e}");
                                        }
                                    }
                                }
                            }
                        } else {
                            sync_svc.store.rp2040_notify.notified().await;
                        }
                    }
                });

                // Hardware event router (Real USB CDC + Virtual Simulator share identical path)
                let mut rx = svc.devices.event_tx.subscribe();
                while let Ok(ev) = rx.recv().await {
                    match ev {
                        HardwareEvent::KeyDown(k) => svc.executor.handle_key_event(k, true),
                        HardwareEvent::KeyUp(k) => svc.executor.handle_key_event(k, false),
                        HardwareEvent::EncoderRotate { delta, .. } => {
                            svc.executor.handle_encoder_rotate(delta)
                        }
                        HardwareEvent::EncoderDown(_) => svc.executor.handle_encoder_button(true),
                        HardwareEvent::EncoderUp(_) => svc.executor.handle_encoder_button(false),
                        HardwareEvent::RealConnected(_) => {
                            last_kmk_hp.lock().unwrap().clear();
                            // Attempt to sync newer state from RP2040 flash on hot-plug connect
                            let store_hp = svc.store.clone();
                            let dev_hp = svc.devices.clone();
                            let anim_hp = svc.animator.clone();
                            let app_hp = app_bg.clone();
                            tokio::spawn(async move {
                                let mut mount_opt = detect_circuitpy_mount();
                                if mount_opt.is_none() {
                                    for _ in 0..6 {
                                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                                        mount_opt = detect_circuitpy_mount();
                                        if mount_opt.is_some() {
                                            break;
                                        }
                                    }
                                }
                                if let Some(mount) = mount_opt {
                                    let assets_dir = store_hp.assets_dir.clone();
                                    let loaded = tokio::task::spawn_blocking(move || {
                                        load_full_state_from_rp2040(&mount, &assets_dir)
                                    })
                                    .await;
                                    match loaded {
                                        Ok(Ok(Some(rp_state))) => {
                                            let local_ts = store_hp.snapshot().saved_at_ms;
                                            if rp_state.saved_at_ms > local_ts {
                                                let _ = store_hp.replace_state(rp_state);
                                                let prof = store_hp.active_profile();
                                                dev_hp.set_brightness(prof.oled.brightness);
                                                dev_hp.set_flip(prof.oled.flip);
                                                dev_hp.set_rgb(prof.rgb.clone());
                                                anim_hp.render_once(true);
                                                let _ = app_hp.emit("state-updated", ());
                                            } else if local_ts > rp_state.saved_at_ms {
                                                store_hp.mark_rp2040_dirty();
                                            }
                                        }
                                        _ => {
                                            store_hp.mark_rp2040_dirty();
                                        }
                                    }
                                }
                            });
                            svc.devices.restore_real_device_state();
                            svc.ws_hub.broadcast_device_connect(true);
                            let _ = rebuild_tray_menu(&app_bg, &svc.store, &svc.devices);
                        }
                        HardwareEvent::RealDisconnected => {
                            svc.devices.emit_status();
                            svc.ws_hub.broadcast_device_connect(false);
                            let _ = rebuild_tray_menu(&app_bg, &svc.store, &svc.devices);
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let svc = window.state::<Arc<AppServices>>();
                if svc.store.settings().minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::set_device_mode,
            commands::set_oled_brightness,
            commands::set_oled_brightness_live,
            commands::update_rgb_live,
            commands::update_oled_live,
            commands::set_sleeping,
            commands::sync_circuitpy,
            commands::load_from_rp2040,
            commands::refresh_serial_ports,
            commands::reboot_macropad,
            commands::simulate_key_event,
            commands::simulate_encoder_rotate,
            commands::simulate_encoder_press,
            commands::switch_profile,
            commands::create_profile,
            commands::duplicate_profile,
            commands::update_profile_meta,
            commands::delete_profile,
            commands::switch_page,
            commands::add_page,
            commands::delete_page,
            commands::rename_page,
            commands::enter_folder,
            commands::exit_folder,
            commands::set_slot_action,
            commands::create_folder_slot,
            commands::clear_slot,
            commands::swap_slots,
            commands::toggle_sticky_slot,
            commands::update_folder_visual,
            commands::update_action_settings,
            commands::update_encoder_config,
            commands::update_oled_config,
            commands::update_rgb_config,
            commands::update_page_wallpaper,
            commands::update_app_settings,
            commands::import_media_file,
            commands::test_play_audio,
            commands::stop_all_audio,
            commands::test_webhook,
            commands::export_profile,
            commands::import_profile,
            commands::install_plugin,
            commands::set_plugin_enabled,
            commands::uninstall_plugin,
            commands::read_plugin_log,
            commands::get_udev_rules,
            commands::trigger_slot_test,
            commands::trigger_slot_long_test,
            commands::preview_firmware_zip,
            commands::flash_firmware_zip,
            commands::check_github_updates,
            commands::ota_update_firmware,
            commands::ota_download_app_update,
        ])
        .build(tauri::generate_context!())
        .expect("error building LAKE Deck application");

    let store_exit = store.clone();
    let devices_exit = devices.clone();
    app.run(move |_app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            let _ = store_exit.flush_local_if_dirty();
            if store_exit.rp2040_dirty.swap(false, Ordering::SeqCst) {
                let st = store_exit.snapshot();
                let prof = store_exit.active_profile();
                if let Ok(kmk_bytes) = serde_json::to_vec(&build_kmk_config_json(&prof, st.settings.led_count)) {
                    devices_exit.push_kmk_config_live(&kmk_bytes);
                }
                if let Some(mount) = detect_circuitpy_mount() {
                    let frame = devices_exit.current_oled_frame();
                    let _ = save_full_state_to_rp2040(&mount, &st, &prof, &frame);
                }
            }
            devices_exit.set_standalone_mode();
            devices_exit.serial.shutdown();
            let p_clone = plugins.clone();
            tauri::async_runtime::block_on(async move {
                p_clone.stop_all().await;
            });
        }
    });
}

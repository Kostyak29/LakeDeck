use crate::hardware::manager::DeviceManager;
use crate::media::animator::DisplayAnimator;
use crate::state::store::StateStore;
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

pub fn build_tray(
    app: &AppHandle,
    store: Arc<StateStore>,
    devices: Arc<DeviceManager>,
    animator: Arc<DisplayAnimator>,
) -> tauri::Result<()> {
    let menu = create_tray_menu(app, &store, &devices)?;
    let icon_bytes = include_bytes!("../../icons/tray.png");
    let icon = Image::from_bytes(icon_bytes)?;

    let store_ev = store.clone();
    let devices_ev = devices.clone();
    let anim_ev = animator.clone();

    TrayIconBuilder::with_id("lake-tray")
        .icon(icon)
        .tooltip("LakeDeck")
        .menu(&menu)
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref();
            if id == "show_hide" {
                toggle_main_window(app);
            } else if id == "toggle_autostart" {
                let autostart_mgr = app.autolaunch();
                let currently = autostart_mgr.is_enabled().unwrap_or(false);
                if currently {
                    let _ = autostart_mgr.disable();
                } else {
                    let _ = autostart_mgr.enable();
                }
                let _ = store_ev.update(|st| st.settings.autostart = !currently);
                let _ = app.emit("state-updated", ());
                let _ = rebuild_tray_menu(app, &store_ev, &devices_ev);
            } else if id == "reboot_pad" {
                let d_bg = devices_ev.clone();
                let a_bg = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = d_bg.reboot_macropad().await;
                    let _ = a_bg.emit("device-status-changed", d_bg.status());
                });
            } else if id == "quit" {
                app.exit(0);
            } else if let Some(pid) = id.strip_prefix("profile:") {
                if let Ok(prof) = store_ev.switch_profile(pid) {
                    devices_ev.set_brightness(prof.oled.brightness);
                    devices_ev.set_flip(prof.oled.flip);
                    devices_ev.set_rgb(prof.rgb.clone());
                    anim_ev.render_once(false);
                    let _ = app.emit("state-updated", ());
                    let _ = rebuild_tray_menu(app, &store_ev, &devices_ev);
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn rebuild_tray_menu(
    app: &AppHandle,
    store: &StateStore,
    devices: &DeviceManager,
) -> tauri::Result<()> {
    if let Some(tray) = app.tray_by_id("lake-tray") {
        let menu = create_tray_menu(app, store, devices)?;
        tray.set_menu(Some(menu))?;
    }
    Ok(())
}

fn create_tray_menu(
    app: &AppHandle,
    store: &StateStore,
    devices: &DeviceManager,
) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    let st = store.snapshot();
    let dev = devices.status();

    let show_item = MenuItem::with_id(app, "show_hide", "Show / Hide LAKE Deck", true, None::<&str>)?;
    let status_lbl = if dev.real_connected && dev.active_transport == "usb_cdc" {
        format!("Device: USB Connected ({})", dev.port_name.as_deref().unwrap_or("CDC"))
    } else {
        "Device: Virtual Simulator".to_string()
    };
    let status_item = MenuItem::with_id(app, "dev_status", status_lbl, false, None::<&str>)?;

    let prof_sub = Submenu::new(app, "Switch Profile", true)?;
    for p in &st.profiles {
        let active = p.id == st.active_profile_id;
        let lbl = if active { format!("● {}", p.name) } else { p.name.clone() };
        let item = MenuItem::with_id(app, format!("profile:{}", p.id), lbl, true, None::<&str>)?;
        prof_sub.append(&item)?;
    }

    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(st.settings.autostart);
    let autostart_item = CheckMenuItem::with_id(
        app,
        "toggle_autostart",
        "Launch at Startup",
        true,
        autostart_enabled,
        None::<&str>,
    )?;
    let reboot_item = MenuItem::with_id(app, "reboot_pad", "Reboot Macropad", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit LAKE Deck", true, None::<&str>)?;

    menu.append(&show_item)?;
    menu.append(&status_item)?;
    menu.append(&reboot_item)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&prof_sub)?;
    menu.append(&autostart_item)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&quit_item)?;
    Ok(menu)
}

pub fn toggle_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(false);
        if visible {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

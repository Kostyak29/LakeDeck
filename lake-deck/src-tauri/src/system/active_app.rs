use crate::hardware::manager::DeviceManager;
use crate::media::animator::DisplayAnimator;
use crate::plugins::ws_server::PluginWsHub;
use crate::state::store::StateStore;
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub fn spawn_active_app_watcher(
    store: Arc<StateStore>,
    devices: Arc<DeviceManager>,
    animator: Arc<DisplayAnimator>,
    ws_hub: Arc<PluginWsHub>,
    app: AppHandle,
) {
    tokio::spawn(async move {
        let mut last_app = String::new();
        loop {
            tokio::time::sleep(Duration::from_millis(800)).await;
            let snap = store.snapshot();
            let need_switch = snap.settings.auto_switch_profiles
                && snap
                    .profiles
                    .iter()
                    .any(|p| p.linked_apps.iter().any(|a| !a.trim().is_empty()));
            if !need_switch && !ws_hub.has_connected_plugins() {
                continue;
            }
            let current = tokio::task::spawn_blocking(detect_frontmost_app)
                .await
                .unwrap_or_default();
            if current.is_empty() || current == last_app {
                continue;
            }
            if !last_app.is_empty() {
                ws_hub.broadcast_app_event(&last_app, false);
            }
            ws_hub.broadcast_app_event(&current, true);
            last_app = current.clone();

            if !need_switch {
                continue;
            }
            let cur_lower = current.to_ascii_lowercase();
            let matched = snap.profiles.iter().find(|p| {
                p.linked_apps
                    .iter()
                    .any(|a| !a.trim().is_empty() && cur_lower.contains(&a.to_ascii_lowercase()))
            });
            if let Some(target) = matched {
                if target.id != snap.active_profile_id {
                    if let Ok(prof) = store.switch_profile(&target.id) {
                        devices.set_brightness(prof.oled.brightness);
                        devices.set_flip(prof.oled.flip);
                        devices.set_rgb(prof.rgb.clone());
                        animator.request_render(false);
                        let _ = app.emit("state-updated", ());
                        tracing::info!("Auto-switched profile to '{}' for app '{current}'", prof.name);
                    }
                }
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn detect_frontmost_app() -> String {
    let front_out = Command::new("lsappinfo").arg("front").output().ok();
    let Some(out) = front_out else {
        return String::new();
    };
    let asn = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if asn.is_empty() {
        return String::new();
    }
    let info_out = Command::new("lsappinfo")
        .args(["info", "-only", "name", &asn])
        .output()
        .ok();
    let Some(info) = info_out else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&info.stdout);
    // Output format: "LSDisplayName"="Code"
    if let Some((_, rest)) = text.split_once('=') {
        rest.trim().trim_matches('"').to_string()
    } else {
        String::new()
    }
}

#[cfg(target_os = "linux")]
fn detect_frontmost_app() -> String {
    if let Ok(out) = Command::new("hyprctl").args(["activewindow", "-j"]).output() {
        if out.status.success() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                if let Some(c) = v.get("class").and_then(|x| x.as_str()) {
                    return c.to_string();
                }
            }
        }
    }
    if let Ok(out) = Command::new("xdotool")
        .args(["getactivewindow", "getwindowclassname"])
        .output()
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
    }
    String::new()
}

#[cfg(target_os = "windows")]
fn detect_frontmost_app() -> String {
    use std::path::Path;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return String::new();
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return String::new();
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }
}

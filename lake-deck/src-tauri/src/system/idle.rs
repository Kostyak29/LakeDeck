use crate::hardware::manager::DeviceManager;
use crate::media::animator::DisplayAnimator;
use crate::state::store::StateStore;
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

pub fn spawn_idle_watcher(
    store: Arc<StateStore>,
    devices: Arc<DeviceManager>,
    animator: Arc<DisplayAnimator>,
) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let prof = store.active_profile();
            let ss_t = prof.oled.screensaver_timeout_s;
            if devices.is_sleeping() {
                devices.set_sleeping(false);
                animator.request_render(true);
            }
            if ss_t == 0 && !animator.is_screensaver() {
                continue;
            }
            let idle_s = tokio::task::spawn_blocking(os_idle_seconds)
                .await
                .unwrap_or(0);

            if ss_t > 0 && idle_s >= ss_t {
                animator.set_screensaver(true);
            } else if animator.is_screensaver() {
                animator.set_screensaver(false);
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn os_idle_seconds() -> u64 {
    let Ok(out) = Command::new("ioreg")
        .args(["-c", "IOHIDSystem", "-d", "4"])
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("\"HIDIdleTime\"") {
            if let Some((_, val)) = line.split_once('=') {
                if let Ok(ns) = val.trim().parse::<u64>() {
                    return ns / 1_000_000_000;
                }
            }
        }
    }
    0
}

#[cfg(target_os = "windows")]
fn os_idle_seconds() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info) == 0 {
            return 0;
        }
        let now = GetTickCount();
        let elapsed_ms = now.wrapping_sub(info.dwTime) as u64;
        elapsed_ms / 1000
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn os_idle_seconds() -> u64 {
    0
}

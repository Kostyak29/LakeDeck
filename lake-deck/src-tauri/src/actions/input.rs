use anyhow::{anyhow, Result};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;
use tokio::sync::oneshot;

#[cfg(target_os = "macos")]
pub fn mac_ansi_vk_for_char(ch: char) -> Option<u16> {
    match ch.to_ascii_lowercase() {
        'a' => Some(0x00),
        's' => Some(0x01),
        'd' => Some(0x02),
        'f' => Some(0x03),
        'h' => Some(0x04),
        'g' => Some(0x05),
        'z' => Some(0x06),
        'x' => Some(0x07),
        'c' => Some(0x08),
        'v' => Some(0x09),
        'b' => Some(0x0B),
        'q' => Some(0x0C),
        'w' => Some(0x0D),
        'e' => Some(0x0E),
        'r' => Some(0x0F),
        'y' => Some(0x10),
        't' => Some(0x11),
        '1' => Some(0x12),
        '2' => Some(0x13),
        '3' => Some(0x14),
        '4' => Some(0x15),
        '6' => Some(0x16),
        '5' => Some(0x17),
        '=' => Some(0x18),
        '9' => Some(0x19),
        '7' => Some(0x1A),
        '-' => Some(0x1B),
        '8' => Some(0x1C),
        '0' => Some(0x1D),
        ']' => Some(0x1E),
        'o' => Some(0x1F),
        'u' => Some(0x20),
        '[' => Some(0x21),
        'i' => Some(0x22),
        'p' => Some(0x23),
        'l' => Some(0x25),
        'j' => Some(0x26),
        '\'' => Some(0x27),
        'k' => Some(0x28),
        ';' => Some(0x29),
        '\\' => Some(0x2A),
        ',' => Some(0x2B),
        '/' => Some(0x2C),
        'n' => Some(0x2D),
        'm' => Some(0x2E),
        '.' => Some(0x2F),
        '`' => Some(0x32),
        _ => None,
    }
}

#[cfg(any(target_os = "windows", test))]
pub fn win_ansi_vk_for_char(ch: char) -> Option<u16> {
    match ch.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(0x41 + (c as u16 - 'a' as u16)),
        c @ '0'..='9' => Some(0x30 + (c as u16 - '0' as u16)),
        '/' => Some(0xBF),  // VK_OEM_2
        '-' => Some(0xBD),  // VK_OEM_MINUS
        '=' => Some(0xBB),  // VK_OEM_PLUS
        ',' => Some(0xBC),  // VK_OEM_COMMA
        '.' => Some(0xBE),  // VK_OEM_PERIOD
        ';' => Some(0xBA),  // VK_OEM_1
        '\'' => Some(0xDE), // VK_OEM_7
        '[' => Some(0xDB),  // VK_OEM_4
        ']' => Some(0xDD),  // VK_OEM_6
        '\\' => Some(0xDC), // VK_OEM_5
        '`' => Some(0xC0),  // VK_OEM_3
        _ => None,
    }
}

fn char_to_key(ch: char) -> Key {
    #[cfg(target_os = "macos")]
    {
        if let Some(vk) = mac_ansi_vk_for_char(ch) {
            return Key::Other(vk as u32);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(vk) = win_ansi_vk_for_char(ch) {
            return Key::Other(vk as u32);
        }
    }
    Key::Unicode(ch)
}

fn parse_key(token: &str) -> Option<Key> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    match t.to_ascii_lowercase().as_str() {
        "cmdorctrl" => {
            #[cfg(target_os = "macos")]
            {
                Some(Key::Meta)
            }
            #[cfg(not(target_os = "macos"))]
            {
                Some(Key::Control)
            }
        }
        "ctrl" | "control" | "lctrl" => Some(Key::Control),
        "shift" | "lshift" => Some(Key::Shift),
        "alt" | "option" | "lalt" => Some(Key::Alt),
        "cmd" | "meta" | "super" | "gui" | "lgui" | "win" | "lwin" | "rwin" => Some(Key::Meta),
        "enter" | "return" => Some(Key::Return),
        "esc" | "escape" => Some(Key::Escape),
        "tab" => Some(Key::Tab),
        "space" | "spc" => Some(Key::Space),
        "backspace" | "bspc" => Some(Key::Backspace),
        "delete" | "del" => Some(Key::Delete),
        "up" | "arrowup" => Some(Key::UpArrow),
        "down" | "arrowdown" => Some(Key::DownArrow),
        "left" | "arrowleft" => Some(Key::LeftArrow),
        "right" | "arrowright" => Some(Key::RightArrow),
        "home" => Some(Key::Home),
        "end" => Some(Key::End),
        "pageup" | "pgup" => Some(Key::PageUp),
        "pagedown" | "pgdn" => Some(Key::PageDown),
        "f1" => Some(Key::F1),
        "f2" => Some(Key::F2),
        "f3" => Some(Key::F3),
        "f4" => Some(Key::F4),
        "f5" => Some(Key::F5),
        "f6" => Some(Key::F6),
        "f7" => Some(Key::F7),
        "f8" => Some(Key::F8),
        "f9" => Some(Key::F9),
        "f10" => Some(Key::F10),
        "f11" => Some(Key::F11),
        "f12" => Some(Key::F12),
        "f13" => Some(Key::F13),
        "f14" => Some(Key::F14),
        "f15" => Some(Key::F15),
        "f16" => Some(Key::F16),
        "f17" => Some(Key::F17),
        "f18" => Some(Key::F18),
        "f19" => Some(Key::F19),
        "f20" => Some(Key::F20),
        "slash" => Some(char_to_key('/')),
        "minus" => Some(char_to_key('-')),
        "equal" | "equals" => Some(char_to_key('=')),
        "comma" => Some(char_to_key(',')),
        "period" | "dot" => Some(char_to_key('.')),
        "play_pause" | "mply" => Some(Key::MediaPlayPause),
        "next" | "mnxt" => Some(Key::MediaNextTrack),
        "prev" | "mprv" => Some(Key::MediaPrevTrack),
        "mute" => Some(Key::VolumeMute),
        "vol_up" | "volu" => Some(Key::VolumeUp),
        "vol_down" | "vold" => Some(Key::VolumeDown),
        other => {
            let mut chars = other.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                Some(char_to_key(ch))
            } else {
                None
            }
        }
    }
}

enum InputCommand {
    Hotkey {
        parts: Vec<Key>,
    },
    Text {
        text: String,
        delay_ms: u64,
        press_enter: bool,
    },
    Media {
        key: Key,
    },
}

enum InputReply {
    Async(oneshot::Sender<Result<()>>),
    Sync(Sender<Result<()>>),
}

impl InputReply {
    fn send(self, res: Result<()>) {
        match self {
            InputReply::Async(tx) => {
                let _ = tx.send(res);
            }
            InputReply::Sync(tx) => {
                let _ = tx.send(res);
            }
        }
    }
}

struct InputTask {
    cmd: InputCommand,
    reply: InputReply,
}

fn input_worker_tx() -> &'static Sender<InputTask> {
    static WORKER: OnceLock<Sender<InputTask>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<InputTask>();
        thread::Builder::new()
            .name("lake-input-worker".to_string())
            .spawn(move || {
                let mut enigo: Option<Enigo> = None;
                while let Ok(task) = rx.recv() {
                    if enigo.is_none() {
                        match Enigo::new(&Settings::default()) {
                            Ok(e) => enigo = Some(e),
                            Err(err) => {
                                task.reply.send(Err(anyhow!(
                                    "Input engine init failed (check OS Accessibility permissions): {err:?}"
                                )));
                                continue;
                            }
                        }
                    }
                    let engine = enigo.as_mut().unwrap();
                    let res = exec_with_enigo(engine, task.cmd);
                    if res.is_err() {
                        // Drop cached engine so next call cleanly re-initializes if permissions/state changed
                        enigo = None;
                    }
                    task.reply.send(res);
                }
            })
            .expect("spawn input worker thread");
        tx
    })
}

fn exec_with_enigo(enigo: &mut Enigo, cmd: InputCommand) -> Result<()> {
    match cmd {
        InputCommand::Hotkey { parts } => {
            let (mods, main) = if parts.len() > 1 {
                (&parts[..parts.len() - 1], parts[parts.len() - 1])
            } else {
                (&[][..], parts[0])
            };
            for m in mods {
                enigo
                    .key(*m, Direction::Press)
                    .map_err(|e| anyhow!("Key press error: {e:?}"))?;
            }
            let main_res = enigo.key(main, Direction::Click);
            for m in mods.iter().rev() {
                let _ = enigo.key(*m, Direction::Release);
            }
            main_res.map_err(|e| anyhow!("Key click error: {e:?}"))?;
            Ok(())
        }
        InputCommand::Text {
            text,
            delay_ms,
            press_enter,
        } => {
            if delay_ms == 0 {
                enigo
                    .text(&text)
                    .map_err(|e| anyhow!("Text typing error: {e:?}"))?;
            } else {
                for ch in text.chars() {
                    enigo
                        .text(&ch.to_string())
                        .map_err(|e| anyhow!("Text typing error: {e:?}"))?;
                    thread::sleep(Duration::from_millis(delay_ms.min(250)));
                }
            }
            if press_enter {
                enigo
                    .key(Key::Return, Direction::Click)
                    .map_err(|e| anyhow!("Enter key error: {e:?}"))?;
            }
            Ok(())
        }
        InputCommand::Media { key } => {
            enigo
                .key(key, Direction::Click)
                .map_err(|e| anyhow!("Media key error: {e:?}"))?;
            Ok(())
        }
    }
}

fn parse_hotkey_parts(combo: &str) -> Result<Vec<Key>> {
    let parts: Vec<Key> = combo.split('+').filter_map(parse_key).collect();
    if parts.is_empty() {
        return Err(anyhow!("Empty or unrecognized hotkey combo: '{combo}'"));
    }
    Ok(parts)
}

fn parse_media_key(cmd: &str) -> Result<Key> {
    match cmd {
        "play_pause" => Ok(Key::MediaPlayPause),
        "next" => Ok(Key::MediaNextTrack),
        "prev" => Ok(Key::MediaPrevTrack),
        "mute" => Ok(Key::VolumeMute),
        "vol_up" => Ok(Key::VolumeUp),
        "vol_down" => Ok(Key::VolumeDown),
        "stop" => Ok(Key::MediaPlayPause),
        other => Err(anyhow!("Unknown media command: {other}")),
    }
}

async fn run_async(cmd: InputCommand) -> Result<()> {
    let (reply_tx, reply_rx) = oneshot::channel();
    input_worker_tx()
        .send(InputTask {
            cmd,
            reply: InputReply::Async(reply_tx),
        })
        .map_err(|_| anyhow!("Input worker channel closed"))?;
    reply_rx
        .await
        .map_err(|_| anyhow!("Input worker dropped reply"))?
}

fn run_sync(cmd: InputCommand) -> Result<()> {
    let (reply_tx, reply_rx) = mpsc::channel();
    input_worker_tx()
        .send(InputTask {
            cmd,
            reply: InputReply::Sync(reply_tx),
        })
        .map_err(|_| anyhow!("Input worker channel closed"))?;
    reply_rx
        .recv()
        .map_err(|_| anyhow!("Input worker dropped reply"))?
}

pub async fn send_hotkey_combo_async(combo: String) -> Result<()> {
    let parts = parse_hotkey_parts(&combo)?;
    run_async(InputCommand::Hotkey { parts }).await
}

pub async fn type_text_macro_async(text: String, delay_ms: u64, press_enter: bool) -> Result<()> {
    run_async(InputCommand::Text {
        text,
        delay_ms,
        press_enter,
    })
    .await
}

pub async fn trigger_media_command_async(cmd: String) -> Result<Option<(String, Option<f32>)>> {
    #[cfg(target_os = "macos")]
    {
        match cmd.as_str() {
            "mute" => {
                let muted = tokio::task::spawn_blocking(mac_audio::toggle_mute).await??;
                return Ok(Some((
                    if muted { "MUTED".to_string() } else { "UNMUTED".to_string() },
                    None,
                )));
            }
            "vol_up" => {
                let vol = tokio::task::spawn_blocking(|| mac_audio::step_volume(0.0625)).await??;
                return Ok(Some((format!("VOL {}%", (vol * 100.0).round() as u32), Some(vol))));
            }
            "vol_down" => {
                let vol = tokio::task::spawn_blocking(|| mac_audio::step_volume(-0.0625)).await??;
                return Ok(Some((format!("VOL {}%", (vol * 100.0).round() as u32), Some(vol))));
            }
            _ => {}
        }
    }
    let key = parse_media_key(&cmd)?;
    run_async(InputCommand::Media { key }).await?;
    Ok(None)
}

pub fn send_hotkey_combo(combo: &str) -> Result<()> {
    let parts = parse_hotkey_parts(combo)?;
    run_sync(InputCommand::Hotkey { parts })
}

pub fn type_text_macro(text: &str, delay_ms: u64, press_enter: bool) -> Result<()> {
    run_sync(InputCommand::Text {
        text: text.to_string(),
        delay_ms,
        press_enter,
    })
}

pub fn trigger_media_command(cmd: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        match cmd {
            "mute" => {
                let _ = mac_audio::toggle_mute()?;
                return Ok(());
            }
            "vol_up" => {
                let _ = mac_audio::step_volume(0.0625)?;
                return Ok(());
            }
            "vol_down" => {
                let _ = mac_audio::step_volume(-0.0625)?;
                return Ok(());
            }
            _ => {}
        }
    }
    let key = parse_media_key(cmd)?;
    run_sync(InputCommand::Media { key })
}

#[cfg(target_os = "macos")]
mod mac_audio {
    use anyhow::{anyhow, Result};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::process::Command;
    use std::ptr;

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;

    fn fcc(bytes: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*bytes)
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectHasProperty(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
        ) -> u8;
        fn AudioObjectIsPropertySettable(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            out_is_settable: *mut u8,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
        fn AudioObjectSetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            in_data_size: u32,
            in_data: *const c_void,
        ) -> i32;
    }

    fn default_output_device() -> Option<u32> {
        let addr = AudioObjectPropertyAddress {
            selector: fcc(b"dOut"),
            scope: fcc(b"glob"),
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut dev: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                K_AUDIO_OBJECT_SYSTEM_OBJECT,
                &addr,
                0,
                ptr::null(),
                &mut size,
                (&mut dev as *mut u32).cast::<c_void>(),
            )
        };
        if status == 0 && dev != 0 {
            Some(dev)
        } else {
            None
        }
    }

    fn is_prop_settable(dev: u32, addr: &AudioObjectPropertyAddress) -> bool {
        if unsafe { AudioObjectHasProperty(dev, addr) } == 0 {
            return false;
        }
        let mut settable: u8 = 0;
        let st = unsafe { AudioObjectIsPropertySettable(dev, addr, &mut settable) };
        st == 0 && settable != 0
    }

    fn osascript_run(script: &str) -> Result<String> {
        let out = Command::new("osascript").args(["-e", script]).output()?;
        if !out.status.success() {
            return Err(anyhow!(
                "osascript failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn toggle_mute() -> Result<bool> {
        if let Some(dev) = default_output_device() {
            let addr = AudioObjectPropertyAddress {
                selector: fcc(b"mute"),
                scope: fcc(b"outp"),
                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            if is_prop_settable(dev, &addr) {
                let mut cur: u32 = 0;
                let mut size = size_of::<u32>() as u32;
                let get_st = unsafe {
                    AudioObjectGetPropertyData(
                        dev,
                        &addr,
                        0,
                        ptr::null(),
                        &mut size,
                        (&mut cur as *mut u32).cast::<c_void>(),
                    )
                };
                if get_st == 0 {
                    let next: u32 = if cur == 0 { 1 } else { 0 };
                    let set_st = unsafe {
                        AudioObjectSetPropertyData(
                            dev,
                            &addr,
                            0,
                            ptr::null(),
                            size_of::<u32>() as u32,
                            (&next as *const u32).cast::<c_void>(),
                        )
                    };
                    if set_st == 0 {
                        return Ok(next != 0);
                    }
                }
            }
        }
        let res = osascript_run(
            "set m to not (output muted of (get volume settings))\nset volume output muted m\nreturn m",
        )?;
        Ok(res.eq_ignore_ascii_case("true"))
    }

    pub fn step_volume(delta: f32) -> Result<f32> {
        if let Some(dev) = default_output_device() {
            let addr = AudioObjectPropertyAddress {
                selector: fcc(b"vmvc"),
                scope: fcc(b"outp"),
                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            if is_prop_settable(dev, &addr) {
                let mut cur: f32 = 0.0;
                let mut size = size_of::<f32>() as u32;
                let get_st = unsafe {
                    AudioObjectGetPropertyData(
                        dev,
                        &addr,
                        0,
                        ptr::null(),
                        &mut size,
                        (&mut cur as *mut f32).cast::<c_void>(),
                    )
                };
                if get_st == 0 {
                    let next = (cur + delta).clamp(0.0, 1.0);
                    let set_st = unsafe {
                        AudioObjectSetPropertyData(
                            dev,
                            &addr,
                            0,
                            ptr::null(),
                            size_of::<f32>() as u32,
                            (&next as *const f32).cast::<c_void>(),
                        )
                    };
                    if set_st == 0 {
                        if delta > 0.0 {
                            let mute_addr = AudioObjectPropertyAddress {
                                selector: fcc(b"mute"),
                                scope: fcc(b"outp"),
                                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
                            };
                            if is_prop_settable(dev, &mute_addr) {
                                let zero: u32 = 0;
                                unsafe {
                                    let _ = AudioObjectSetPropertyData(
                                        dev,
                                        &mute_addr,
                                        0,
                                        ptr::null(),
                                        size_of::<u32>() as u32,
                                        (&zero as *const u32).cast::<c_void>(),
                                    );
                                }
                            }
                        }
                        return Ok(next);
                    }
                }
            }
        }
        let step = (delta * 100.0).round() as i32;
        let script = format!(
            "set v to (output volume of (get volume settings)) + ({step})\nif v < 0 then set v to 0\nif v > 100 then set v to 100\nset volume output volume v\nreturn v"
        );
        let res = osascript_run(&script)?;
        Ok((res.parse::<f32>().unwrap_or(50.0) / 100.0).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_ansi_vk_maps_common_hotkeys() {
        assert_eq!(win_ansi_vk_for_char('c'), Some(0x43));
        assert_eq!(win_ansi_vk_for_char('C'), Some(0x43));
        assert_eq!(win_ansi_vk_for_char('v'), Some(0x56));
        assert_eq!(win_ansi_vk_for_char('z'), Some(0x5A));
        assert_eq!(win_ansi_vk_for_char('0'), Some(0x30));
        assert_eq!(win_ansi_vk_for_char('9'), Some(0x39));
        assert_eq!(win_ansi_vk_for_char('/'), Some(0xBF));
        assert_eq!(win_ansi_vk_for_char('я'), None);
    }

    #[test]
    fn parse_hotkey_recognizes_modifiers_and_media() {
        let parts = parse_hotkey_parts("Ctrl+Shift+M").unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], Key::Control);
        assert_eq!(parts[1], Key::Shift);

        let win_parts = parse_hotkey_parts("Win+D").unwrap();
        assert_eq!(win_parts[0], Key::Meta);

        let media = parse_hotkey_parts("VOLU").unwrap();
        assert_eq!(media, vec![Key::VolumeUp]);
    }
}

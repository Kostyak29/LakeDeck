use crate::actions::audio::AudioWorker;
use crate::actions::input::{
    send_hotkey_combo_async, trigger_media_command_async, type_text_macro_async,
};
use crate::hardware::manager::DeviceManager;
use crate::media::animator::DisplayAnimator;
use crate::plugins::ws_server::PluginWsHub;
use crate::state::models::{
    hsv255_to_hex, ActionInstance, EncoderHoldMode, OledMode, RgbMode, SlotConfig,
    RGB_SAFE_VAL_LIMIT,
};
use crate::state::store::StateStore;
use dashmap::DashMap;
use serde_json::Value;
use std::process::Command;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, serde::Serialize)]
pub struct HardwareFeedbackEvent {
    pub kind: String, // "key_down" | "key_up" | "enc_rotate" | "enc_down" | "enc_up" | "toast"
    pub index: u8,
    pub delta: i8,
    pub message: Option<String>,
}

pub struct ActionExecutor {
    store: Arc<StateStore>,
    devices: Arc<DeviceManager>,
    animator: Arc<DisplayAnimator>,
    audio: AudioWorker,
    ws_hub: Arc<PluginWsHub>,
    press_times: DashMap<u8, Instant>,
    pressed_actions: DashMap<u8, (ActionInstance, bool)>,
    long_fired: DashMap<u8, bool>,
    dial_used: DashMap<u8, bool>,
    active_hold_stack: Mutex<Vec<(u8, ActionInstance, EncoderHoldMode)>>,
    last_enc_press: Mutex<Option<Instant>>,
    app_handle: RwLock<Option<AppHandle>>,
    http: reqwest::Client,
}

impl ActionExecutor {
    pub fn new(
        store: Arc<StateStore>,
        devices: Arc<DeviceManager>,
        animator: Arc<DisplayAnimator>,
        audio: AudioWorker,
        ws_hub: Arc<PluginWsHub>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            devices,
            animator,
            audio,
            ws_hub,
            press_times: DashMap::new(),
            pressed_actions: DashMap::new(),
            long_fired: DashMap::new(),
            dial_used: DashMap::new(),
            active_hold_stack: Mutex::new(Vec::new()),
            last_enc_press: Mutex::new(None),
            app_handle: RwLock::new(None),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
        })
    }

    pub fn attach_app(&self, app: AppHandle) {
        *self.app_handle.write().unwrap() = Some(app);
    }

    fn emit_ui(&self, kind: &str, index: u8, delta: i8, message: Option<String>) {
        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let _ = app.emit(
                "hardware-input-feedback",
                HardwareFeedbackEvent {
                    kind: kind.to_string(),
                    index,
                    delta,
                    message,
                },
            );
        }
    }

    fn emit_state_changed(&self) {
        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let _ = app.emit("state-updated", ());
        }
    }

    pub fn handle_key_event(self: &Arc<Self>, key_idx: u8, down: bool) {
        if key_idx >= 9 {
            return;
        }
        // Wake sleeping / screensaver display on any physical input
        if down && (self.devices.is_sleeping() || self.animator.is_screensaver()) {
            self.devices.set_sleeping(false);
            self.animator.set_screensaver(false);
        }

        self.store.set_key_pressed(key_idx, down);

        let slots = self.store.effective_slots();
        let slot = match slots.get(key_idx as usize) {
            Some(s) => s.clone(),
            None => {
                self.animator.request_render(false);
                self.emit_ui(if down { "key_down" } else { "key_up" }, key_idx, 0, None);
                return;
            }
        };

        let hold_mode = match &slot {
            SlotConfig::Action { action } => action.resolve_encoder_hold_mode(),
            _ => EncoderHoldMode::None,
        };
        let has_hold_dial = hold_mode != EncoderHoldMode::None;

        let immediate_feedback = down
            && self.store.active_profile().oled.feedback_overlay
            && (matches!(&slot, SlotConfig::Action { action } if action.long_press.is_none() && !has_hold_dial)
                || matches!(&slot, SlotConfig::Folder { .. }));

        if down {
            let pressed_at = Instant::now();
            self.press_times.insert(key_idx, pressed_at);
            self.long_fired.insert(key_idx, false);
            self.dial_used.insert(key_idx, false);
            match &slot {
                SlotConfig::Action { action } if action.plugin_uuid.is_some() => {
                    self.pressed_actions
                        .insert(key_idx, ((**action).clone(), false));
                    let row = key_idx / 3;
                    let col = key_idx % 3;
                    self.ws_hub.send_key_event(action, "keyDown", row, col);
                    self.animator
                        .show_feedback(&action.name, &action.current_visual().title, None);
                }
                SlotConfig::Action { action } => {
                    self.pressed_actions
                        .insert(key_idx, ((**action).clone(), has_hold_dial));
                    if has_hold_dial {
                        let mut stack = self.active_hold_stack.lock().unwrap();
                        stack.retain(|(k, _, _)| *k != key_idx);
                        stack.push((key_idx, (**action).clone(), hold_mode.clone()));
                    }
                    if action.long_press.is_some() {
                        // Wait for hold timer or key up; match press timestamp and skip if dial was turned
                        let me = self.clone();
                        let act_clone = (**action).clone();
                        let hold_ms = self.store.settings().long_press_ms.clamp(200, 2000);
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(hold_ms)).await;
                            let same_press =
                                me.press_times.get(&key_idx).map(|v| *v) == Some(pressed_at);
                            let used_dial =
                                me.dial_used.get(&key_idx).map(|v| *v).unwrap_or(false);
                            let already =
                                me.long_fired.get(&key_idx).map(|v| *v).unwrap_or(true);
                            if same_press && !used_dial && !already {
                                me.long_fired.insert(key_idx, true);
                                if let Some(lp) = act_clone.long_press {
                                    me.execute_action(&lp, Some(key_idx)).await;
                                }
                            }
                        });
                    } else if !has_hold_dial {
                        let me = self.clone();
                        let act_clone = (**action).clone();
                        tokio::spawn(async move {
                            me.execute_action(&act_clone, Some(key_idx)).await;
                        });
                    }
                }
                SlotConfig::Folder { folder } => {
                    self.pressed_actions.remove(&key_idx);
                    self.store.enter_folder(folder.id.clone());
                    self.animator.show_nav_feedback("FOLDER", &folder.name);
                    self.emit_state_changed();
                }
                SlotConfig::Empty => {
                    self.pressed_actions.remove(&key_idx);
                }
            }
        } else {
            let was_long = self.long_fired.remove(&key_idx).map(|(_, v)| v).unwrap_or(false);
            let used_dial = self.dial_used.remove(&key_idx).map(|(_, v)| v).unwrap_or(false);
            let _ = self.press_times.remove(&key_idx);
            let down_entry = self.pressed_actions.remove(&key_idx).map(|(_, v)| v);
            self.active_hold_stack
                .lock()
                .unwrap()
                .retain(|(k, _, _)| *k != key_idx);
            if let Some((action, down_has_hold_dial)) = down_entry {
                if action.plugin_uuid.is_some() {
                    let row = key_idx / 3;
                    let col = key_idx % 3;
                    self.ws_hub.send_key_event(&action, "keyUp", row, col);
                } else if (action.long_press.is_some() || down_has_hold_dial)
                    && !was_long
                    && !used_dial
                {
                    let me = self.clone();
                    tokio::spawn(async move {
                        me.execute_action(&action, Some(key_idx)).await;
                    });
                }
            }
        }

        if !immediate_feedback {
            self.animator.request_render(false);
        }
        self.emit_ui(if down { "key_down" } else { "key_up" }, key_idx, 0, None);
    }

    pub fn handle_encoder_rotate(self: &Arc<Self>, delta: i8) {
        if delta == 0 {
            return;
        }
        if self.devices.is_sleeping() || self.animator.is_screensaver() {
            self.devices.set_sleeping(false);
            self.animator.set_screensaver(false);
        }
        self.emit_ui("enc_rotate", 0, delta, None);

        // Contextual Hold-Key + Turn-Encoder override (e.g. hold RGB key and twist knob for brightness!)
        let active_hold = self.active_hold_stack.lock().unwrap().last().cloned();
        if let Some((held_key, held_action, hold_mode)) = active_hold {
            self.dial_used.insert(held_key, true);
            let me = self.clone();
            tokio::spawn(async move {
                me.apply_encoder_hold(&held_action, &hold_mode, delta).await;
            });
            return;
        }

        let prof = self.store.active_profile();
        if let Some(ref p_act) = prof.encoder.plugin_action {
            if p_act.plugin_uuid.is_some() {
                self.ws_hub.send_dial_rotate(p_act, delta as i32);
                self.animator
                    .show_feedback(&p_act.name, if delta > 0 { "ROT +" } else { "ROT -" }, None);
                return;
            }
        }
        let target = if delta > 0 {
            prof.encoder.right
        } else {
            prof.encoder.left
        };
        if let Some(act) = target {
            let me = self.clone();
            let ticks = delta.unsigned_abs().min(8);
            tokio::spawn(async move {
                for _ in 0..ticks {
                    me.execute_action(&act, None).await;
                }
            });
        }
    }

    pub fn handle_encoder_button(self: &Arc<Self>, down: bool) {
        if down {
            let now = Instant::now();
            let mut last = self.last_enc_press.lock().unwrap();
            if let Some(prev) = *last {
                if now.duration_since(prev) < Duration::from_millis(80) {
                    return;
                }
            }
            *last = Some(now);
        }
        if down && (self.devices.is_sleeping() || self.animator.is_screensaver()) {
            self.devices.set_sleeping(false);
            self.animator.set_screensaver(false);
        }
        self.emit_ui(if down { "enc_down" } else { "enc_up" }, 0, 0, None);
        let prof = self.store.active_profile();
        if let Some(ref p_act) = prof.encoder.plugin_action {
            if p_act.plugin_uuid.is_some() {
                self.ws_hub
                    .send_dial_event(p_act, if down { "dialDown" } else { "dialUp" });
                return;
            }
        }
        if down {
            if let Some(act) = prof.encoder.press {
                let me = self.clone();
                tokio::spawn(async move {
                    me.execute_action(&act, None).await;
                });
            }
        }
    }

    pub async fn execute_action(self: &Arc<Self>, action: &ActionInstance, _key_idx: Option<u8>) {
        let title = action.current_visual().title.clone();
        let res = self.run_builtin(&action.id, &action.action_uuid, &action.settings, action.active_state).await;
        match res {
            Ok(Some((fb_title, fb_sub, progress))) => {
                if matches!(
                    action.action_uuid.as_str(),
                    "builtin.switch_profile" | "builtin.switch_page" | "builtin.back"
                ) {
                    self.animator.show_nav_feedback(fb_title, fb_sub);
                } else {
                    self.animator.show_feedback(fb_title, fb_sub, progress);
                }
            }
            Ok(None) => {
                self.animator.show_feedback(
                    if title.is_empty() { action.name.as_str() } else { title.as_str() },
                    "OK",
                    None,
                );
            }
            Err(err) => {
                tracing::warn!("Action {} failed: {err}", action.action_uuid);
                self.animator.show_feedback("ERROR", &action.name, None);
                self.emit_ui("toast", 0, 0, Some(format!("{}: {err}", action.name)));
            }
        }
    }

    async fn run_builtin(
        self: &Arc<Self>,
        action_id: &str,
        uuid: &str,
        settings: &Value,
        active_state: usize,
    ) -> anyhow::Result<Option<(String, String, Option<f32>)>> {
        match uuid {
            "builtin.hotkey" => {
                let combo = settings.get("combo").and_then(|v| v.as_str()).unwrap_or("");
                send_hotkey_combo_async(combo.to_string()).await?;
                Ok(Some(("HOTKEY".into(), combo.to_string(), None)))
            }
            "builtin.text" => {
                let text = settings.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let delay = settings.get("delay_ms").and_then(|v| v.as_u64()).unwrap_or(10);
                let enter = settings.get("press_enter").and_then(|v| v.as_bool()).unwrap_or(false);
                type_text_macro_async(text, delay, enter).await?;
                Ok(Some(("MACRO".into(), "TYPED".into(), None)))
            }
            "builtin.open_app" => {
                let path = settings.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                let args = settings.get("args").and_then(|v| v.as_str()).unwrap_or("");
                let cwd = settings.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
                if path.is_empty() {
                    return Ok(Some(("APP".into(), "NO PATH".into(), None)));
                }
                #[cfg(target_os = "macos")]
                if path.ends_with(".app") {
                    let mut c = Command::new("open");
                    c.arg("-a").arg(path);
                    if !args.is_empty() {
                        c.arg("--args").args(args.split_whitespace());
                    }
                    c.spawn()?;
                    return Ok(Some(("LAUNCH".into(), "OK".into(), None)));
                }
                let mut cmd = Command::new(path);
                if !args.is_empty() {
                    cmd.args(args.split_whitespace());
                }
                if !cwd.is_empty() {
                    cmd.current_dir(cwd);
                }
                cmd.spawn()?;
                Ok(Some(("LAUNCH".into(), "OK".into(), None)))
            }
            "builtin.open_url" => {
                let url = settings.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                if !url.is_empty() {
                    open_target_os(url)?;
                }
                Ok(Some(("OPEN".into(), "URL OK".into(), None)))
            }
            "builtin.shell" => {
                let script = settings.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if script.trim().is_empty() {
                    return Ok(None);
                }
                tokio::task::spawn_blocking(move || {
                    #[cfg(target_os = "windows")]
                    {
                        use std::os::windows::process::CommandExt;
                        Command::new("cmd")
                            .args(["/C", &script])
                            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                            .spawn()?;
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        Command::new("sh").args(["-c", &script]).spawn()?;
                    }
                    anyhow::Ok(())
                })
                .await??;
                Ok(Some(("SHELL".into(), "SENT".into(), None)))
            }
            "builtin.media" => {
                let cmd = settings.get("command").and_then(|v| v.as_str()).unwrap_or("play_pause");
                let fb = trigger_media_command_async(cmd.to_string()).await?;
                if let Some((label, progress)) = fb {
                    let hdr = if cmd == "mute" { "AUDIO" } else { "VOLUME" };
                    Ok(Some((hdr.into(), label, progress)))
                } else {
                    Ok(Some(("MEDIA".into(), cmd.to_uppercase(), None)))
                }
            }
            "builtin.soundboard" => {
                let stop_all = settings.get("stop_all").and_then(|v| v.as_bool()).unwrap_or(false);
                if stop_all {
                    self.audio.stop_all();
                    return Ok(Some(("AUDIO".into(), "STOPPED".into(), None)));
                }
                let path = settings.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let vol = settings.get("volume").and_then(|v| v.as_f64()).unwrap_or(0.85) as f32;
                if path.is_empty() {
                    return Ok(Some(("AUDIO".into(), "NO FILE".into(), None)));
                }
                self.audio.play(path, vol);
                Ok(Some(("SFX".into(), "PLAYING".into(), None)))
            }
            "builtin.switch_profile" => {
                let pid = settings.get("profile_id").and_then(|v| v.as_str()).unwrap_or("");
                if !pid.is_empty() {
                    let prof = self.store.switch_profile(pid)?;
                    self.devices.set_flip(prof.oled.flip);
                    self.devices.set_brightness(prof.oled.brightness);
                    self.devices.set_rgb(prof.rgb.clone());
                    self.animator.request_render(false);
                    self.emit_state_changed();
                    return Ok(Some(("PROFILE".into(), prof.name, None)));
                }
                Ok(None)
            }
            "builtin.switch_page" => {
                let prof = self.store.active_profile();
                let count = prof.pages.len().max(1);
                let cur = self.store.active_page_index();
                let mode = settings.get("mode").and_then(|v| v.as_str()).unwrap_or("next");
                let target = match mode {
                    "prev" => (cur + count - 1) % count,
                    "specific" => settings.get("page").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                    _ => (cur + 1) % count,
                };
                let new_idx = self.store.switch_page(target)?;
                self.animator.request_render(false);
                self.emit_state_changed();
                Ok(Some(("PAGE".into(), format!("{}/{}", new_idx + 1, count), None)))
            }
            "builtin.back" => {
                self.store.exit_folder();
                self.animator.request_render(false);
                self.emit_state_changed();
                Ok(Some(("FOLDER".into(), "BACK".into(), None)))
            }
            "builtin.multi_action" => {
                if let Some(steps) = settings.get("steps").and_then(|v| v.as_array()) {
                    self.run_steps(action_id, steps).await;
                }
                Ok(Some(("MULTI".into(), "DONE".into(), None)))
            }
            "builtin.multi_action_switch" => {
                let key = if active_state == 0 { "steps_a" } else { "steps_b" };
                if let Some(steps) = settings.get(key).and_then(|v| v.as_array()) {
                    self.run_steps(action_id, steps).await;
                }
                let next_state = if active_state == 0 { 1 } else { 0 };
                let _ = self.store.update_action_by_context(action_id, |a| {
                    a.active_state = next_state;
                });
                self.emit_state_changed();
                Ok(Some(("SWITCH".into(), format!("STATE {next_state}"), None)))
            }
            "builtin.webhook" => {
                let method = settings
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GET")
                    .to_ascii_uppercase();
                let url = settings.get("url").and_then(|v| v.as_str()).unwrap_or("");
                if url.is_empty() {
                    return Ok(Some(("HTTP".into(), "NO URL".into(), None)));
                }
                let mut req = match method.as_str() {
                    "POST" => self.http.post(url),
                    "PUT" => self.http.put(url),
                    "DELETE" => self.http.delete(url),
                    _ => self.http.get(url),
                };
                if let Some(hdrs) = settings.get("headers").and_then(|v| v.as_str()) {
                    if let Ok(map) = serde_json::from_str::<serde_json::Map<String, Value>>(hdrs) {
                        for (k, v) in map {
                            if let Some(s) = v.as_str() {
                                req = req.header(k, s);
                            }
                        }
                    }
                }
                if let Some(body) = settings.get("body").and_then(|v| v.as_str()) {
                    if !body.is_empty() && method != "GET" {
                        req = req.body(body.to_string());
                    }
                }
                let resp = req.send().await?;
                let status = resp.status();
                Ok(Some(("HTTP".into(), format!("{}", status.as_u16()), None)))
            }
            "builtin.hardware_oled" => {
                let cmd = settings.get("command").and_then(|v| v.as_str()).unwrap_or("cycle_mode");
                match cmd {
                    "toggle_sleep" => {
                        self.devices.set_sleeping(false);
                        Ok(Some(("OLED".into(), "SLEEP OFF".into(), None)))
                    }
                    "toggle_flip" => {
                        let next = !self.devices.flip();
                        self.devices.set_flip(next);
                        let _ = self.store.update(|st| {
                            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                                p.oled.flip = next;
                            }
                        });
                        self.emit_state_changed();
                        Ok(Some(("OLED".into(), if next { "FLIP 180" } else { "NORMAL" }.into(), None)))
                    }
                    "brightness_delta" => {
                        let delta = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(15) as i16;
                        let cur = self.devices.brightness() as i16;
                        let next = (cur + delta).clamp(5, 100) as u8;
                        self.devices.set_brightness(next);
                        let _ = self.store.update(|st| {
                            if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                                p.oled.brightness = next;
                            }
                        });
                        self.emit_state_changed();
                        Ok(Some((
                            "BRIGHT".into(),
                            format!("{next}%"),
                            Some(next as f32 / 100.0),
                        )))
                    }
                    _ => {
                        let rev = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(1) < 0;
                        let next_mode = self.store.update(|st| {
                            let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                            p.oled.mode = if rev {
                                match p.oled.mode {
                                    OledMode::SmartGrid => OledMode::Screensaver,
                                    OledMode::CustomText => OledMode::SmartGrid,
                                    OledMode::Media => OledMode::CustomText,
                                    OledMode::Screensaver => OledMode::Media,
                                }
                            } else {
                                match p.oled.mode {
                                    OledMode::SmartGrid => OledMode::CustomText,
                                    OledMode::CustomText => OledMode::Media,
                                    OledMode::Media => OledMode::Screensaver,
                                    OledMode::Screensaver => OledMode::SmartGrid,
                                }
                            };
                            Some(p.oled.mode.clone())
                        })?;
                        self.animator.request_render(false);
                        self.emit_state_changed();
                        Ok(Some(("OLED".into(), format!("{next_mode:?}").to_uppercase(), None)))
                    }
                }
            }
            "builtin.hardware_rgb" => {
                let cmd = settings.get("command").and_then(|v| v.as_str()).unwrap_or("toggle");
                let rgb = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    match cmd {
                        "toggle" => p.rgb.enabled = !p.rgb.enabled,
                        "set_mode" => {
                            let m = settings.get("mode").and_then(|v| v.as_str()).unwrap_or("breathing");
                            p.rgb.enabled = true;
                            p.rgb.mode = match m {
                                "static" => RgbMode::Static,
                                "swirl" => RgbMode::Swirl,
                                "rainbow" => RgbMode::Rainbow,
                                "breathing_rainbow" => RgbMode::BreathingRainbow,
                                "knight" => RgbMode::Knight,
                                "dual_gradient" => RgbMode::DualGradient,
                                "comet" => RgbMode::Comet,
                                _ => RgbMode::Breathing,
                            };
                        }
                        "cycle_mode" => {
                            let d = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(1) as i8;
                            p.rgb.enabled = true;
                            p.rgb.mode = p.rgb.mode.cycle(d);
                        }
                        "brightness_delta" => {
                            let d = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(15) as i16;
                            if d > 0 {
                                p.rgb.enabled = true;
                            }
                            p.rgb.val = (p.rgb.val as i16 + d).clamp(5, RGB_SAFE_VAL_LIMIT as i16) as u8;
                        }
                        "speed_delta" => {
                            let d = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(1) as i16;
                            p.rgb.speed = (p.rgb.speed as i16 + d).clamp(1, 10) as u8;
                        }
                        "hue_delta" => {
                            let d = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(8) as i16;
                            p.rgb.hue = (p.rgb.hue as i16 + d).rem_euclid(256) as u8;
                            p.rgb.color_hex = hsv255_to_hex(p.rgb.hue, p.rgb.sat);
                        }
                        "sat_delta" => {
                            let d = settings.get("delta").and_then(|v| v.as_i64()).unwrap_or(10) as i16;
                            p.rgb.sat = (p.rgb.sat as i16 + d).clamp(0, 255) as u8;
                            p.rgb.color_hex = hsv255_to_hex(p.rgb.hue, p.rgb.sat);
                        }
                        _ => {}
                    }
                    Some(p.rgb.clone())
                })?;
                if let Some(cfg) = rgb {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    let (title, sub, prog) = match cmd {
                        "brightness_delta" => (
                            "RGB BRI".into(),
                            if cfg.enabled {
                                format!("{}/{}", cfg.clamped_val(), RGB_SAFE_VAL_LIMIT)
                            } else {
                                "OFF".into()
                            },
                            Some(cfg.clamped_val() as f32 / RGB_SAFE_VAL_LIMIT as f32),
                        ),
                        "speed_delta" => (
                            "RGB SPD".into(),
                            format!("{}/10", cfg.clamped_speed()),
                            Some(cfg.clamped_speed() as f32 / 10.0),
                        ),
                        "hue_delta" => (
                            "RGB HUE".into(),
                            format!("{}/255", cfg.hue),
                            Some(cfg.hue as f32 / 255.0),
                        ),
                        "sat_delta" => (
                            "RGB SAT".into(),
                            format!("{}/255", cfg.sat),
                            Some(cfg.sat as f32 / 255.0),
                        ),
                        _ => (
                            "RGB".into(),
                            if cfg.enabled {
                                format!("{:?}", cfg.mode).to_uppercase()
                            } else {
                                "OFF".into()
                            },
                            Some(cfg.clamped_val() as f32 / RGB_SAFE_VAL_LIMIT as f32),
                        ),
                    };
                    return Ok(Some((title, sub, prog)));
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    async fn apply_encoder_hold(
        self: &Arc<Self>,
        action: &ActionInstance,
        mode: &EncoderHoldMode,
        delta: i8,
    ) {
        let sign = if delta >= 0 { 1i16 } else { -1i16 };
        let ticks = delta.unsigned_abs().clamp(1, 8) as i16;
        let custom_step = action
            .settings
            .get("delta")
            .and_then(|v| v.as_i64())
            .map(|d| d.abs() as i16)
            .filter(|&d| d > 0);

        match mode {
            EncoderHoldMode::Auto | EncoderHoldMode::None => {}
            EncoderHoldMode::RgbBrightness => {
                let step = custom_step.unwrap_or(12).clamp(1, 50) * sign * ticks;
                if let Ok(Some(cfg)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    if step > 0 {
                        p.rgb.enabled = true;
                    }
                    p.rgb.val = (p.rgb.val as i16 + step).clamp(5, RGB_SAFE_VAL_LIMIT as i16) as u8;
                    Some(p.rgb.clone())
                }) {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "RGB BRI",
                        format!("{}/{}", cfg.clamped_val(), RGB_SAFE_VAL_LIMIT),
                        Some(cfg.clamped_val() as f32 / RGB_SAFE_VAL_LIMIT as f32),
                    );
                }
            }
            EncoderHoldMode::RgbSpeed => {
                let step = sign * ticks;
                if let Ok(Some(cfg)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    p.rgb.speed = (p.rgb.speed as i16 + step).clamp(1, 10) as u8;
                    Some(p.rgb.clone())
                }) {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "RGB SPD",
                        format!("{}/10", cfg.clamped_speed()),
                        Some(cfg.clamped_speed() as f32 / 10.0),
                    );
                }
            }
            EncoderHoldMode::RgbHue => {
                let step = custom_step.unwrap_or(8).clamp(1, 32) * sign * ticks;
                if let Ok(Some(cfg)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    p.rgb.hue = (p.rgb.hue as i16 + step).rem_euclid(256) as u8;
                    p.rgb.color_hex = hsv255_to_hex(p.rgb.hue, p.rgb.sat);
                    Some(p.rgb.clone())
                }) {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "RGB HUE",
                        format!("{}/255", cfg.hue),
                        Some(cfg.hue as f32 / 255.0),
                    );
                }
            }
            EncoderHoldMode::RgbSaturation => {
                let step = custom_step.unwrap_or(10).clamp(1, 40) * sign * ticks;
                if let Ok(Some(cfg)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    p.rgb.sat = (p.rgb.sat as i16 + step).clamp(0, 255) as u8;
                    p.rgb.color_hex = hsv255_to_hex(p.rgb.hue, p.rgb.sat);
                    Some(p.rgb.clone())
                }) {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "RGB SAT",
                        format!("{}/255", cfg.sat),
                        Some(cfg.sat as f32 / 255.0),
                    );
                }
            }
            EncoderHoldMode::RgbMode => {
                if let Ok(Some(cfg)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    p.rgb.enabled = true;
                    p.rgb.mode = p.rgb.mode.cycle(delta);
                    Some(p.rgb.clone())
                }) {
                    self.devices.set_rgb(cfg.clone());
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "RGB MODE",
                        format!("{:?}", cfg.mode).to_uppercase(),
                        None,
                    );
                }
            }
            EncoderHoldMode::OledBrightness => {
                let step = custom_step.unwrap_or(5).clamp(1, 25) * sign * ticks;
                let cur = self.devices.brightness() as i16;
                let next = (cur + step).clamp(5, 100) as u8;
                self.devices.set_brightness(next);
                let _ = self.store.update(|st| {
                    if let Some(p) = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id) {
                        p.oled.brightness = next;
                    }
                });
                self.emit_state_changed();
                self.animator
                    .show_feedback("OLED BRI", format!("{next}%"), Some(next as f32 / 100.0));
            }
            EncoderHoldMode::OledMode => {
                if let Ok(Some(next_mode)) = self.store.update(|st| {
                    let p = st.profiles.iter_mut().find(|p| p.id == st.active_profile_id)?;
                    p.oled.mode = if sign >= 0 {
                        match p.oled.mode {
                            OledMode::SmartGrid => OledMode::CustomText,
                            OledMode::CustomText => OledMode::Media,
                            OledMode::Media => OledMode::Screensaver,
                            OledMode::Screensaver => OledMode::SmartGrid,
                        }
                    } else {
                        match p.oled.mode {
                            OledMode::SmartGrid => OledMode::Screensaver,
                            OledMode::CustomText => OledMode::SmartGrid,
                            OledMode::Media => OledMode::CustomText,
                            OledMode::Screensaver => OledMode::Media,
                        }
                    };
                    Some(p.oled.mode.clone())
                }) {
                    self.animator.request_render(false);
                    self.emit_state_changed();
                    self.animator
                        .show_feedback("OLED", format!("{next_mode:?}").to_uppercase(), None);
                }
            }
            EncoderHoldMode::SystemVolume => {
                let cmd = if sign > 0 { "vol_up" } else { "vol_down" };
                for _ in 0..ticks {
                    if let Ok(Some((lbl, prog))) = trigger_media_command_async(cmd.to_string()).await {
                        self.animator.show_feedback("VOLUME", lbl, prog);
                    }
                }
            }
            EncoderHoldMode::MediaTrack => {
                let cmd = if sign > 0 { "next" } else { "prev" };
                let _ = trigger_media_command_async(cmd.to_string()).await;
                self.animator
                    .show_feedback("MEDIA", if sign > 0 { "NEXT" } else { "PREV" }, None);
            }
            EncoderHoldMode::Page => {
                let prof = self.store.active_profile();
                let count = prof.pages.len().max(1) as isize;
                let cur = self.store.active_page_index() as isize;
                let target = (cur + sign as isize).rem_euclid(count) as usize;
                if let Ok(new_idx) = self.store.switch_page(target) {
                    self.animator.request_render(false);
                    self.emit_state_changed();
                    self.animator
                        .show_nav_feedback("PAGE", format!("{}/{}", new_idx + 1, count));
                }
            }
            EncoderHoldMode::Profile => {
                let snap = self.store.snapshot();
                if snap.profiles.len() > 1 {
                    let cur = snap
                        .profiles
                        .iter()
                        .position(|p| p.id == snap.active_profile_id)
                        .unwrap_or(0) as isize;
                    let target = (cur + sign as isize).rem_euclid(snap.profiles.len() as isize) as usize;
                    let pid = snap.profiles[target].id.clone();
                    if let Ok(prof) = self.store.switch_profile(&pid) {
                        self.devices.set_flip(prof.oled.flip);
                        self.devices.set_brightness(prof.oled.brightness);
                        self.devices.set_rgb(prof.rgb.clone());
                        self.animator.request_render(false);
                        self.emit_state_changed();
                        self.animator.show_nav_feedback("PROFILE", prof.name);
                    }
                }
            }
            EncoderHoldMode::SoundVolume => {
                let action_id = action.id.clone();
                let step = 0.05f64 * sign as f64 * ticks as f64;
                if let Ok(Some(next_vol)) = {
                    let mut out_vol = None;
                    let res = self.store.update_action_by_context(&action_id, |a| {
                        let cur = a.settings.get("volume").and_then(|v| v.as_f64()).unwrap_or(0.85);
                        let nv = ((cur + step).clamp(0.05, 1.50) * 100.0).round() / 100.0;
                        a.settings["volume"] = serde_json::json!(nv);
                        out_vol = Some(nv);
                    });
                    res.map(|_| out_vol)
                } {
                    self.emit_state_changed();
                    self.animator.show_feedback(
                        "SFX VOL",
                        format!("{}%", (next_vol * 100.0).round() as u32),
                        Some((next_vol as f32 / 1.5).clamp(0.0, 1.0)),
                    );
                }
            }
        }
    }

    async fn run_steps(self: &Arc<Self>, parent_id: &str, steps: &[Value]) {
        for step in steps {
            if let Some(delay) = step.get("delay_ms").and_then(|v| v.as_u64()) {
                if delay > 0 {
                    tokio::time::sleep(Duration::from_millis(delay.min(30_000))).await;
                }
                continue;
            }
            if let Some(au) = step.get("action_uuid").and_then(|v| v.as_str()) {
                if au == "builtin.multi_action" || au == "builtin.multi_action_switch" {
                    continue; // Avoid infinite recursion
                }
                let st = step.get("settings").cloned().unwrap_or_else(|| serde_json::json!({}));
                let _ = Box::pin(self.run_builtin(parent_id, au, &st, 0)).await;
            }
        }
    }
}

pub fn open_target_os(target: &str) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(target).spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open").arg(target).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", target])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()?;
    }
    Ok(())
}

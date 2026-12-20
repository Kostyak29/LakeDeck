use crate::actions::executor::open_target_os;
use crate::plugins::process::{append_plugin_log, PluginProcessManager};
use crate::state::models::{ActionInstance, SlotConfig};
use crate::state::store::{RuntimeBadge, StateStore};
use chrono::Utc;
use dashmap::DashMap;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

type Tx = mpsc::UnboundedSender<String>;

pub struct PluginWsHub {
    store: Arc<StateStore>,
    process_mgr: RwLock<Option<Arc<PluginProcessManager>>>,
    plugins: DashMap<String, Tx>,
    inspectors: DashMap<String, Tx>, // keyed by pi_uuid ("pi:<context>")
    app_handle: RwLock<Option<AppHandle>>,
}

impl PluginWsHub {
    pub fn new(store: Arc<StateStore>) -> Arc<Self> {
        Arc::new(Self {
            store,
            process_mgr: RwLock::new(None),
            plugins: DashMap::new(),
            inspectors: DashMap::new(),
            app_handle: RwLock::new(None),
        })
    }

    pub fn attach_process_mgr(&self, mgr: Arc<PluginProcessManager>) {
        *self.process_mgr.write().unwrap() = Some(mgr);
    }

    pub fn attach_app(&self, app: AppHandle) {
        *self.app_handle.write().unwrap() = Some(app);
    }

    pub fn has_connected_plugins(&self) -> bool {
        !self.plugins.is_empty()
    }

    fn emit_ui_refresh(&self) {
        let app_opt = self.app_handle.read().unwrap().clone();
        if let Some(app) = app_opt {
            let _ = app.emit("state-updated", ());
        }
    }

    pub fn send_to_plugin(&self, plugin_uuid: &str, msg: &Value) {
        if let Some(tx) = self.plugins.get(plugin_uuid) {
            let _ = tx.send(msg.to_string());
        }
    }

    pub fn send_to_pi(&self, context: &str, msg: &Value) {
        let key = format!("pi:{context}");
        if let Some(tx) = self.inspectors.get(&key) {
            let _ = tx.send(msg.to_string());
        }
    }

    pub fn broadcast_device_connect(&self, connected: bool) {
        let ev = if connected {
            "deviceDidConnect"
        } else {
            "deviceDidDisconnect"
        };
        let payload = json!({
            "event": ev,
            "device": "lake-macropad-3x3",
            "deviceInfo": {
                "name": "LAKE Macropad 3x3",
                "size": { "columns": 3, "rows": 3 },
                "type": 0
            }
        });
        for kv in self.plugins.iter() {
            let _ = kv.value().send(payload.to_string());
        }
    }

    pub fn broadcast_app_event(&self, app_name: &str, launched: bool) {
        let ev = if launched {
            "applicationDidLaunch"
        } else {
            "applicationDidTerminate"
        };
        let msg = json!({
            "event": ev,
            "payload": { "application": app_name }
        });
        for kv in self.plugins.iter() {
            let _ = kv.value().send(msg.to_string());
        }
    }

    pub fn send_will_appear_all(&self, plugin_uuid: &str) {
        let slots = self.store.effective_slots();
        for (i, slot) in slots.iter().enumerate() {
            if let SlotConfig::Action { action } = slot {
                if action.plugin_uuid.as_deref() == Some(plugin_uuid) {
                    self.send_will_appear(action, (i / 3) as u8, (i % 3) as u8);
                }
            }
        }
        if let Some(enc) = self.store.active_profile().encoder.plugin_action {
            if enc.plugin_uuid.as_deref() == Some(plugin_uuid) {
                self.send_will_appear(&enc, 0, 0);
            }
        }
    }

    pub fn send_will_appear(&self, action: &ActionInstance, row: u8, col: u8) {
        let Some(ref puuid) = action.plugin_uuid else {
            return;
        };
        let msg = json!({
            "action": action.action_uuid,
            "event": "willAppear",
            "context": action.id,
            "device": "lake-macropad-3x3",
            "payload": {
                "settings": action.settings,
                "coordinates": { "column": col, "row": row },
                "state": action.active_state,
                "isInMultiAction": false,
                "controller": if action.controller.is_empty() { "Keypad" } else { &action.controller }
            }
        });
        self.send_to_plugin(puuid, &msg);
    }

    pub fn send_will_disappear(&self, action: &ActionInstance, row: u8, col: u8) {
        let Some(ref puuid) = action.plugin_uuid else {
            return;
        };
        let msg = json!({
            "action": action.action_uuid,
            "event": "willDisappear",
            "context": action.id,
            "device": "lake-macropad-3x3",
            "payload": {
                "settings": action.settings,
                "coordinates": { "column": col, "row": row },
                "state": action.active_state,
                "isInMultiAction": false,
                "controller": if action.controller.is_empty() { "Keypad" } else { &action.controller }
            }
        });
        self.send_to_plugin(puuid, &msg);
    }

    pub fn send_key_event(&self, action: &ActionInstance, event_name: &str, row: u8, col: u8) {
        let Some(ref puuid) = action.plugin_uuid else {
            return;
        };
        let msg = json!({
            "action": action.action_uuid,
            "event": event_name,
            "context": action.id,
            "device": "lake-macropad-3x3",
            "payload": {
                "settings": action.settings,
                "coordinates": { "column": col, "row": row },
                "state": action.active_state,
                "isInMultiAction": false
            }
        });
        self.send_to_plugin(puuid, &msg);
    }

    pub fn send_dial_rotate(&self, action: &ActionInstance, ticks: i32) {
        let Some(ref puuid) = action.plugin_uuid else {
            return;
        };
        let msg = json!({
            "action": action.action_uuid,
            "event": "dialRotate",
            "context": action.id,
            "device": "lake-macropad-3x3",
            "payload": {
                "settings": action.settings,
                "coordinates": { "column": 0, "row": 0 },
                "ticks": ticks,
                "pressed": false,
                "controller": "Encoder"
            }
        });
        self.send_to_plugin(puuid, &msg);
    }

    pub fn send_dial_event(&self, action: &ActionInstance, event_name: &str) {
        let Some(ref puuid) = action.plugin_uuid else {
            return;
        };
        let msg = json!({
            "action": action.action_uuid,
            "event": event_name,
            "context": action.id,
            "device": "lake-macropad-3x3",
            "payload": {
                "settings": action.settings,
                "coordinates": { "column": 0, "row": 0 },
                "controller": "Encoder"
            }
        });
        self.send_to_plugin(puuid, &msg);
    }

    pub fn notify_pi_visibility(&self, context: &str, appeared: bool) {
        if let Some(action) = self.store.find_action_by_context(context) {
            if let Some(ref puuid) = action.plugin_uuid {
                let msg = json!({
                    "action": action.action_uuid,
                    "event": if appeared { "propertyInspectorDidAppear" } else { "propertyInspectorDidDisappear" },
                    "context": action.id,
                    "device": "lake-macropad-3x3"
                });
                self.send_to_plugin(puuid, &msg);
            }
        }
    }

    pub async fn start_server(self: &Arc<Self>, preferred_port: u16) -> u16 {
        let listener = match TcpListener::bind(("127.0.0.1", preferred_port)).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("bind ephemeral WS port"),
        };
        let bound_port = listener.local_addr().unwrap().port();
        tracing::info!("Plugin WebSocket server listening on ws://127.0.0.1:{bound_port}");

        let hub = self.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let h = hub.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_connection(h, stream).await {
                        tracing::debug!("WS client closed: {e}");
                    }
                });
            }
        });
        bound_port
    }

    fn handle_message(&self, raw: &str, tx: &Tx, registered_plugin: &mut Option<String>, registered_pi: &mut Option<String>) {
        let Ok(msg) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let event = msg.get("event").and_then(|v| v.as_str()).unwrap_or("");
        let context = msg.get("context").and_then(|v| v.as_str()).unwrap_or("");
        let payload = msg.get("payload").cloned().unwrap_or_else(|| json!({}));

        match event {
            "registerPlugin" => {
                if let Some(uuid) = msg.get("uuid").and_then(|v| v.as_str()) {
                    *registered_plugin = Some(uuid.to_string());
                    self.plugins.insert(uuid.to_string(), tx.clone());
                    tracing::info!("Plugin registered via WS: {uuid}");
                    self.broadcast_device_connect(true);
                    self.send_will_appear_all(uuid);
                }
            }
            "registerPropertyInspector" => {
                if let Some(uuid) = msg.get("uuid").and_then(|v| v.as_str()) {
                    let key = uuid.to_string();
                    *registered_pi = Some(key.clone());
                    self.inspectors.insert(key.clone(), tx.clone());
                    if let Some(ctx) = key.strip_prefix("pi:") {
                        self.notify_pi_visibility(ctx, true);
                    }
                }
            }
            "setTitle" => {
                let title = payload.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut entry = self.store.runtime_overrides.entry(context.to_string()).or_default();
                entry.title = Some(title);
                drop(entry);
                self.emit_ui_refresh();
            }
            "setImage" => {
                let img = payload.get("image").and_then(|v| v.as_str()).map(String::from);
                let mut entry = self.store.runtime_overrides.entry(context.to_string()).or_default();
                entry.image_data_uri = img.filter(|s| !s.is_empty());
                drop(entry);
                self.emit_ui_refresh();
            }
            "setState" => {
                let state = payload.get("state").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let _ = self.store.update_action_by_context(context, |a| {
                    a.active_state = state.min(1);
                });
                self.emit_ui_refresh();
            }
            "setSettings" => {
                let _ = self.store.update_action_by_context(context, |a| {
                    a.settings = payload.clone();
                });
                if let Some(act) = self.store.find_action_by_context(context) {
                    let echo = json!({
                        "action": act.action_uuid,
                        "event": "didReceiveSettings",
                        "context": context,
                        "device": "lake-macropad-3x3",
                        "payload": { "settings": payload }
                    });
                    if let Some(ref puuid) = act.plugin_uuid {
                        self.send_to_plugin(puuid, &echo);
                    }
                    self.send_to_pi(context, &echo);
                }
                self.emit_ui_refresh();
            }
            "getSettings" => {
                if let Some(act) = self.store.find_action_by_context(context) {
                    let reply = json!({
                        "action": act.action_uuid,
                        "event": "didReceiveSettings",
                        "context": context,
                        "device": "lake-macropad-3x3",
                        "payload": { "settings": act.settings }
                    });
                    let _ = tx.send(reply.to_string());
                }
            }
            "setGlobalSettings" => {
                let puuid = registered_plugin
                    .clone()
                    .or_else(|| {
                        registered_pi
                            .as_ref()
                            .and_then(|k| k.strip_prefix("pi:"))
                            .and_then(|ctx| self.store.find_action_by_context(ctx))
                            .and_then(|a| a.plugin_uuid)
                    })
                    .unwrap_or_else(|| context.to_string());
                let _ = self.store.set_global_settings(&puuid, payload.clone());
                let echo = json!({
                    "event": "didReceiveGlobalSettings",
                    "payload": { "settings": payload }
                });
                self.send_to_plugin(&puuid, &echo);
            }
            "getGlobalSettings" => {
                let puuid = registered_plugin
                    .clone()
                    .or_else(|| {
                        self.store
                            .find_action_by_context(context)
                            .and_then(|a| a.plugin_uuid)
                    })
                    .unwrap_or_else(|| context.to_string());
                let settings = self.store.get_global_settings(&puuid);
                let reply = json!({
                    "event": "didReceiveGlobalSettings",
                    "payload": { "settings": settings }
                });
                let _ = tx.send(reply.to_string());
            }
            "sendToPropertyInspector" => {
                if let Some(act) = self.store.find_action_by_context(context) {
                    let fwd = json!({
                        "action": act.action_uuid,
                        "event": "sendToPropertyInspector",
                        "context": context,
                        "payload": payload
                    });
                    self.send_to_pi(context, &fwd);
                }
            }
            "sendToPlugin" => {
                if let Some(act) = self.store.find_action_by_context(context) {
                    if let Some(ref puuid) = act.plugin_uuid {
                        let fwd = json!({
                            "action": act.action_uuid,
                            "event": "sendToPlugin",
                            "context": context,
                            "payload": payload
                        });
                        self.send_to_plugin(puuid, &fwd);
                    }
                }
            }
            "openUrl" => {
                if let Some(url) = payload.get("url").and_then(|v| v.as_str()) {
                    let _ = open_target_os(url);
                }
            }
            "logMessage" => {
                let text = payload.get("message").and_then(|v| v.as_str()).unwrap_or("");
                let puuid = registered_plugin.as_deref().unwrap_or("unknown");
                let log_path = self.store.logs_dir.join(format!("{puuid}.log"));
                append_plugin_log(&log_path, "LOG", text);
            }
            "showOk" | "showAlert" => {
                let kind = if event == "showOk" { "ok" } else { "alert" };
                let mut entry = self.store.runtime_overrides.entry(context.to_string()).or_default();
                entry.badge = Some(RuntimeBadge {
                    kind: kind.to_string(),
                    expires_at_ms: Utc::now().timestamp_millis() + 1800,
                });
                drop(entry);
                self.emit_ui_refresh();
            }
            "switchToProfile" => {
                if let Some(name) = payload.get("profile").and_then(|v| v.as_str()) {
                    let id = self
                        .store
                        .snapshot()
                        .profiles
                        .into_iter()
                        .find(|p| p.name.eq_ignore_ascii_case(name))
                        .map(|p| p.id);
                    if let Some(pid) = id {
                        let _ = self.store.switch_profile(&pid);
                        self.emit_ui_refresh();
                    }
                }
            }
            "setFeedback" => {
                if let Some(title) = payload.get("title").and_then(|v| v.as_str()) {
                    let mut entry = self.store.runtime_overrides.entry(context.to_string()).or_default();
                    entry.title = Some(title.to_string());
                    drop(entry);
                    self.emit_ui_refresh();
                }
            }
            _ => {
                // Keep process_mgr accessible for diagnostics if needed
                let _ = self.process_mgr.read().unwrap().is_some();
            }
        }
    }
}

async fn handle_connection(hub: Arc<PluginWsHub>, stream: TcpStream) -> anyhow::Result<()> {
    let ws = accept_async(stream).await?;
    let (mut writer, mut reader) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let write_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if writer.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    let mut reg_plugin: Option<String> = None;
    let mut reg_pi: Option<String> = None;

    while let Some(Ok(frame)) = reader.next().await {
        match frame {
            Message::Text(txt) => {
                hub.handle_message(&txt, &tx, &mut reg_plugin, &mut reg_pi);
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    if let Some(uuid) = reg_plugin {
        hub.plugins.remove(&uuid);
    }
    if let Some(pi_key) = reg_pi {
        if let Some(ctx) = pi_key.strip_prefix("pi:") {
            hub.notify_pi_visibility(ctx, false);
        }
        hub.inspectors.remove(&pi_key);
    }
    write_task.abort();
    Ok(())
}

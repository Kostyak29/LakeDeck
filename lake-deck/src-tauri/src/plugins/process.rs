use crate::plugins::installer::{discover_installed_plugins, install_plugin_archive};
use crate::plugins::manifest::InstalledPlugin;
use crate::state::store::StateStore;
use anyhow::{anyhow, Result};
use chrono::Utc;
use dashmap::DashMap;
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

pub struct RunningPlugin {
    pub child: Child,
}

pub struct PluginProcessManager {
    store: Arc<StateStore>,
    pub installed: DashMap<String, InstalledPlugin>,
    running: DashMap<String, RunningPlugin>,
    pub ws_port: std::sync::atomic::AtomicU16,
    pub http_port: std::sync::atomic::AtomicU16,
}

impl PluginProcessManager {
    pub fn new(store: Arc<StateStore>, ws_port: u16, http_port: u16) -> Arc<Self> {
        let mgr = Arc::new(Self {
            store,
            installed: DashMap::new(),
            running: DashMap::new(),
            ws_port: std::sync::atomic::AtomicU16::new(ws_port),
            http_port: std::sync::atomic::AtomicU16::new(http_port),
        });
        mgr.reload_installed();
        mgr
    }

    pub fn set_ports(&self, ws_port: u16, http_port: u16) {
        self.ws_port.store(ws_port, std::sync::atomic::Ordering::SeqCst);
        self.http_port.store(http_port, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn reload_installed(&self) {
        let disabled = self.store.settings().disabled_plugins;
        let list = discover_installed_plugins(&self.store.plugins_dir, &self.store.logs_dir, &disabled);
        self.installed.clear();
        for mut p in list {
            p.running = self.running.contains_key(&p.uuid);
            self.installed.insert(p.uuid.clone(), p);
        }
    }

    pub fn list(&self) -> Vec<InstalledPlugin> {
        let mut out: Vec<InstalledPlugin> = self
            .installed
            .iter()
            .map(|kv| {
                let mut p = kv.value().clone();
                p.running = self.running.contains_key(&p.uuid);
                p
            })
            .collect();
        out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        out
    }

    pub fn build_info_json(&self) -> String {
        let os_name = if cfg!(target_os = "macos") {
            "mac"
        } else if cfg!(target_os = "windows") {
            "windows"
        } else {
            "linux"
        };
        json!({
            "application": {
                "font": "Press Start 2P",
                "language": "en",
                "platform": os_name,
                "platformVersion": "1.0.0",
                "version": "6.6.0.0"
            },
            "plugin": {
                "version": "1.0.0"
            },
            "devicePixelRatio": 2,
            "colors": {
                "buttonPressedBackgroundColor": "#2b2547",
                "buttonMouseOverBackgroundColor": "#231e38",
                "buttonPressedBorderColor": "#9b6dff",
                "highlightColor": "#9b6dff",
                "buttonPressedTextColor": "#ffffff",
                "disabledColor": "#59546e",
                "mouseDownColor": "#9b6dff"
            },
            "devices": [{
                "id": "lake-macropad-3x3",
                "name": "LAKE Macropad 3x3",
                "size": { "columns": 3, "rows": 3 },
                "type": 0
            }]
        })
        .to_string()
    }

    pub fn start_all_enabled(self: &Arc<Self>) {
        let uuids: Vec<String> = self
            .installed
            .iter()
            .filter(|kv| kv.value().enabled)
            .map(|kv| kv.key().clone())
            .collect();
        for u in uuids {
            if let Err(e) = self.start_plugin(&u) {
                tracing::warn!("Failed to start plugin {u}: {e}");
            }
        }
    }

    pub fn start_plugin(&self, uuid: &str) -> Result<()> {
        let Some(plugin_ref) = self.installed.get(uuid) else {
            return Err(anyhow!("Plugin not found: {uuid}"));
        };
        let plugin = plugin_ref.clone();
        drop(plugin_ref);

        if self.running.contains_key(uuid) {
            return Ok(());
        }
        let Some((code_path, is_node)) = plugin.manifest.resolve_code_path(&plugin.dir) else {
            return Err(anyhow!("No compatible CodePath found for {uuid}"));
        };

        let log_path = self.store.logs_dir.join(format!("{uuid}.log"));
        let info_json = self.build_info_json();
        let mut cmd = if is_node {
            let mut c = Command::new("node");
            c.arg(&code_path);
            c
        } else {
            Command::new(&code_path)
        };

        let ws_port_val = self.ws_port.load(std::sync::atomic::Ordering::SeqCst);
        cmd.current_dir(&plugin.dir)
            .args([
                "-port",
                &ws_port_val.to_string(),
                "-pluginUUID",
                uuid,
                "-registerEvent",
                "registerPlugin",
                "-info",
                &info_json,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

        let mut child = cmd.spawn().map_err(|e| {
            anyhow!(
                "Failed to spawn plugin {uuid} ({}): {e}",
                code_path.display()
            )
        })?;

        append_plugin_log(&log_path, "SYS", &format!("Started {} on WS :{}", code_path.display(), ws_port_val));

        if let Some(stdout) = child.stdout.take() {
            let lp = log_path.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    append_plugin_log(&lp, "OUT", &line);
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let lp = log_path.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    append_plugin_log(&lp, "ERR", &line);
                }
            });
        }

        self.running.insert(uuid.to_string(), RunningPlugin { child });
        if let Some(mut p) = self.installed.get_mut(uuid) {
            p.running = true;
        }
        Ok(())
    }

    pub async fn stop_plugin(&self, uuid: &str) {
        if let Some((_, mut rp)) = self.running.remove(uuid) {
            let _ = rp.child.kill().await;
            let _ = rp.child.wait().await;
        }
        if let Some(mut p) = self.installed.get_mut(uuid) {
            p.running = false;
        }
    }

    pub async fn stop_all(&self) {
        let keys: Vec<String> = self.running.iter().map(|kv| kv.key().clone()).collect();
        for k in keys {
            self.stop_plugin(&k).await;
        }
    }

    pub async fn install_and_start(&self, archive_path: &Path) -> Result<InstalledPlugin> {
        let plugin = install_plugin_archive(archive_path, &self.store.plugins_dir, &self.store.logs_dir)?;
        let uuid = plugin.uuid.clone();
        self.stop_plugin(&uuid).await;
        self.installed.insert(uuid.clone(), plugin.clone());
        let _ = self.store.update(|st| {
            st.settings.disabled_plugins.retain(|u| u != &uuid);
        });
        let _ = self.start_plugin(&uuid);
        Ok(self
            .installed
            .get(&uuid)
            .map(|p| p.clone())
            .unwrap_or(plugin))
    }

    pub async fn uninstall(&self, uuid: &str) -> Result<()> {
        self.stop_plugin(uuid).await;
        if let Some((_, p)) = self.installed.remove(uuid) {
            if p.dir.exists() {
                fs::remove_dir_all(&p.dir)?;
            }
        }
        let _ = self.store.update(|st| {
            st.settings.disabled_plugins.retain(|u| u != uuid);
        });
        Ok(())
    }

    pub async fn set_enabled(&self, uuid: &str, enabled: bool) -> Result<()> {
        self.store.update(|st| {
            if enabled {
                st.settings.disabled_plugins.retain(|u| u != uuid);
            } else if !st.settings.disabled_plugins.contains(&uuid.to_string()) {
                st.settings.disabled_plugins.push(uuid.to_string());
            }
        })?;
        if let Some(mut p) = self.installed.get_mut(uuid) {
            p.enabled = enabled;
        }
        if enabled {
            self.start_plugin(uuid)?;
        } else {
            self.stop_plugin(uuid).await;
        }
        Ok(())
    }

    pub fn read_log(&self, uuid: &str) -> String {
        let path = self.store.logs_dir.join(format!("{uuid}.log"));
        fs::read_to_string(path).unwrap_or_else(|_| "(no logs yet)".to_string())
    }
}

pub fn append_plugin_log(log_path: &Path, level: &str, msg: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let ts = Utc::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{ts}] [{level}] {msg}");
    }
}

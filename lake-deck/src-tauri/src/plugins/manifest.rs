use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PluginManifest {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub category_icon: Option<String>,
    #[serde(default)]
    pub code_path: Option<String>,
    #[serde(default)]
    pub code_path_win: Option<String>,
    #[serde(default)]
    pub code_path_mac: Option<String>,
    #[serde(default)]
    pub code_path_lin: Option<String>,
    #[serde(default)]
    pub code_paths: Option<std::collections::HashMap<String, String>>,
    #[serde(default)]
    pub nodejs: Option<NodejsConfig>,
    #[serde(default)]
    pub property_inspector_path: Option<String>,
    #[serde(default)]
    pub actions: Vec<ManifestAction>,
    #[serde(default)]
    pub applications_to_monitor: Option<ApplicationsToMonitor>,
    #[serde(default)]
    pub o_s: Option<Vec<OsSpec>>,
    #[serde(default = "default_sdk_ver")]
    pub s_d_k_version: u32,
}

fn default_version() -> String {
    "1.0.0".to_string()
}
fn default_sdk_ver() -> u32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct NodejsConfig {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub debug: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ManifestAction {
    #[serde(rename = "UUID")]
    pub uuid: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub states: Vec<ManifestActionState>,
    #[serde(default = "default_controllers")]
    pub controllers: Vec<String>,
    #[serde(default)]
    pub property_inspector_path: Option<String>,
    #[serde(default)]
    pub supported_in_multi_actions: Option<bool>,
    #[serde(default)]
    pub user_title_enabled: Option<bool>,
}

fn default_controllers() -> Vec<String> {
    vec!["Keypad".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct ManifestActionState {
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub title_alignment: Option<String>,
    #[serde(default)]
    pub title_color: Option<String>,
    #[serde(default)]
    pub show_title: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ApplicationsToMonitor {
    #[serde(default)]
    pub mac: Vec<String>,
    #[serde(default)]
    pub windows: Vec<String>,
    #[serde(default)]
    pub linux: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct OsSpec {
    pub platform: String,
    #[serde(default)]
    pub minimum_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPlugin {
    pub uuid: String,
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub running: bool,
    pub log_path: PathBuf,
}

impl PluginManifest {
    /// Resolve platform-appropriate executable / script path relative to plugin dir.
    pub fn resolve_code_path(&self, plugin_dir: &Path) -> Option<(PathBuf, bool)> {
        let mut candidates: Vec<Option<&str>> = Vec::new();

        #[cfg(target_os = "macos")]
        {
            candidates.push(self.code_path_mac.as_deref());
            if let Some(ref map) = self.code_paths {
                candidates.push(map.get("aarch64-apple-darwin").map(|s| s.as_str()));
                candidates.push(map.get("x86_64-apple-darwin").map(|s| s.as_str()));
            }
        }
        #[cfg(target_os = "windows")]
        {
            candidates.push(self.code_path_win.as_deref());
            if let Some(ref map) = self.code_paths {
                candidates.push(map.get("x86_64-pc-windows-msvc").map(|s| s.as_str()));
            }
        }
        #[cfg(target_os = "linux")]
        {
            candidates.push(self.code_path_lin.as_deref());
            if let Some(ref map) = self.code_paths {
                candidates.push(map.get("x86_64-unknown-linux-gnu").map(|s| s.as_str()));
                candidates.push(map.get("aarch64-unknown-linux-gnu").map(|s| s.as_str()));
            }
        }
        candidates.push(self.code_path.as_deref());

        for rel in candidates.into_iter().flatten() {
            let trimmed = rel.trim();
            if trimmed.is_empty() {
                continue;
            }
            let full = plugin_dir.join(trimmed);
            if full.exists() {
                let ext = full
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let is_node = self.nodejs.is_some()
                    || matches!(ext.as_str(), "js" | "mjs" | "cjs");
                return Some((full, is_node));
            }
        }
        None
    }

    pub fn resolve_pi_path(&self, action_uuid: &str) -> Option<String> {
        if let Some(act) = self.actions.iter().find(|a| a.uuid == action_uuid) {
            if let Some(ref p) = act.property_inspector_path {
                if !p.trim().is_empty() {
                    return Some(p.clone());
                }
            }
        }
        self.property_inspector_path
            .clone()
            .filter(|s| !s.trim().is_empty())
    }

    pub fn monitored_apps_for_current_os(&self) -> Vec<String> {
        let Some(ref m) = self.applications_to_monitor else {
            return Vec::new();
        };
        #[cfg(target_os = "macos")]
        { m.mac.clone() }
        #[cfg(target_os = "windows")]
        { m.windows.clone() }
        #[cfg(target_os = "linux")]
        { m.linux.clone() }
    }
}

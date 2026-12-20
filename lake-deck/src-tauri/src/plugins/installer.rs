use crate::plugins::manifest::{InstalledPlugin, PluginManifest};
use anyhow::{anyhow, Context, Result};
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

/// Safely extract a `.streamDeckPlugin` (or `.zip`) archive into `plugins_dir`.
/// Guards strictly against zip-slip path traversal attacks and preserves Unix executable mode bits.
pub fn install_plugin_archive(
    archive_path: &Path,
    plugins_dir: &Path,
    logs_dir: &Path,
) -> Result<InstalledPlugin> {
    let file = File::open(archive_path)
        .with_context(|| format!("Failed to open plugin archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)?;

    let temp_dir = tempfile::tempdir_in(plugins_dir)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        if rel_path.components().any(|c| matches!(c, Component::ParentDir)) {
            continue;
        }
        let out_path = temp_dir.path().join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out_file = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    if mode & 0o111 != 0 {
                        let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode));
                    }
                }
            }
        }
    }

    // Locate manifest.json either at root or inside a *.sdPlugin subfolder
    let manifest_dir = find_manifest_dir(temp_dir.path())
        .ok_or_else(|| anyhow!("No manifest.json found inside plugin archive"))?;
    let manifest_raw = fs::read_to_string(manifest_dir.join("manifest.json"))?;
    let manifest: PluginManifest = serde_json::from_str(&manifest_raw)
        .context("Invalid plugin manifest.json")?;

    // Derive plugin UUID from *.sdPlugin dir name or first action UUID prefix
    let uuid = manifest_dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".sdPlugin"))
        .map(|s| s.to_string())
        .or_else(|| {
            manifest.actions.first().map(|a| {
                a.uuid
                    .rsplit_once('.')
                    .map(|(p, _)| p.to_string())
                    .unwrap_or_else(|| a.uuid.clone())
            })
        })
        .unwrap_or_else(|| sanitize_id(&manifest.name));

    let dest_dir = plugins_dir.join(format!("{uuid}.sdPlugin"));
    if dest_dir.exists() {
        fs::remove_dir_all(&dest_dir)?;
    }
    copy_dir_recursive(&manifest_dir, &dest_dir)?;

    #[cfg(unix)]
    if let Some((bin_path, is_node)) = manifest.resolve_code_path(&dest_dir) {
        if !is_node {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&bin_path) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o755);
                let _ = fs::set_permissions(&bin_path, perms);
            }
        }
    }

    Ok(InstalledPlugin {
        log_path: logs_dir.join(format!("{uuid}.log")),
        uuid,
        dir: dest_dir,
        manifest,
        enabled: true,
        running: false,
    })
}

pub fn discover_installed_plugins(
    plugins_dir: &Path,
    logs_dir: &Path,
    disabled_uuids: &[String],
) -> Vec<InstalledPlugin> {
    let mut list = Vec::new();
    let Ok(rd) = fs::read_dir(plugins_dir) else {
        return list;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("manifest.json");
        if !manifest_path.exists() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) else {
            tracing::warn!("Skipping plugin with invalid manifest: {}", manifest_path.display());
            continue;
        };
        let dir_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin");
        let uuid = dir_name
            .strip_suffix(".sdPlugin")
            .unwrap_or(dir_name)
            .to_string();
        list.push(InstalledPlugin {
            log_path: logs_dir.join(format!("{uuid}.log")),
            enabled: !disabled_uuids.contains(&uuid),
            running: false,
            uuid,
            dir: path,
            manifest,
        });
    }
    list.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    list
}

fn find_manifest_dir(root: &Path) -> Option<PathBuf> {
    if root.join("manifest.json").exists() {
        return Some(root.to_path_buf());
    }
    let rd = fs::read_dir(root).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("manifest.json").exists() {
            return Some(p);
        }
    }
    None
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), &dst_path)?;
        }
    }
    Ok(())
}

fn sanitize_id(name: &str) -> String {
    let s: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '.' })
        .collect();
    format!("com.lake.{}", s.trim_matches('.'))
}

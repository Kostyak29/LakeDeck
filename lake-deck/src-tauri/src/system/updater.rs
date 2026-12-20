use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_FW_BYTES: u64 = 16 * 1024 * 1024;
const MAX_APP_BYTES: u64 = 250 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OtaCheckResult {
    pub repo: String,
    pub latest_tag: String,
    pub latest_version: String,
    pub release_name: String,
    pub release_url: String,
    pub published_at: String,
    pub notes: String,
    pub current_app_version: String,
    pub app_update_available: bool,
    pub app_asset: Option<ReleaseAssetInfo>,
    pub current_fw_version: Option<String>,
    pub fw_update_available: bool,
    pub fw_asset: Option<ReleaseAssetInfo>,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Accepts `"owner/repo"` or `"https://github.com/owner/repo(.git)"` and returns canonical `"owner/repo"`.
pub fn normalize_github_repo(input: &str) -> Result<String> {
    let trimmed = input.trim().trim_end_matches('/').trim_end_matches(".git");
    let stripped = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("github.com/"))
        .unwrap_or(trimmed);
    let parts: Vec<&str> = stripped.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() != 2 {
        return Err(anyhow!(
            "Invalid GitHub repository format. Use 'owner/repo' (e.g. 'Kostyak29/LakeDeck')."
        ));
    }
    let is_ok = |s: &str| {
        !s.contains("..")
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if !is_ok(parts[0]) || !is_ok(parts[1]) {
        return Err(anyhow!("Invalid characters in GitHub repository name."));
    }
    Ok(format!("{}/{}", parts[0], parts[1]))
}

pub fn is_allowed_github_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("https://github.com/")
        || lower.starts_with("https://objects.githubusercontent.com/")
        || lower.starts_with("https://api.github.com/")
        || lower.starts_with("https://release-assets.githubusercontent.com/")
}

/// Parses `v1.2.3`, `1.2`, `lake-macropad-fw-v1.3.zip` -> `(major, minor, patch)`.
pub fn parse_version(raw: &str) -> Option<(u32, u32, u32)> {
    let s = raw.trim();
    let s = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    let core = s.split(['-', '+']).next().unwrap_or(s);
    let nums: Vec<u32> = core
        .split('.')
        .take(3)
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if nums.len() < 2 {
        return None;
    }
    Some((nums[0], nums[1], nums.get(2).copied().unwrap_or(0)))
}

pub fn extract_version_from_text(text: &str) -> Option<(u32, u32, u32)> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let cand = text[start..i].trim_end_matches('.');
            if let Some(v) = parse_version(cand) {
                return Some(v);
            }
        } else {
            i += 1;
        }
    }
    None
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

pub fn pick_release_assets(
    assets: &[ReleaseAssetInfo],
    os_name: &str,
    arch: &str,
) -> (Option<ReleaseAssetInfo>, Option<ReleaseAssetInfo>) {
    // Firmware ZIP asset
    let fw_asset = assets
        .iter()
        .filter(|a| {
            let l = a.name.to_ascii_lowercase();
            l.ends_with(".zip") && (l.contains("fw") || l.contains("firmware") || l.contains("macropad"))
        })
        .min_by_key(|a| {
            let l = a.name.to_ascii_lowercase();
            if l.starts_with("lake-macropad-fw") {
                0
            } else {
                1
            }
        })
        .cloned();

    let arch_hints: &[&str] = match arch {
        "aarch64" | "arm64" => &["aarch64", "arm64", "universal"],
        "x86_64" => &["x64", "x86_64", "amd64", "universal"],
        _ => &[],
    };
    let opposite_hints: &[&str] = match arch {
        "aarch64" | "arm64" => &["x86_64", "amd64"],
        "x86_64" => &["aarch64", "arm64"],
        _ => &[],
    };

    let app_asset = assets
        .iter()
        .filter(|a| {
            let l = a.name.to_ascii_lowercase();
            if l.contains("fw") || l.contains("firmware") {
                return false;
            }
            if opposite_hints.iter().any(|h| l.contains(h)) {
                return false;
            }
            match os_name {
                "macos" => l.ends_with(".dmg") || l.ends_with(".app.tar.gz") || l.ends_with(".zip"),
                "windows" => l.ends_with(".msi") || l.ends_with(".exe"),
                "linux" => l.ends_with(".appimage") || l.ends_with(".deb"),
                _ => false,
            }
        })
        .min_by_key(|a| {
            let l = a.name.to_ascii_lowercase();
            let ext_score = match os_name {
                "macos" => {
                    if l.ends_with(".dmg") {
                        0
                    } else if l.ends_with(".app.tar.gz") {
                        1
                    } else {
                        2
                    }
                }
                "windows" => {
                    if l.ends_with(".msi") {
                        0
                    } else {
                        1
                    }
                }
                "linux" => {
                    if l.ends_with(".appimage") {
                        0
                    } else {
                        1
                    }
                }
                _ => 9,
            };
            let arch_score = if arch_hints.iter().any(|h| l.contains(h)) {
                0
            } else {
                1
            };
            (ext_score, arch_score)
        })
        .cloned();

    (app_asset, fw_asset)
}

fn build_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(format!("LAKE-Deck/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Failed to build HTTP client")
}

pub async fn check_github_release(
    raw_repo: &str,
    current_fw_version: Option<String>,
) -> Result<OtaCheckResult> {
    let repo = normalize_github_repo(raw_repo)?;
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = build_http_client()?;
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("Failed to reach GitHub API for {repo}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        if code == reqwest::StatusCode::NOT_FOUND {
            return Err(anyhow!(
                "No GitHub Release found for '{repo}'. Publish a release tag (e.g. v1.2.0) first."
            ));
        }
        return Err(anyhow!("GitHub API returned HTTP {code} for '{repo}'"));
    }

    let rel: GhRelease = resp
        .json()
        .await
        .context("Failed to parse GitHub release JSON")?;

    let assets: Vec<ReleaseAssetInfo> = rel
        .assets
        .into_iter()
        .map(|a| ReleaseAssetInfo {
            name: a.name,
            download_url: a.browser_download_url,
            size_bytes: a.size,
        })
        .collect();

    let (app_asset, fw_asset) =
        pick_release_assets(&assets, std::env::consts::OS, std::env::consts::ARCH);

    let current_app_version = env!("CARGO_PKG_VERSION").to_string();
    let latest_version = parse_version(&rel.tag_name)
        .map(|(a, b, c)| format!("{a}.{b}.{c}"))
        .unwrap_or_else(|| rel.tag_name.trim_start_matches(['v', 'V']).to_string());
    let app_update_available =
        app_asset.is_some() && is_newer_version(&current_app_version, &latest_version);

    let fw_update_available = match (&current_fw_version, &fw_asset) {
        (Some(cur), Some(asset)) => {
            let remote_ver = extract_version_from_text(&asset.name)
                .or_else(|| parse_version(&rel.tag_name));
            match (parse_version(cur), remote_ver) {
                (Some(c), Some(r)) => r > c,
                _ => false,
            }
        }
        _ => false,
    };

    Ok(OtaCheckResult {
        repo,
        latest_tag: rel.tag_name.clone(),
        latest_version,
        release_name: rel.name.filter(|s| !s.trim().is_empty()).unwrap_or(rel.tag_name),
        release_url: rel.html_url,
        published_at: rel.published_at.unwrap_or_default(),
        notes: rel.body.unwrap_or_default(),
        current_app_version,
        app_update_available,
        app_asset,
        current_fw_version,
        fw_update_available,
        fw_asset,
    })
}

pub async fn download_github_asset_to(
    download_url: &str,
    dest_path: &Path,
    max_bytes: u64,
) -> Result<u64> {
    if !is_allowed_github_url(download_url) {
        return Err(anyhow!(
            "Refusing non-GitHub download URL for security: {download_url}"
        ));
    }
    let client = build_http_client()?;
    let resp = client
        .get(download_url)
        .send()
        .await
        .with_context(|| format!("Download failed: {download_url}"))?;
    if !resp.status().is_success() {
        return Err(anyhow!("Download returned HTTP {}", resp.status()));
    }
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes {
            return Err(anyhow!("Asset exceeds maximum allowed size ({} MB)", max_bytes / (1024 * 1024)));
        }
    }
    let bytes = resp.bytes().await.context("Failed reading downloaded asset")?;
    if bytes.len() as u64 > max_bytes {
        return Err(anyhow!("Downloaded asset exceeds maximum allowed size"));
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest_path, &bytes)
        .with_context(|| format!("Failed writing {}", dest_path.display()))?;
    Ok(bytes.len() as u64)
}

pub fn sanitize_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("update.bin");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "update.bin".to_string()
    } else {
        clean
    }
}

pub fn default_update_download_dir(fallback_data_dir: &Path) -> PathBuf {
    directories::UserDirs::new()
        .and_then(|d| d.download_dir().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| fallback_data_dir.join("updates"))
}

pub async fn download_firmware_to_temp(download_url: &str, asset_name: &str) -> Result<tempfile::TempPath> {
    let suffix = sanitize_filename(asset_name);
    let tmp = tempfile::Builder::new()
        .prefix("lake-fw-")
        .suffix(&format!("-{suffix}"))
        .tempfile()?;
    let path = tmp.into_temp_path();
    download_github_asset_to(download_url, &path, MAX_FW_BYTES).await?;
    Ok(path)
}

pub async fn download_app_installer(
    download_url: &str,
    asset_name: &str,
    fallback_data_dir: &Path,
) -> Result<PathBuf> {
    let dir = default_update_download_dir(fallback_data_dir);
    let dest = dir.join(sanitize_filename(asset_name));
    download_github_asset_to(download_url, &dest, MAX_APP_BYTES).await?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_repo_variants() {
        assert_eq!(normalize_github_repo("Kostyak29/Macropad-Lake").unwrap(), "Kostyak29/Macropad-Lake");
        assert_eq!(
            normalize_github_repo("https://github.com/Kostyak29/Macropad-Lake.git").unwrap(),
            "Kostyak29/Macropad-Lake"
        );
        assert!(normalize_github_repo("invalid").is_err());
        assert!(normalize_github_repo("../evil/repo").is_err());
    }

    #[test]
    fn version_parsing_and_comparison() {
        assert_eq!(parse_version("v1.2.0"), Some((1, 2, 0)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(extract_version_from_text("lake-macropad-fw-v1.3.0.zip"), Some((1, 3, 0)));
        assert!(is_newer_version("1.2.0", "1.3.0"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.2", "1.2.0"));
    }

    #[test]
    fn pick_assets_for_windows_and_firmware() {
        let assets = vec![
            ReleaseAssetInfo {
                name: "LAKE Deck_1.2.0_x64-setup.exe".into(),
                download_url: "https://github.com/a/b/releases/download/v1.2.0/setup.exe".into(),
                size_bytes: 12_000_000,
            },
            ReleaseAssetInfo {
                name: "LAKE Deck_1.2.0_x64_en-US.msi".into(),
                download_url: "https://github.com/a/b/releases/download/v1.2.0/app.msi".into(),
                size_bytes: 13_000_000,
            },
            ReleaseAssetInfo {
                name: "lake-macropad-fw-v1.2.0.zip".into(),
                download_url: "https://github.com/a/b/releases/download/v1.2.0/fw.zip".into(),
                size_bytes: 12_000,
            },
            ReleaseAssetInfo {
                name: "LAKE Deck_1.2.0_aarch64.dmg".into(),
                download_url: "https://github.com/a/b/releases/download/v1.2.0/app.dmg".into(),
                size_bytes: 14_000_000,
            },
        ];
        let (app, fw) = pick_release_assets(&assets, "windows", "x86_64");
        assert_eq!(app.unwrap().name, "LAKE Deck_1.2.0_x64_en-US.msi");
        assert_eq!(fw.unwrap().name, "lake-macropad-fw-v1.2.0.zip");
    }

    #[test]
    fn sanitize_blocks_traversal() {
        assert_eq!(sanitize_filename("../../evil & file.exe"), "evil___file.exe");
        assert!(is_allowed_github_url("https://github.com/Kostyak29/Macropad-Lake/releases/download/v1.2.0/a.exe"));
        assert!(!is_allowed_github_url("https://evil.example.com/a.exe"));
    }
}

use anyhow::{Context, Result, anyhow, bail};
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate { version: String },
    Available { latest: String, url: String },
    Error(String),
}

impl UpdateStatus {
    pub fn summary(&self) -> String {
        match self {
            UpdateStatus::Idle => format!("v{} — press [U] to check GitHub", CURRENT_VERSION),
            UpdateStatus::Checking => "Checking GitHub Releases...".to_string(),
            UpdateStatus::UpToDate { version } => format!("✓ Up to date (v{})", version),
            UpdateStatus::Available { latest, .. } => {
                format!("✦ Update available: v{} → v{} (press [U] to install!)", CURRENT_VERSION, latest)
            }
            UpdateStatus::Error(e) => format!("Check failed: {}", e),
        }
    }
}

/// Non-printing async check for the TUI (never writes to stdout while Ratatui owns the screen).
pub async fn check_latest_release(repo: &str) -> UpdateStatus {
    let repo = repo.trim().trim_matches('/');
    let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let token = std::env::var("GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let Ok(client) = reqwest::Client::builder()
        .user_agent(format!("orbit-kb/{}", CURRENT_VERSION))
        .timeout(std::time::Duration::from_secs(15))
        .build()
    else {
        return UpdateStatus::Error("HTTP client error".to_string());
    };

    let mut req = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json");
    if let Some(tok) = &token {
        req = req.bearer_auth(tok);
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return UpdateStatus::Error(format!("Network error: {}", e)),
    };

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return UpdateStatus::Error("No public release found (export GITHUB_TOKEN if private)".to_string());
    }
    if !resp.status().is_success() {
        return UpdateStatus::Error(format!("GitHub HTTP {}", resp.status()));
    }

    match resp.json::<GitHubRelease>().await {
        Ok(release) => {
            let latest = release.tag_name.trim_start_matches('v').to_string();
            if is_newer_version(CURRENT_VERSION, &latest) {
                UpdateStatus::Available {
                    latest,
                    url: release.html_url,
                }
            } else {
                UpdateStatus::UpToDate {
                    version: CURRENT_VERSION.to_string(),
                }
            }
        }
        Err(e) => UpdateStatus::Error(format!("Invalid response: {}", e)),
    }
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    url: String,
    browser_download_url: String,
}

/// Detect the release target triple matching our GitHub Actions release matrix.
pub fn current_target_triple() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        (os, arch) => bail!(
            "No prebuilt binary available for {}-{}. Update from source with:\n  cargo install --git https://github.com/Cyclopsticks007/OrbitKB --force",
            os,
            arch
        ),
    }
}

/// Check GitHub Releases for a newer version of `orbit-kb`, and optionally install it in place.
/// Supports public repos with no token, and private repos when `GITHUB_TOKEN` is exported.
pub async fn run_self_update(repo: &str, check_only: bool) -> Result<()> {
    let repo = repo.trim().trim_matches('/');
    let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let token = std::env::var("GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    println!("◎ Orbit KB v{} — checking {} for updates...", CURRENT_VERSION, repo);

    let client = reqwest::Client::builder()
        .user_agent(format!("orbit-kb/{}", CURRENT_VERSION))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .context("Failed to initialize HTTP client")?;

    let mut req = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json");
    if let Some(tok) = &token {
        req = req.bearer_auth(tok);
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("Failed to reach GitHub API ({})", api_url))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        println!("  No published GitHub Releases found yet for '{}'.", repo);
        if token.is_none() {
            println!("  (If the repo is currently private, export GITHUB_TOKEN to check releases.)");
        }
        println!("  To publish a release, push a tag such as `v{}`.", CURRENT_VERSION);
        return Ok(());
    }
    if !resp.status().is_success() {
        bail!("GitHub API returned HTTP {}", resp.status());
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .context("Failed to parse GitHub release metadata")?;

    let latest_ver = release.tag_name.trim_start_matches('v');
    if !is_newer_version(CURRENT_VERSION, latest_ver) {
        println!("✓ You are already on the latest version (v{}).", CURRENT_VERSION);
        return Ok(());
    }

    println!("✦ New release available: v{} → v{}", CURRENT_VERSION, latest_ver);
    println!("  Release page: {}", release.html_url);
    if !release.body.trim().is_empty() {
        println!("\nRelease Notes:");
        for line in release.body.lines().take(12) {
            println!("  {}", line);
        }
        println!();
    }

    if check_only {
        println!("Run `orbit-kb update` to download and install v{}.", latest_ver);
        return Ok(());
    }

    let target = current_target_triple()?;
    let expected_asset = format!("orbit-kb-{}.tar.gz", target);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == expected_asset)
        .ok_or_else(|| {
            anyhow!(
                "Release {} does not contain asset '{}'. Download manually from {}",
                release.tag_name,
                expected_asset,
                release.html_url
            )
        })?;

    println!("⇩ Downloading {}...", asset.name);
    let archive_bytes = download_release_asset(&client, asset, token.as_deref())
        .await
        .context("Failed to download release archive")?;

    // Verify SHA-256 checksum if `checksums.txt` is published alongside the release!
    if let Some(checksum_asset) = release.assets.iter().find(|a| a.name == "checksums.txt") {
        let sums_bytes = download_release_asset(&client, checksum_asset, token.as_deref())
            .await
            .context("Failed to download checksums.txt")?;
        let sums_text = String::from_utf8_lossy(&sums_bytes);

        if let Some(expected_hash) = find_expected_sha256(&sums_text, &asset.name) {
            let actual_hash = sha256_hex(&archive_bytes);
            if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
                bail!(
                    "SHA-256 verification FAILED for {}!\n  expected: {}\n  actual:   {}",
                    asset.name,
                    expected_hash,
                    actual_hash
                );
            }
            println!("✓ Verified SHA-256 checksum ({})", &actual_hash[..16]);
        }
    }

    let binary_bytes = extract_binary_from_targz(&archive_bytes, "orbit-kb")
        .context("Failed to extract `orbit-kb` binary from release archive")?;

    let current_exe = std::env::current_exe().context("Could not locate current executable")?;
    replace_executable(&current_exe, &binary_bytes)?;

    println!(
        "✓ Successfully updated orbit-kb to v{} ({})",
        latest_ver,
        current_exe.display()
    );
    Ok(())
}

async fn download_release_asset(
    client: &reqwest::Client,
    asset: &GitHubAsset,
    token: Option<&str>,
) -> Result<Vec<u8>> {
    let dl_url = if token.is_some() {
        &asset.url
    } else {
        &asset.browser_download_url
    };
    if !dl_url.starts_with("https://") {
        bail!("Refusing to download release asset over non-HTTPS URL: {}", dl_url);
    }
    let mut req = client.get(dl_url);
    if let Some(tok) = token {
        req = req
            .bearer_auth(tok)
            .header("Accept", "application/octet-stream");
    }
    let bytes = req
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    Ok(bytes.to_vec())
}

/// Compare two semver strings (e.g. "0.2.0" vs "0.3.0"). Returns true iff `latest > current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let clean = s
            .trim()
            .trim_start_matches('v')
            .split('-')
            .next()
            .unwrap_or("0");
        let mut parts = clean.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(latest) > parse(current)
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    hex
}

fn find_expected_sha256(checksums: &str, filename: &str) -> Option<String> {
    for line in checksums.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let name = parts[1].trim_start_matches('*').trim_start_matches("./");
            if name == filename {
                return Some(parts[0].to_string());
            }
        }
    }
    None
}

/// Minimal pure-Rust `.tar.gz` extractor for a single named binary (zero extra crates needed).
pub fn extract_binary_from_targz(targz: &[u8], target_name: &str) -> Result<Vec<u8>> {
    let mut decoder = GzDecoder::new(targz);
    let mut tar_data = Vec::new();
    decoder
        .read_to_end(&mut tar_data)
        .context("Invalid gzip stream")?;

    let mut pos = 0usize;
    while pos + 512 <= tar_data.len() {
        let header = &tar_data[pos..pos + 512];
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let name_end = header[0..100]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(100);
        let name = String::from_utf8_lossy(&header[0..name_end]).to_string();

        let size_field = String::from_utf8_lossy(&header[124..136]);
        let size_trimmed = size_field.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        let file_size = usize::from_str_radix(size_trimmed, 8).unwrap_or(0);

        let data_start = pos + 512;
        let data_end = data_start.saturating_add(file_size).min(tar_data.len());
        let file_base = Path::new(&name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");

        if file_base == target_name && file_size > 0 {
            return Ok(tar_data[data_start..data_end].to_vec());
        }

        let padded = (file_size + 511) & !511;
        pos = data_start.saturating_add(padded);
    }

    bail!("Binary '{}' not found inside release archive", target_name)
}

fn replace_executable(exe_path: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = exe_path
        .parent()
        .ok_or_else(|| anyhow!("Executable has no parent directory"))?;
    let tmp_new = parent.join(".orbit-kb.update.tmp");
    let tmp_bak = parent.join(".orbit-kb.update.bak");

    fs::write(&tmp_new, new_bytes).with_context(|| {
        format!(
            "Failed to write update to {}. You may need write permissions on {}",
            tmp_new.display(),
            parent.display()
        )
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_new, fs::Permissions::from_mode(0o755))?;
    }

    let _ = fs::remove_file(&tmp_bak);
    fs::rename(exe_path, &tmp_bak).context("Failed to back up current binary")?;
    if let Err(e) = fs::rename(&tmp_new, exe_path) {
        // Roll back cleanly if atomic rename fails
        let _ = fs::rename(&tmp_bak, exe_path);
        return Err(e).context("Failed to replace binary (rolled back safely)");
    }
    let _ = fs::remove_file(&tmp_bak);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.2.0", "v0.2.1"));
        assert!(is_newer_version("0.9.5", "1.0.0"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
    }

    #[test]
    fn checksum_lookup_works() {
        let sample = "abc123def456  orbit-kb-aarch64-apple-darwin.tar.gz\n999888  orbit-kb-x86_64-unknown-linux-gnu.tar.gz\n";
        assert_eq!(
            find_expected_sha256(sample, "orbit-kb-aarch64-apple-darwin.tar.gz").as_deref(),
            Some("abc123def456")
        );
    }
}

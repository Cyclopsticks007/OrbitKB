use anyhow::{Context, Result, anyhow, bail};
use flate2::read::{DeflateDecoder, GzDecoder};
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
    UpToDate {
        version: String,
    },
    Available {
        latest: String,
        url: String,
        notes: String,
    },
    Error(String),
}

impl UpdateStatus {
    pub fn summary(&self) -> String {
        match self {
            UpdateStatus::Idle => format!("v{} — press [U] to check GitHub", CURRENT_VERSION),
            UpdateStatus::Checking => "Checking GitHub Releases...".to_string(),
            UpdateStatus::UpToDate { version } => format!("✓ Up to date (v{})", version),
            UpdateStatus::Available { latest, .. } => {
                format!(
                    "✦ Update available: v{} → v{} (press [U] to install!)",
                    CURRENT_VERSION, latest
                )
            }
            UpdateStatus::Error(e) => format!("Check failed: {}", e),
        }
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

/// Remove any leftover `.orbit-kb.old` / `.orbit-kb.old.exe` from a previous in-place update.
pub fn cleanup_old_update_backup() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let _ = fs::remove_file(parent.join(".orbit-kb.update.bak"));
            let _ = fs::remove_file(parent.join(".orbit-kb.old.exe"));
        }
    }
}

/// Detect the release target triple(s) matching our GitHub Actions release matrix.
/// Returns primary target plus optional fallback (e.g. Windows ARM64 can run x64 via Prism).
pub fn candidate_asset_names() -> Result<(Vec<String>, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok((
            vec!["orbit-kb-aarch64-apple-darwin.tar.gz".to_string()],
            "orbit-kb",
        )),
        ("macos", "x86_64") => Ok((
            vec!["orbit-kb-x86_64-apple-darwin.tar.gz".to_string()],
            "orbit-kb",
        )),
        ("linux", "x86_64") => Ok((
            vec!["orbit-kb-x86_64-unknown-linux-gnu.tar.gz".to_string()],
            "orbit-kb",
        )),
        ("linux", "aarch64") => Ok((
            vec!["orbit-kb-aarch64-unknown-linux-gnu.tar.gz".to_string()],
            "orbit-kb",
        )),
        ("windows", "x86_64") => Ok((
            vec!["orbit-kb-x86_64-pc-windows-msvc.zip".to_string()],
            "orbit-kb.exe",
        )),
        ("windows", "aarch64") => Ok((
            vec![
                "orbit-kb-aarch64-pc-windows-msvc.zip".to_string(),
                "orbit-kb-x86_64-pc-windows-msvc.zip".to_string(),
            ],
            "orbit-kb.exe",
        )),
        (os, arch) => bail!(
            "No prebuilt binary available for {}-{}. Update from source with:\n  cargo install --git https://github.com/Cyclopsticks007/OrbitKB --force",
            os,
            arch
        ),
    }
}

/// Build an HTTP client that honors OS-native TLS/Keychain certificates, system proxy
/// settings, and any custom corporate CA bundle configured via standard environment variables.
pub fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("orbit-kb/{}", CURRENT_VERSION))
        .timeout(std::time::Duration::from_secs(timeout_secs));

    for var in [
        "ORBIT_CA_CERT",
        "SSL_CERT_FILE",
        "REQUESTS_CA_BUNDLE",
        "NODE_EXTRA_CA_CERTS",
    ] {
        if let Ok(path) = std::env::var(var) {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(pem) = fs::read(trimmed) {
                if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem) {
                    for cert in certs {
                        builder = builder.add_root_certificate(cert);
                    }
                } else if let Ok(cert) = reqwest::Certificate::from_pem(&pem) {
                    builder = builder.add_root_certificate(cert);
                }
            }
        }
    }

    builder.build().context("Failed to initialize HTTP client")
}

/// Non-printing async check for the TUI (never writes to stdout while Ratatui owns the screen).
pub async fn check_latest_release(repo: &str) -> UpdateStatus {
    let repo = repo.trim().trim_matches('/');
    let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let token = std::env::var("GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let Ok(client) = build_http_client(12) else {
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
        Err(e) => return UpdateStatus::Error(format!("Offline / network: {}", e)),
    };

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return UpdateStatus::Error(
            "No public release found (export GITHUB_TOKEN if repo is private)".to_string(),
        );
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
                    notes: release.body,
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

/// Check GitHub Releases for a newer version of `orbit-kb`, and optionally install it in place.
/// Supports macOS, Linux, and Windows, plus optional `GITHUB_TOKEN` for private repos.
pub async fn run_self_update(repo: &str, check_only: bool) -> Result<()> {
    let repo = repo.trim().trim_matches('/');
    let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let token = std::env::var("GITHUB_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    println!("◎ Orbit KB v{} — checking {} for updates...", CURRENT_VERSION, repo);

    let client = build_http_client(60)?;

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
        println!("Run `orbit update` to download and install v{}.", latest_ver);
        return Ok(());
    }

    let (candidates, bin_name) = candidate_asset_names()?;
    let asset = candidates
        .iter()
        .find_map(|name| release.assets.iter().find(|a| &a.name == name))
        .ok_or_else(|| {
            anyhow!(
                "Release {} does not contain asset '{}' for this platform. Download manually from {}",
                release.tag_name,
                candidates.join(" or "),
                release.html_url
            )
        })?;

    println!("⇩ Downloading {}...", asset.name);
    let archive_bytes = download_release_asset(&client, asset, token.as_deref())
        .await
        .context("Failed to download release archive")?;

    // Verify SHA-256 checksum if `checksums.txt` is published alongside the release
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

    let binary_bytes = if asset.name.ends_with(".zip") {
        extract_binary_from_zip(&archive_bytes, bin_name)
            .with_context(|| format!("Failed to extract `{}` from zip archive", bin_name))?
    } else {
        extract_binary_from_targz(&archive_bytes, bin_name)
            .with_context(|| format!("Failed to extract `{}` from tar.gz archive", bin_name))?
    };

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

/// Compare two semver strings (e.g. "0.3.0" vs "0.4.0"). Returns true iff `latest > current`.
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

        if file_base.eq_ignore_ascii_case(target_name) && file_size > 0 {
            return Ok(tar_data[data_start..data_end].to_vec());
        }

        let padded = (file_size + 511) & !511;
        pos = data_start.saturating_add(padded);
    }

    bail!("Binary '{}' not found inside release archive", target_name)
}

/// Minimal pure-Rust `.zip` extractor (reads Central Directory so data-descriptor flags work cleanly).
pub fn extract_binary_from_zip(zip: &[u8], target_name: &str) -> Result<Vec<u8>> {
    // Locate End of Central Directory record (`PK\x05\x06`)
    if zip.len() < 22 {
        bail!("Zip archive too small");
    }
    let search_start = zip.len().saturating_sub(65557);
    let eocd_pos = (search_start..=(zip.len() - 22))
        .rev()
        .find(|&i| &zip[i..i + 4] == b"PK\x05\x06")
        .ok_or_else(|| anyhow!("Missing ZIP End of Central Directory"))?;

    let cd_size = u32::from_le_bytes(zip[eocd_pos + 12..eocd_pos + 16].try_into()?) as usize;
    let cd_offset = u32::from_le_bytes(zip[eocd_pos + 16..eocd_pos + 20].try_into()?) as usize;
    let cd_end = cd_offset.saturating_add(cd_size).min(zip.len());

    let mut pos = cd_offset;
    while pos + 46 <= cd_end {
        if &zip[pos..pos + 4] != b"PK\x01\x02" {
            break;
        }
        let method = u16::from_le_bytes(zip[pos + 10..pos + 12].try_into()?);
        let comp_size = u32::from_le_bytes(zip[pos + 20..pos + 24].try_into()?) as usize;
        let name_len = u16::from_le_bytes(zip[pos + 28..pos + 30].try_into()?) as usize;
        let extra_len = u16::from_le_bytes(zip[pos + 30..pos + 32].try_into()?) as usize;
        let comment_len = u16::from_le_bytes(zip[pos + 32..pos + 34].try_into()?) as usize;
        let local_offset = u32::from_le_bytes(zip[pos + 42..pos + 46].try_into()?) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end > cd_end {
            break;
        }
        let name = String::from_utf8_lossy(&zip[name_start..name_end]).to_string();
        let norm_name = name.replace('\\', "/");
        let file_base = Path::new(&norm_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");

        if file_base.eq_ignore_ascii_case(target_name) && local_offset + 30 <= zip.len() {
            if &zip[local_offset..local_offset + 4] != b"PK\x03\x04" {
                bail!("Invalid local file header inside zip");
            }
            let l_name_len =
                u16::from_le_bytes(zip[local_offset + 26..local_offset + 28].try_into()?) as usize;
            let l_extra_len =
                u16::from_le_bytes(zip[local_offset + 28..local_offset + 30].try_into()?) as usize;
            let data_start = local_offset + 30 + l_name_len + l_extra_len;
            let data_end = data_start.saturating_add(comp_size);
            if data_end > zip.len() {
                bail!("Truncated zip entry data");
            }
            let raw = &zip[data_start..data_end];
            return match method {
                0 => Ok(raw.to_vec()),
                8 => {
                    let mut dec = DeflateDecoder::new(raw);
                    let mut out = Vec::new();
                    dec.read_to_end(&mut out)
                        .context("Failed to inflate deflated zip entry")?;
                    Ok(out)
                }
                m => bail!("Unsupported zip compression method {}", m),
            };
        }

        pos = name_end + extra_len + comment_len;
    }

    bail!("Binary '{}' not found inside zip archive", target_name)
}

fn replace_executable(exe_path: &Path, new_bytes: &[u8]) -> Result<()> {
    let parent = exe_path
        .parent()
        .ok_or_else(|| anyhow!("Executable has no parent directory"))?;
    let tmp_new = parent.join(".orbit-kb.update.tmp");
    let tmp_bak = if cfg!(target_os = "windows") {
        parent.join(".orbit-kb.old.exe")
    } else {
        parent.join(".orbit-kb.update.bak")
    };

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
        let _ = fs::rename(&tmp_bak, exe_path);
        return Err(e).context("Failed to replace binary (rolled back safely)");
    }
    // On Windows a running exe cannot be unlinked immediately; it will be cleaned up on next launch.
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
        let sample = "abc123def456  orbit-kb-aarch64-apple-darwin.tar.gz\n999888  orbit-kb-x86_64-pc-windows-msvc.zip\n";
        assert_eq!(
            find_expected_sha256(sample, "orbit-kb-aarch64-apple-darwin.tar.gz").as_deref(),
            Some("abc123def456")
        );
        assert_eq!(
            find_expected_sha256(sample, "orbit-kb-x86_64-pc-windows-msvc.zip").as_deref(),
            Some("999888")
        );
    }

    #[test]
    fn extracts_binary_from_pkzip_archive() {
        let tmp = std::env::temp_dir().join(format!("orbit_zip_upd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let payload = b"MZ-fake-orbit-windows-exe-bytes";
        fs::write(tmp.join("orbit-kb.exe"), payload).unwrap();

        let zip_bytes = crate::transfer::build_zip_from_dir(&tmp).unwrap();
        let extracted = extract_binary_from_zip(&zip_bytes, "orbit-kb.exe").unwrap();
        assert_eq!(extracted, payload);

        let _ = fs::remove_dir_all(&tmp);
    }
}

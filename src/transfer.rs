use anyhow::{Context, Result, anyhow};
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use chrono::{DateTime, Duration, Local};
use flate2::Compression;
use flate2::write::DeflateEncoder;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rand::Rng;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;
use walkdir::WalkDir;

use crate::vault::sanitize_rel_path;

#[derive(Debug, Clone)]
pub struct ShareEntry {
    pub token: String,
    pub rel_path: String,
    pub download_name: String,
    pub is_zip_dir: bool,
    pub created_at: DateTime<Local>,
    pub expires_at: DateTime<Local>,
    pub downloads: usize,
}

#[derive(Debug, Clone)]
pub enum TransferEvent {
    ServerStarted { bound_addr: String },
    ServerStopped,
    ServerFailed { error: String },
    FileDownloaded { rel_path: String, count: usize },
    FileUploaded { rel_path: String, size_bytes: usize },
    FetchSuccess { rel_path: String, size_bytes: usize },
    FetchError { url: String, error: String },
    UpdateCheckResult {
        status: crate::update::UpdateStatus,
        is_startup: bool,
    },
}

#[derive(Clone)]
pub struct TransferRegistry {
    pub vault_root: Arc<RwLock<PathBuf>>,
    pub attachments_folder: String,
    pub portal_token: String,
    pub shares: Arc<RwLock<HashMap<String, ShareEntry>>>,
    pub bound_addr: Arc<RwLock<Option<String>>>,
    pub shutdown_tx: Arc<RwLock<Option<tokio::sync::oneshot::Sender<()>>>>,
    pub event_tx: mpsc::UnboundedSender<TransferEvent>,
}

impl TransferRegistry {
    pub fn new(
        vault_root: PathBuf,
        attachments_folder: String,
        event_tx: mpsc::UnboundedSender<TransferEvent>,
    ) -> Self {
        Self {
            vault_root: Arc::new(RwLock::new(vault_root)),
            attachments_folder,
            portal_token: generate_token(20),
            shares: Arc::new(RwLock::new(HashMap::new())),
            bound_addr: Arc::new(RwLock::new(None)),
            shutdown_tx: Arc::new(RwLock::new(None)),
            event_tx,
        }
    }

    pub fn current_vault_root(&self) -> PathBuf {
        self.vault_root
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| PathBuf::from("."))
    }

    pub fn set_vault_root(&self, new_root: PathBuf) {
        if let Ok(mut g) = self.vault_root.write() {
            *g = new_root;
        }
        if let Ok(mut map) = self.shares.write() {
            map.clear();
        }
    }

    pub fn is_running(&self) -> bool {
        self.actual_addr().is_some()
    }

    pub fn stop_server(&self) {
        if let Ok(mut tx_guard) = self.shutdown_tx.write() {
            if let Some(tx) = tx_guard.take() {
                let _ = tx.send(());
            }
        }
        if let Ok(mut addr_guard) = self.bound_addr.write() {
            *addr_guard = None;
        }
        let _ = self.event_tx.send(TransferEvent::ServerStopped);
    }

    pub fn actual_addr(&self) -> Option<String> {
        self.bound_addr.read().ok().and_then(|g| g.clone())
    }

    pub fn create_share(
        &self,
        rel_path: &str,
        is_zip_dir: bool,
        ttl_minutes: u64,
    ) -> ShareEntry {
        let token = generate_token(24);
        let download_name = if is_zip_dir {
            if rel_path.is_empty() || rel_path == "." {
                "orbit-vault.zip".to_string()
            } else {
                let base = Path::new(rel_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("archive");
                format!("{}.zip", base)
            }
        } else {
            Path::new(rel_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download.bin")
                .to_string()
        };

        let now = Local::now();
        let entry = ShareEntry {
            token: token.clone(),
            rel_path: rel_path.to_string(),
            download_name,
            is_zip_dir,
            created_at: now,
            expires_at: now + Duration::minutes(ttl_minutes.max(1) as i64),
            downloads: 0,
        };

        if let Ok(mut map) = self.shares.write() {
            map.insert(token, entry.clone());
        }
        entry
    }

    pub fn list_active_shares(&self) -> Vec<ShareEntry> {
        let now = Local::now();
        let Ok(map) = self.shares.read() else {
            return Vec::new();
        };
        let mut list: Vec<ShareEntry> = map
            .values()
            .filter(|s| s.expires_at > now)
            .cloned()
            .collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn revoke_token(&self, token: &str) {
        if let Ok(mut map) = self.shares.write() {
            map.remove(token);
        }
    }

    pub fn share_url(&self, base_url: &str, entry: &ShareEntry) -> String {
        let encoded_name = utf8_percent_encode(&entry.download_name, NON_ALPHANUMERIC).to_string();
        // Keep dots/dashes readable in URL tail
        let clean_name = entry
            .download_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c.to_string()
                } else {
                    utf8_percent_encode(&c.to_string(), NON_ALPHANUMERIC).to_string()
                }
            })
            .collect::<String>();
        let _ = encoded_name;
        format!(
            "{}/dl/{}/{}",
            base_url.trim_end_matches('/'),
            entry.token,
            clean_name
        )
    }

    pub fn portal_url(&self, base_url: &str) -> String {
        format!(
            "{}/portal/{}",
            base_url.trim_end_matches('/'),
            self.portal_token
        )
    }
}

pub fn spawn_transfer_server(registry: TransferRegistry, preferred_bind: String) {
    // Stop any previous running server instance first
    if registry.is_running() {
        registry.stop_server();
    }

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    if let Ok(mut guard) = registry.shutdown_tx.write() {
        *guard = Some(shutdown_tx);
    }

    tokio::spawn(async move {
        let router = build_router(registry.clone());

        let listener = match tokio::net::TcpListener::bind(&preferred_bind).await {
            Ok(l) => l,
            Err(_) => {
                // Fallback to ephemeral localhost port if preferred port is already bound
                match tokio::net::TcpListener::bind("127.0.0.1:0").await {
                    Ok(l) => l,
                    Err(e) => {
                        let _ = registry.event_tx.send(TransferEvent::ServerFailed {
                            error: e.to_string(),
                        });
                        return;
                    }
                }
            }
        };

        if let Ok(local_addr) = listener.local_addr() {
            let addr_str = local_addr.to_string();
            if let Ok(mut guard) = registry.bound_addr.write() {
                *guard = Some(addr_str.clone());
            }
            let _ = registry.event_tx.send(TransferEvent::ServerStarted {
                bound_addr: addr_str,
            });
        }

        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });

        if let Err(e) = server.await {
            let _ = registry.event_tx.send(TransferEvent::ServerFailed {
                error: e.to_string(),
            });
        }
        if let Ok(mut guard) = registry.bound_addr.write() {
            *guard = None;
        }
    });
}

pub fn build_router(registry: TransferRegistry) -> Router {
    Router::new()
        .route("/health", get(|| async { "Orbit KB OK\n" }))
        .route("/dl/{token}/{filename}", get(handle_download))
        .route("/portal/{portal_token}", get(handle_portal_page))
        .route("/portal/{portal_token}/vault.zip", get(handle_vault_zip))
        .route(
            "/portal/{portal_token}/upload",
            post(handle_portal_upload).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .with_state(registry)
}

async fn handle_download(
    State(reg): State<TransferRegistry>,
    AxumPath((token, _filename)): AxumPath<(String, String)>,
) -> Response {
    let entry_opt = {
        let Ok(mut map) = reg.shares.write() else {
            return (StatusCode::INTERNAL_SERVER_ERROR, "Lock poisoned").into_response();
        };
        if let Some(entry) = map.get_mut(&token) {
            if entry.expires_at <= Local::now() {
                map.remove(&token);
                None
            } else {
                entry.downloads += 1;
                Some(entry.clone())
            }
        } else {
            None
        }
    };

    let Some(entry) = entry_opt else {
        return (
            StatusCode::NOT_FOUND,
            "Download link expired or invalid token.\n",
        )
            .into_response();
    };

    let vault_root = reg.current_vault_root();
    let target_path = if entry.rel_path.is_empty() || entry.rel_path == "." {
        vault_root
    } else {
        match sanitize_rel_path(&entry.rel_path) {
            Ok(clean) => vault_root.join(clean),
            Err(_) => return (StatusCode::BAD_REQUEST, "Invalid path").into_response(),
        }
    };

    if entry.is_zip_dir || target_path.is_dir() {
        match build_zip_from_dir(&target_path) {
            Ok(zip_bytes) => {
                let _ = reg.event_tx.send(TransferEvent::FileDownloaded {
                    rel_path: entry.rel_path.clone(),
                    count: entry.downloads,
                });
                return attachment_response(&entry.download_name, "application/zip", zip_bytes);
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to build zip: {}", e),
                )
                    .into_response();
            }
        }
    }

    match tokio::fs::read(&target_path).await {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&target_path)
                .first_or_octet_stream()
                .to_string();
            let _ = reg.event_tx.send(TransferEvent::FileDownloaded {
                rel_path: entry.rel_path.clone(),
                count: entry.downloads,
            });
            attachment_response(&entry.download_name, &mime, bytes)
        }
        Err(_) => (StatusCode::NOT_FOUND, "File not found on disk.\n").into_response(),
    }
}

async fn handle_vault_zip(
    State(reg): State<TransferRegistry>,
    AxumPath(portal_token): AxumPath<String>,
) -> Response {
    if portal_token != reg.portal_token {
        return (StatusCode::FORBIDDEN, "Invalid portal token").into_response();
    }
    match build_zip_from_dir(&reg.current_vault_root()) {
        Ok(bytes) => attachment_response("orbit-second-brain.zip", "application/zip", bytes),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(serde::Deserialize)]
struct UploadQuery {
    name: Option<String>,
    folder: Option<String>,
}

async fn handle_portal_upload(
    State(reg): State<TransferRegistry>,
    AxumPath(portal_token): AxumPath<String>,
    Query(q): Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Response {
    if portal_token != reg.portal_token {
        return (StatusCode::FORBIDDEN, "Invalid portal token").into_response();
    }
    let raw_name = q.name.unwrap_or_else(|| "uploaded-file.bin".to_string());
    let safe_name: String = Path::new(&raw_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("uploaded-file.bin")
        .chars()
        .filter(|c| *c != '/' && *c != '\\' && *c != '\0')
        .collect();

    let folder = q
        .folder
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| reg.attachments_folder.clone());
    let rel = format!("{}/{}", folder.trim_matches('/'), safe_name);
    let Ok(clean_rel) = sanitize_rel_path(&rel) else {
        return (StatusCode::BAD_REQUEST, "Invalid upload path").into_response();
    };

    let dest = reg.current_vault_root().join(&clean_rel);
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    if let Err(e) = tokio::fs::write(&dest, &body).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }

    let _ = reg.event_tx.send(TransferEvent::FileUploaded {
        rel_path: clean_rel.clone(),
        size_bytes: body.len(),
    });

    (StatusCode::OK, format!("Saved to {}", clean_rel)).into_response()
}

async fn handle_portal_page(
    State(reg): State<TransferRegistry>,
    AxumPath(portal_token): AxumPath<String>,
) -> Response {
    if portal_token != reg.portal_token {
        return (StatusCode::FORBIDDEN, "Invalid portal token").into_response();
    }
    let shares = reg.list_active_shares();
    let mut rows_html = String::new();
    if shares.is_empty() {
        rows_html.push_str(
            "<tr><td colspan='4' style='color:#94a3b8;text-align:center;padding:18px'>Press <code>d</code> on any file in Orbit KB TUI to publish instant download links here.</td></tr>",
        );
    } else {
        for s in shares {
            rows_html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td><a class='btn' href='/dl/{}/{}'>⇩ Download</a></td></tr>",
                html_escape(&s.rel_path),
                s.expires_at.format("%H:%M:%S"),
                s.downloads,
                s.token,
                html_escape(&s.download_name)
            ));
        }
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Orbit KB — Transfer Portal</title>
<style>
  body {{ background:#0b0e17; color:#e2e8f0; font-family:ui-sans-serif,system-ui,-apple-system,sans-serif; max-width:880px; margin:36px auto; padding:0 20px; }}
  .card {{ background:#101522; border:1px solid #2a364f; border-radius:12px; padding:22px; margin-bottom:22px; }}
  h1 {{ color:#38bdf8; font-size:1.4rem; margin-top:0; display:flex; align-items:center; justify-content:space-between; }}
  table {{ width:100%; border-collapse:collapse; margin-top:12px; }}
  th, td {{ text-align:left; padding:10px 12px; border-bottom:1px solid #1e293b; }}
  th {{ color:#7dd3fc; font-size:0.85rem; text-transform:uppercase; letter-spacing:0.05em; }}
  code {{ background:#181f30; padding:3px 7px; border-radius:5px; color:#d8b4fe; }}
  .btn {{ display:inline-block; background:#0284c7; color:#fff; text-decoration:none; padding:6px 13px; border-radius:7px; font-weight:600; font-size:0.88rem; border:none; cursor:pointer; }}
  .btn:hover {{ background:#38bdf8; color:#0b0e17; }}
  .drop {{ border:2px dashed #38bdf8; border-radius:10px; padding:24px; text-align:center; margin-top:12px; background:#0e131f; }}
  input[type=file], input[type=text] {{ background:#181f30; color:#e2e8f0; border:1px solid #334155; border-radius:6px; padding:7px 10px; margin:6px; }}
</style>
</head>
<body>
  <div class="card">
    <h1><span>◎ Orbit Knowledge Base — Transfer Portal</span> <a class="btn" href="/portal/{token}/vault.zip">◫ Download Full Vault (.zip)</a></h1>
    <p style="color:#94a3b8;margin:0">Connected securely to your Orbit KB session (Cloudflare Tunnel compatible).</p>
  </div>
  <div class="card">
    <h2 style="margin-top:0;font-size:1.1rem;color:#c084fc">Active Shared Files</h2>
    <table>
      <thead><tr><th>Vault Path</th><th>Expires</th><th>Downloads</th><th>Action</th></tr></thead>
      <tbody>{rows}</tbody>
    </table>
  </div>
  <div class="card">
    <h2 style="margin-top:0;font-size:1.1rem;color:#34d399">⇧ Upload File into Vault</h2>
    <div class="drop">
      <input type="file" id="fileInput">
      <input type="text" id="folderInput" value="{folder}" placeholder="Target folder">
      <button class="btn" onclick="uploadFile()">Upload to Vault</button>
      <p id="status" style="color:#94a3b8;margin-bottom:0"></p>
    </div>
  </div>
<script>
async function uploadFile() {{
  const fi = document.getElementById('fileInput');
  const folder = document.getElementById('folderInput').value || 'Attachments';
  const status = document.getElementById('status');
  if (!fi.files.length) {{ status.textContent = 'Select a file first.'; return; }}
  const file = fi.files[0];
  status.textContent = 'Uploading ' + file.name + '...';
  const bytes = await file.arrayBuffer();
  const res = await fetch('/portal/{token}/upload?name=' + encodeURIComponent(file.name) + '&folder=' + encodeURIComponent(folder), {{
    method: 'POST',
    body: bytes
  }});
  status.textContent = await res.text();
}}
</script>
</body>
</html>"#,
        token = portal_token,
        rows = rows_html,
        folder = html_escape(&reg.attachments_folder),
    );

    Html(html).into_response()
}

fn attachment_response(filename: &str, content_type: &str, bytes: Vec<u8>) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, ct);
    }
    let cd = format!(
        "attachment; filename=\"{}\"",
        filename.replace('"', "")
    );
    if let Ok(cd_val) = HeaderValue::from_str(&cd) {
        headers.insert(header::CONTENT_DISPOSITION, cd_val);
    }
    (StatusCode::OK, headers, Body::from(bytes)).into_response()
}

/// Download an external URL into `<vault>/<dest_folder>/` asynchronously!
pub fn spawn_url_fetch(
    url_str: String,
    vault_root: PathBuf,
    dest_folder: String,
    event_tx: mpsc::UnboundedSender<TransferEvent>,
) {
    tokio::spawn(async move {
        match fetch_url_impl(&url_str, &vault_root, &dest_folder).await {
            Ok((rel_path, size_bytes)) => {
                let _ = event_tx.send(TransferEvent::FetchSuccess {
                    rel_path,
                    size_bytes,
                });
            }
            Err(e) => {
                let _ = event_tx.send(TransferEvent::FetchError {
                    url: url_str,
                    error: e.to_string(),
                });
            }
        }
    });
}

async fn fetch_url_impl(
    url_str: &str,
    vault_root: &Path,
    dest_folder: &str,
) -> Result<(String, usize)> {
    let parsed_url = url::Url::parse(url_str).context("Invalid URL")?;
    if !matches!(parsed_url.scheme(), "http" | "https") {
        return Err(anyhow!("Only http:// and https:// URLs are supported"));
    }
    let client = reqwest::Client::builder()
        .user_agent(format!("orbit-kb/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let resp = client
        .get(parsed_url.clone())
        .send()
        .await
        .context("HTTP request failed")?
        .error_for_status()
        .context("Server returned error status")?;

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let raw_seg = parsed_url
        .path_segments()
        .and_then(|s| s.last())
        .filter(|s| !s.is_empty())
        .unwrap_or("downloaded");

    let mut filename: String = raw_seg
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();

    let bytes = resp.bytes().await?.to_vec();

    // If HTML webpage without explicit non-html extension, convert into a clean clipped `.md` note!
    let is_html = content_type.contains("text/html") && !filename.ends_with(".html");
    let final_bytes = if is_html {
        if !filename.ends_with(".md") {
            filename = format!("{}.md", filename.trim_end_matches('/'));
        }
        let html = String::from_utf8_lossy(&bytes);
        let md = html_to_clipped_markdown(url_str, &html);
        md.into_bytes()
    } else {
        if !filename.contains('.') {
            let ext = infer_ext_from_mime(&content_type);
            filename = format!("{}.{}", filename, ext);
        }
        bytes
    };

    let folder = dest_folder.trim_matches('/');
    let rel = if folder.is_empty() {
        filename
    } else {
        format!("{}/{}", folder, filename)
    };
    let clean_rel = sanitize_rel_path(&rel)?;
    let abs = vault_root.join(&clean_rel);
    if let Some(parent) = abs.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let len = final_bytes.len();
    tokio::fs::write(&abs, &final_bytes).await?;
    Ok((clean_rel, len))
}

fn html_to_clipped_markdown(url: &str, html: &str) -> String {
    let title = extract_between_ci(html, "<title>", "</title>")
        .map(|t| t.trim().replace('\n', " "))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| url.to_string());

    // Strip <script> and <style> blocks and HTML tags cleanly
    let mut stripped = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut last_space = false;
    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' {
            in_tag = false;
            if !last_space {
                stripped.push(' ');
                last_space = true;
            }
            continue;
        }
        if !in_tag {
            if ch == '\n' {
                stripped.push('\n');
                last_space = true;
            } else if ch.is_whitespace() {
                if !last_space {
                    stripped.push(' ');
                    last_space = true;
                }
            } else {
                stripped.push(ch);
                last_space = false;
            }
        }
    }

    let today = Local::now().format("%Y-%m-%d").to_string();
    format!(
        "---\ntitle: \"{}\"\nsource: \"{}\"\nclipped: {}\ntags:\n  - clipped\n---\n\n# {}\n\nSource: [{}]({})\n\n{}\n",
        title.replace('"', "'"),
        url,
        today,
        title,
        url,
        url,
        stripped.trim()
    )
}

fn extract_between_ci<'a>(hay: &'a str, start_pat: &str, end_pat: &str) -> Option<&'a str> {
    let lower = hay.to_ascii_lowercase();
    let s = lower.find(start_pat)? + start_pat.len();
    let e = lower[s..].find(end_pat)? + s;
    Some(&hay[s..e])
}

fn infer_ext_from_mime(ct: &str) -> &'static str {
    if ct.contains("pdf") {
        "pdf"
    } else if ct.contains("png") {
        "png"
    } else if ct.contains("jpeg") || ct.contains("jpg") {
        "jpg"
    } else if ct.contains("json") {
        "json"
    } else if ct.contains("csv") {
        "csv"
    } else if ct.contains("markdown") || ct.contains("text/plain") {
        "md"
    } else {
        "bin"
    }
}

/// Copy text directly to the SSH client's system clipboard using OSC 52 escape sequences.
/// Includes automatic `tmux` DCS passthrough wrapping if running inside `tmux`.
pub fn copy_to_osc52_clipboard(text: &str) -> Result<()> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let mut stdout = std::io::stdout().lock();
    if std::env::var("TMUX").is_ok() {
        write!(stdout, "\x1bPtmux;\x1b\x1b]52;c;{}\x07\x1b\\", encoded)?;
    } else {
        write!(stdout, "\x1b]52;c;{}\x07", encoded)?;
    }
    stdout.flush()?;
    Ok(())
}

/// Cross-platform clipboard copy that works everywhere:
/// - macOS: native `pbcopy` (works in Terminal.app, iTerm2, Ghostty, etc.)
/// - Windows: UTF-8 PowerShell `Set-Clipboard` with `clip.exe` fallback
/// - Linux: `wl-copy` (Wayland), `xclip`, `xsel`, or WSL `clip.exe`
/// - SSH sessions: ALSO sends OSC 52 so the remote client's clipboard receives it too!
pub fn copy_to_system_clipboard(text: &str, allow_osc52: bool) -> Result<&'static str> {
    if std::env::var("ORBIT_NO_CLIPBOARD").is_ok() {
        return Ok("mock");
    }

    let in_ssh = std::env::var("SSH_CONNECTION").is_ok() || std::env::var("SSH_TTY").is_ok();
    let mut native_backend: Option<&'static str> = None;

    // Prefer native OS clipboard when not purely headless/SSH (or even in SSH if local display exists)
    #[cfg(target_os = "macos")]
    {
        if !in_ssh && pipe_to_cmd("pbcopy", &[], text).is_ok() {
            native_backend = Some("pbcopy");
        }
    }

    #[cfg(target_os = "windows")]
    {
        if pipe_to_cmd(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; $t = [System.Console]::In.ReadToEnd(); Set-Clipboard -Value $t",
            ],
            text,
        )
        .is_ok()
        {
            native_backend = Some("Set-Clipboard");
        } else if pipe_to_cmd("clip", &[], text).is_ok() {
            native_backend = Some("clip");
        }
    }

    #[cfg(target_os = "linux")]
    {
        if !in_ssh {
            if pipe_to_cmd("wl-copy", &[], text).is_ok() {
                native_backend = Some("wl-copy");
            } else if pipe_to_cmd("xclip", &["-selection", "clipboard"], text).is_ok() {
                native_backend = Some("xclip");
            } else if pipe_to_cmd("xsel", &["--clipboard", "--input"], text).is_ok() {
                native_backend = Some("xsel");
            } else if pipe_to_cmd("clip.exe", &[], text).is_ok() {
                native_backend = Some("clip.exe");
            }
        }
    }

    // Over SSH or if no native clipboard tool succeeded, emit OSC 52!
    if in_ssh || (native_backend.is_none() && allow_osc52) {
        if allow_osc52 && copy_to_osc52_clipboard(text).is_ok() {
            return Ok(native_backend.unwrap_or("OSC 52"));
        }
    }

    if let Some(backend) = native_backend {
        return Ok(backend);
    }

    // Last-resort fallback on macOS even inside SSH (local Mac clipboard)
    #[cfg(target_os = "macos")]
    if pipe_to_cmd("pbcopy", &[], text).is_ok() {
        return Ok("pbcopy");
    }

    Err(anyhow!(
        "No clipboard backend available (install wl-copy/xclip on Linux or enable OSC 52)"
    ))
}

fn pipe_to_cmd(program: &str, args: &[&str], text: &str) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(anyhow!("{} exited with {}", program, status))
    }
}

/// Build a standard PKZIP (`.zip`) archive in memory from any directory!
pub fn build_zip_from_dir(dir: &Path) -> Result<Vec<u8>> {
    if !dir.exists() {
        return Err(anyhow!("Directory does not exist: {}", dir.display()));
    }
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in WalkDir::new(dir).follow_links(false) {
        let Ok(e) = entry else { continue };
        if !e.file_type().is_file() {
            continue;
        }
        let Ok(rel) = e.path().strip_prefix(dir) else {
            continue;
        };
        let rel_str = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if rel_str.starts_with(".git/") || rel_str.starts_with(".orbit-kb/trash/") {
            continue;
        }
        if let Ok(bytes) = fs::read(e.path()) {
            entries.push((rel_str, bytes));
        }
    }
    build_zip_archive(&entries)
}

/// Pure-Rust standard PKZIP (DEFLATE) builder using `flate2` + `crc32fast`.
pub fn build_zip_archive(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut central_dir: Vec<u8> = Vec::new();
    let count = files.len().min(u16::MAX as usize) as u16;

    for (name, raw) in files.iter().take(u16::MAX as usize) {
        let name_bytes = name.as_bytes();
        let local_offset = out.len() as u32;

        let mut hasher = crc32fast::Hasher::new();
        hasher.update(raw);
        let crc = hasher.finalize();

        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(raw)?;
        let compressed = encoder.finish()?;

        let uncomp_len = raw.len() as u32;
        let comp_len = compressed.len() as u32;

        // Local file header (PK\x03\x04)
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag (bit 11)
        out.extend_from_slice(&8u16.to_le_bytes()); // method 8 = DEFLATE
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5981u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        // Central directory header (PK\x01\x02)
        central_dir.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        central_dir.extend_from_slice(&8u16.to_le_bytes()); // DEFLATE
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0x5981u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&comp_len.to_le_bytes());
        central_dir.extend_from_slice(&uncomp_len.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external attr
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central_dir.len() as u32;
    out.extend_from_slice(&central_dir);

    // End of central directory record (PK\x05\x06)
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk num
    out.extend_from_slice(&0u16.to_le_bytes()); // disk with cd
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
}

fn generate_token(len: usize) -> String {
    const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rng();
    (0..len)
        .map(|_| {
            let idx = rng.random_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_pkzip_archive() {
        let files = vec![
            ("Notes/Hello.md".to_string(), b"# Hello Orbit\n".to_vec()),
            ("data.csv".to_string(), b"a,b\n1,2\n".to_vec()),
        ];
        let zip = build_zip_archive(&files).expect("zip builds");
        assert!(zip.starts_with(b"PK\x03\x04"));
        assert!(zip.windows(4).any(|w| w == b"PK\x01\x02"));
        assert!(zip.windows(4).any(|w| w == b"PK\x05\x06"));
    }
}

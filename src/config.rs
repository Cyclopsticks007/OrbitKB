use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::theme::{BorderKind, IconKind};

/// Default GitHub repository slug used by `orbit-kb update`.
/// Can be overridden via `ORBIT_UPDATE_REPO` env var or `update_repo` in config.toml.
pub const DEFAULT_UPDATE_REPO: &str = "Cyclopsticks007/OrbitKB";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegisteredVault {
    pub name: String,
    pub path: String,
    #[serde(default = "default_vault_kind")]
    pub kind: String,
}

fn default_vault_kind() -> String {
    "orbit".to_string()
}

#[derive(Debug, Clone)]
pub struct VaultChoice {
    pub name: String,
    pub path: PathBuf,
    pub source: String,
    pub is_registered: bool,
    pub note_count: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct DirEntryInfo {
    pub name: String,
    pub path: PathBuf,
    pub has_obsidian: bool,
    pub has_orbit: bool,
    pub has_markdown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub default_vault: Option<String>,
    pub recent_vaults: Vec<String>,
    /// Managed library of vaults registered in Orbit KB (created, linked, or imported).
    pub vaults: Vec<RegisteredVault>,
    /// Default parent folder for newly created and imported Orbit vaults (defaults to `~/Orbit Vaults`).
    pub vaults_home: Option<String>,
    pub theme: String,
    pub border_style: BorderKind,
    pub icon_set: IconKind,
    pub compact_mode: bool,
    pub vim_mode: bool,
    pub auto_format_tables_on_save: bool,
    pub show_line_numbers: bool,
    pub show_backlinks_panel: bool,
    pub daily_notes_folder: String,
    pub attachments_folder: String,
    pub auto_check_updates: bool,
    pub update_repo: Option<String>,
    pub server: TransferServerConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferServerConfig {
    /// Optional SSH & Cloudflare Tunnel HTTP transfer server (OFF by default on clean installs).
    pub enabled: bool,
    pub bind_addr: String,
    pub public_url: Option<String>,
    pub token_ttl_minutes: u64,
    pub osc52_clipboard: bool,
    pub ssh_host_hint: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_vault: None,
            recent_vaults: Vec::new(),
            vaults: Vec::new(),
            vaults_home: None,
            theme: "Orbit Dark".to_string(),
            border_style: BorderKind::Rounded,
            icon_set: IconKind::Unicode,
            compact_mode: false,
            vim_mode: true,
            auto_format_tables_on_save: true,
            show_line_numbers: true,
            show_backlinks_panel: true,
            daily_notes_folder: "Daily".to_string(),
            attachments_folder: "Attachments".to_string(),
            auto_check_updates: true,
            update_repo: None,
            server: TransferServerConfig::default(),
        }
    }
}

impl Default for TransferServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_addr: "127.0.0.1:7878".to_string(),
            public_url: std::env::var("ORBIT_PUBLIC_URL").ok(),
            token_ttl_minutes: 60,
            osc52_clipboard: true,
            ssh_host_hint: std::env::var("ORBIT_SSH_HOST").ok(),
        }
    }
}

impl AppConfig {
    pub fn global_config_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            dirs::config_dir()
                .map(|d| d.join("orbit-kb").join("config.toml"))
                .or_else(|| dirs::home_dir().map(|h| h.join(".orbit-kb").join("config.toml")))
        }
        #[cfg(not(target_os = "windows"))]
        {
            // Prefer ~/.config/orbit-kb/config.toml on macOS/Linux so it's consistent across local & SSH
            dirs::home_dir()
                .map(|h| h.join(".config").join("orbit-kb").join("config.toml"))
                .or_else(|| dirs::config_dir().map(|d| d.join("orbit-kb").join("config.toml")))
        }
    }

    pub fn load_global() -> Self {
        if let Some(global_cfg) = Self::global_config_path() {
            if global_cfg.exists() {
                if let Ok(raw) = fs::read_to_string(&global_cfg) {
                    if let Ok(mut cfg) = toml::from_str::<AppConfig>(&raw) {
                        cfg.apply_env_overrides();
                        return cfg;
                    }
                }
            }
        }
        let mut cfg = Self::default();
        cfg.apply_env_overrides();
        cfg
    }

    pub fn save_global(&self) -> Result<PathBuf> {
        let path = Self::global_config_path()
            .context("Could not determine home/config directory")?;
        Self::write_toml_file(&path, self)?;
        Ok(path)
    }

    fn write_toml_file(path: &Path, cfg: &AppConfig) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(cfg).context("Failed to serialize config")?;
        let tmp = path.with_extension("toml.tmp");
        if fs::write(&tmp, &body).is_ok() && fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
        fs::write(path, body).with_context(|| format!("Failed to write {}", path.display()))?;
        Ok(())
    }

    /// Copy all user appearance, editor, update, and folder preferences from `other`.
    pub fn copy_preferences_from(&mut self, other: &AppConfig) {
        self.theme = other.theme.clone();
        self.border_style = other.border_style;
        self.icon_set = other.icon_set;
        self.compact_mode = other.compact_mode;
        self.vim_mode = other.vim_mode;
        self.auto_format_tables_on_save = other.auto_format_tables_on_save;
        self.show_line_numbers = other.show_line_numbers;
        self.show_backlinks_panel = other.show_backlinks_panel;
        self.daily_notes_folder = other.daily_notes_folder.clone();
        self.attachments_folder = other.attachments_folder.clone();
        self.auto_check_updates = other.auto_check_updates;
        if other.vaults_home.is_some() {
            self.vaults_home = other.vaults_home.clone();
        }
        if other.update_repo.is_some() {
            self.update_repo = other.update_repo.clone();
        }
        self.server = other.server.clone();
    }

    /// Save all user preferences to `~/.config/orbit-kb/config.toml` while preserving
    /// the global vault library (`vaults`, `default_vault`, `recent_vaults`).
    pub fn save_preferences_globally(&self) -> Result<PathBuf> {
        let mut global = Self::load_global();
        global.copy_preferences_from(self);
        global.save_global()
    }

    /// Persist settings globally (`~/.config/orbit-kb/config.toml`) AND into the active vault
    /// (skipping the temporary onboarding staging dir).
    pub fn persist_everywhere(&self, vault_root: &Path) -> Result<PathBuf> {
        let global_path = self.save_preferences_globally()?;
        let staging = Self::onboarding_staging_dir();
        let is_staging = vault_root.canonicalize().ok() == staging.canonicalize().ok()
            || vault_root == staging;
        if !is_staging && vault_root.is_dir() {
            let _ = self.save_to_vault(vault_root);
        }
        Ok(global_path)
    }

    pub fn vault_config_path(vault_root: &Path) -> PathBuf {
        vault_root.join(".orbit-kb").join("config.toml")
    }

    pub fn load(vault_root: &Path) -> Self {
        let global_path = Self::global_config_path();
        Self::load_from_paths(global_path.as_deref(), vault_root)
    }

    /// Load merged config where `~/.config/orbit-kb/config.toml` is authoritative for global
    /// appearance & editor preferences (so theme/border/icons never snap back when switching
    /// vaults or relaunching), while per-vault `.orbit-kb/config.toml` supplies vault-specific
    /// folder/remote settings if set.
    pub fn load_from_paths(global_path: Option<&Path>, vault_root: &Path) -> Self {
        let global_exists = global_path.map(|p| p.exists()).unwrap_or(false);
        let global_cfg = global_path
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| toml::from_str::<AppConfig>(&raw).ok());

        let vault_path = Self::vault_config_path(vault_root);
        let vault_cfg = fs::read_to_string(&vault_path)
            .ok()
            .and_then(|raw| toml::from_str::<AppConfig>(&raw).ok());

        let mut cfg = match (global_exists, global_cfg, vault_cfg) {
            (true, Some(mut g), Some(v)) => {
                // Global config owns UI/appearance/editor preferences & vault library.
                // Honor vault-specific folder/remote overrides only when non-default.
                let defaults = AppConfig::default();
                if v.daily_notes_folder != defaults.daily_notes_folder
                    && g.daily_notes_folder == defaults.daily_notes_folder
                {
                    g.daily_notes_folder = v.daily_notes_folder;
                }
                if v.attachments_folder != defaults.attachments_folder
                    && g.attachments_folder == defaults.attachments_folder
                {
                    g.attachments_folder = v.attachments_folder;
                }
                if v.server.enabled && !g.server.enabled {
                    g.server.enabled = true;
                }
                if v.server.public_url.is_some() && g.server.public_url.is_none() {
                    g.server.public_url = v.server.public_url;
                }
                if v.server.ssh_host_hint.is_some() && g.server.ssh_host_hint.is_none() {
                    g.server.ssh_host_hint = v.server.ssh_host_hint;
                }
                g
            }
            (_, Some(g), None) => g,
            (_, None, Some(v)) => v,
            _ => Self::default(),
        };

        cfg.apply_env_overrides();
        cfg
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(url) = std::env::var("ORBIT_PUBLIC_URL") {
            if !url.trim().is_empty() {
                self.server.public_url = Some(url.trim().trim_end_matches('/').to_string());
                self.server.enabled = true;
            }
        }
        if let Ok(bind) = std::env::var("ORBIT_BIND_ADDR") {
            if !bind.trim().is_empty() {
                self.server.bind_addr = bind.trim().to_string();
            }
        }
        if let Ok(repo) = std::env::var("ORBIT_UPDATE_REPO") {
            if !repo.trim().is_empty() {
                self.update_repo = Some(repo.trim().to_string());
            }
        }
    }

    pub fn effective_update_repo(&self) -> String {
        if let Ok(repo) = std::env::var("ORBIT_UPDATE_REPO") {
            if !repo.trim().is_empty() {
                return repo.trim().to_string();
            }
        }
        self.update_repo
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_UPDATE_REPO.to_string())
    }

    /// Default parent folder for newly created and imported Orbit vaults (`~/Orbit Vaults`).
    pub fn effective_vaults_home(&self) -> PathBuf {
        if let Some(custom) = &self.vaults_home {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return expand_tilde(trimmed);
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Orbit Vaults")
    }

    /// Empty lightweight directory used only as a backdrop during first-run onboarding
    /// so Orbit KB never scans the user's entire home directory before they pick a vault.
    pub fn onboarding_staging_dir() -> PathBuf {
        let base = Self::global_config_path()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join(".onboarding-staging");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    /// Register (or update) a vault in Orbit's persistent library (`~/.config/orbit-kb/config.toml`).
    pub fn register_vault(
        &mut self,
        name: Option<&str>,
        vault_path: &Path,
        kind: &str,
        set_default: bool,
    ) -> Result<PathBuf> {
        let resolved = vault_path
            .canonicalize()
            .unwrap_or_else(|_| vault_path.to_path_buf());
        let resolved_str = resolved.display().to_string();
        let display_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                resolved
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Orbit Vault")
                    .to_string()
            });

        let mut global = Self::load_global();

        if let Some(existing) = global.vaults.iter_mut().find(|v| {
            expand_tilde(&v.path)
                .canonicalize()
                .unwrap_or_else(|_| expand_tilde(&v.path))
                == resolved
        }) {
            if name.map(|n| !n.trim().is_empty()).unwrap_or(false) {
                existing.name = display_name.clone();
            }
            if !kind.is_empty() && existing.kind == "recent" {
                existing.kind = kind.to_string();
            }
        } else {
            global.vaults.insert(
                0,
                RegisteredVault {
                    name: display_name,
                    path: resolved_str.clone(),
                    kind: if kind.is_empty() {
                        "orbit".to_string()
                    } else {
                        kind.to_string()
                    },
                },
            );
        }

        global.recent_vaults.retain(|p| p != &resolved_str);
        global.recent_vaults.insert(0, resolved_str.clone());
        global.recent_vaults.truncate(12);

        if set_default {
            global.default_vault = Some(resolved_str.clone());
            self.default_vault = Some(resolved_str.clone());
        }
        global.copy_preferences_from(self);

        self.vaults = global.vaults.clone();
        self.recent_vaults = global.recent_vaults.clone();
        global.save_global()
    }

    /// Remove a vault from Orbit's library & recents without touching files on disk.
    pub fn remove_vault(&mut self, vault_path: &Path) -> Result<bool> {
        let resolved = vault_path
            .canonicalize()
            .unwrap_or_else(|_| vault_path.to_path_buf());
        let resolved_str = resolved.display().to_string();

        let mut global = Self::load_global();
        let before_v = global.vaults.len();
        let before_r = global.recent_vaults.len();

        global.vaults.retain(|v| {
            let p = expand_tilde(&v.path);
            let c = p.canonicalize().unwrap_or(p);
            c != resolved && v.path != resolved_str
        });
        global.recent_vaults.retain(|r| {
            let p = expand_tilde(r);
            let c = p.canonicalize().unwrap_or(p);
            c != resolved && r != &resolved_str
        });
        if let Some(def) = &global.default_vault {
            let p = expand_tilde(def);
            let c = p.canonicalize().unwrap_or(p);
            if c == resolved || def == &resolved_str {
                global.default_vault = global
                    .vaults
                    .first()
                    .map(|v| v.path.clone())
                    .or_else(|| global.recent_vaults.first().cloned());
            }
        }

        let removed = global.vaults.len() < before_v || global.recent_vaults.len() < before_r;
        if removed {
            global.save_global()?;
            self.vaults = global.vaults;
            self.recent_vaults = global.recent_vaults;
            self.default_vault = global.default_vault;
        }
        Ok(removed)
    }

    /// Record a vault path as default & most recent in `~/.config/orbit-kb/config.toml`.
    pub fn record_vault_selection(&mut self, vault_path: &Path) -> Result<PathBuf> {
        let kind = if vault_path.join(".orbit-kb").is_dir() && !vault_path.join(".obsidian").is_dir()
        {
            "orbit"
        } else if vault_path.join(".obsidian").is_dir() {
            "obsidian"
        } else {
            "linked"
        };
        self.register_vault(None, vault_path, kind, true)
    }

    pub fn save_to_vault(&self, vault_root: &Path) -> Result<PathBuf> {
        let path = Self::vault_config_path(vault_root);
        Self::write_toml_file(&path, self)?;
        Ok(path)
    }

    pub fn effective_base_url(&self, actual_addr: Option<&str>) -> String {
        if let Some(pub_url) = &self.server.public_url {
            let trimmed = pub_url.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        let addr = actual_addr.unwrap_or(&self.server.bind_addr);
        format!("http://{}", addr)
    }
}

/// Expand leading `~` or `~/` (and `~\` on Windows), stripping drag-and-drop quotes & `\ ` escapes.
pub fn expand_tilde(input: &str) -> PathBuf {
    let mut trimmed = input.trim().trim_matches('"').trim_matches('\'').to_string();
    // macOS Finder drag-and-drop into Terminal escapes spaces as `\ `
    if !cfg!(windows) && trimmed.contains("\\ ") {
        trimmed = trimmed.replace("\\ ", " ");
    }
    if trimmed == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Fast bounded count of Markdown notes in a vault (capped at 500 to keep UI instant).
fn quick_note_count(root: &Path) -> Option<usize> {
    let mut count = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited_dirs = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 || visited_dirs > 120 || count >= 500 {
            break;
        }
        visited_dirs += 1;
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            let name = ent.file_name();
            let name_s = name.to_string_lossy();
            if name_s.starts_with('.') || name_s == "node_modules" || name_s == "target" {
                continue;
            }
            if p.is_dir() {
                stack.push((p, depth + 1));
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("md"))
                .unwrap_or(false)
            {
                count += 1;
                if count >= 500 {
                    break;
                }
            }
        }
    }
    Some(count)
}

/// List visible subdirectories of `dir` for the interactive folder browser.
pub fn list_subdirectories(dir: &Path) -> Vec<DirEntryInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let has_obsidian = p.join(".obsidian").is_dir();
        let has_orbit = p.join(".orbit-kb").is_dir();
        let has_markdown = fs::read_dir(&p)
            .ok()
            .map(|rd| {
                rd.flatten().take(40).any(|child| {
                    child
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("md"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        out.push(DirEntryInfo {
            name,
            path: p,
            has_obsidian,
            has_orbit,
            has_markdown,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Tab-complete a partial directory path entered by the user (preserves `~/` prefix if used).
pub fn complete_directory_path(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Some("~/".to_string());
    }
    let uses_tilde = raw.starts_with("~/") || raw == "~";
    let expanded = expand_tilde(raw);
    let (parent, prefix) = if raw.ends_with('/') || raw.ends_with('\\') {
        (expanded, String::new())
    } else {
        let parent = expanded
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let prefix = expanded
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        (parent, prefix)
    };

    let entries = list_subdirectories(&parent);
    let matches: Vec<&DirEntryInfo> = entries
        .iter()
        .filter(|e| e.name.to_lowercase().starts_with(&prefix))
        .collect();
    if matches.is_empty() {
        return None;
    }

    let chosen = matches[0].path.clone();
    let sep = if cfg!(windows) { "\\" } else { "/" };
    if uses_tilde {
        if let Some(home) = dirs::home_dir() {
            if let Ok(rel) = chosen.strip_prefix(&home) {
                return Some(format!("~{}{}{}", sep, rel.display(), sep));
            }
        }
    }
    Some(format!("{}{}", chosen.display(), sep))
}

/// Automatically detect registered Orbit vaults, managed vaults, Obsidian vaults, iCloud vaults, and recents.
pub fn discover_obsidian_vaults() -> Vec<VaultChoice> {
    let mut found: Vec<VaultChoice> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    let mut push_if_valid = |name_override: Option<String>,
                             path: PathBuf,
                             source: &str,
                             is_registered: bool| {
        if !path.is_dir() {
            return;
        }
        let canon = path.canonicalize().unwrap_or(path);
        if seen.insert(canon.clone()) {
            let name = name_override
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    canon
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Vault")
                        .to_string()
                });
            let note_count = quick_note_count(&canon);
            found.push(VaultChoice {
                name,
                path: canon,
                source: source.to_string(),
                is_registered,
                note_count,
            });
        }
    };

    // 1. User's registered Orbit Vault Library (top priority)
    let global = AppConfig::load_global();
    let default_canon = global
        .default_vault
        .as_deref()
        .map(expand_tilde)
        .and_then(|p| p.canonicalize().ok());

    for v in &global.vaults {
        let p = expand_tilde(&v.path);
        let is_default = default_canon
            .as_ref()
            .map(|d| p.canonicalize().ok().as_ref() == Some(d))
            .unwrap_or(false);
        let label = match v.kind.as_str() {
            "imported" => {
                if is_default {
                    "Imported · Default"
                } else {
                    "Imported into Orbit"
                }
            }
            "linked" => {
                if is_default {
                    "Linked · Default"
                } else {
                    "Linked Folder"
                }
            }
            "obsidian" => {
                if is_default {
                    "Obsidian · Default"
                } else {
                    "Obsidian (Linked)"
                }
            }
            _ => {
                if is_default {
                    "Orbit Vault · Default"
                } else {
                    "Orbit Vault"
                }
            }
        };
        push_if_valid(Some(v.name.clone()), p, label, true);
    }

    if let Some(def) = &global.default_vault {
        push_if_valid(None, expand_tilde(def), "Default Vault", true);
    }
    for recent in &global.recent_vaults {
        push_if_valid(None, expand_tilde(recent), "Recent Vault", true);
    }

    // 2. Managed ~/Orbit Vaults/* folders
    let vaults_home = global.effective_vaults_home();
    if let Ok(entries) = fs::read_dir(&vaults_home) {
        for ent in entries.flatten() {
            let p = ent.path();
            let fname = ent.file_name().to_string_lossy().to_string();
            if p.is_dir() && !fname.starts_with('.') {
                push_if_valid(None, p, "Orbit Vaults Folder", false);
            }
        }
    }

    // 3. Native Obsidian registry (read-only): macOS, Linux, Windows
    let mut obsidian_configs: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        obsidian_configs.push(
            home.join("Library")
                .join("Application Support")
                .join("obsidian")
                .join("obsidian.json"),
        );
        obsidian_configs.push(home.join(".config").join("obsidian").join("obsidian.json"));
    }
    if let Some(cfg_dir) = dirs::config_dir() {
        obsidian_configs.push(cfg_dir.join("obsidian").join("obsidian.json"));
    }

    for obs_json in obsidian_configs {
        if let Ok(raw) = fs::read_to_string(&obs_json) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(vaults_obj) = val.get("vaults").and_then(|v| v.as_object()) {
                    for (_id, entry) in vaults_obj {
                        if let Some(p_str) = entry.get("path").and_then(|p| p.as_str()) {
                            push_if_valid(None, PathBuf::from(p_str), "Obsidian Vault", false);
                        }
                    }
                }
            }
        }
    }

    // 4. iCloud Drive Obsidian vaults on macOS
    if let Some(home) = dirs::home_dir() {
        let icloud_obs = home
            .join("Library")
            .join("Mobile Documents")
            .join("iCloud~md~obsidian")
            .join("Documents");
        if let Ok(entries) = fs::read_dir(&icloud_obs) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_dir() && !ent.file_name().to_string_lossy().starts_with('.') {
                    push_if_valid(None, p, "iCloud Obsidian", false);
                }
            }
        }
    }

    // 5. Scan common directories (1 level deep) for `.obsidian/` or `.orbit-kb/` markers
    let mut search_roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        search_roots.push(home.clone());
        search_roots.push(home.join("Documents"));
        search_roots.push(home.join("Desktop"));
        search_roots.push(home.join("Obsidian"));
        search_roots.push(home.join("Notes"));
        search_roots.push(home.join("Developer"));
    }
    if let Some(docs) = dirs::document_dir() {
        search_roots.push(docs);
    }
    for root in search_roots {
        if let Ok(entries) = fs::read_dir(&root) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    if p.join(".orbit-kb").is_dir() {
                        push_if_valid(None, p, "Detected Orbit Vault", false);
                    } else if p.join(".obsidian").is_dir() {
                        push_if_valid(None, p, "Detected Obsidian", false);
                    }
                }
            }
        }
    }

    // 6. Local ./demo-vault if present
    let demo = PathBuf::from("./demo-vault");
    if demo.is_dir() {
        push_if_valid(None, demo, "Sample Vault", false);
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_tmp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("orbit-cfg-test-{}-{}", tag, nanos))
    }

    #[test]
    fn global_appearance_settings_persist_even_when_vault_has_older_defaults() {
        let root = unique_tmp_dir("persist");
        let global_path = root.join("global-config.toml");
        let vault_root = root.join("MyVault");
        fs::create_dir_all(&vault_root).unwrap();

        // Vault has older baseline defaults saved from initial creation
        let baseline = AppConfig::default();
        baseline.save_to_vault(&vault_root).unwrap();

        // User changes theme, border style, icons, compact mode, etc. globally
        let mut custom = AppConfig::default();
        custom.theme = "Tokyo Night".to_string();
        custom.border_style = BorderKind::Double;
        custom.icon_set = IconKind::Nerd;
        custom.compact_mode = true;
        custom.vim_mode = false;
        custom.show_backlinks_panel = false;
        custom.auto_format_tables_on_save = false;
        custom.auto_check_updates = false;
        AppConfig::write_toml_file(&global_path, &custom).unwrap();

        // Relaunching into the vault MUST preserve all saved global preferences!
        let reloaded = AppConfig::load_from_paths(Some(&global_path), &vault_root);
        assert_eq!(reloaded.theme, "Tokyo Night");
        assert_eq!(reloaded.border_style, BorderKind::Double);
        assert_eq!(reloaded.icon_set, IconKind::Nerd);
        assert!(reloaded.compact_mode);
        assert!(!reloaded.vim_mode);
        assert!(!reloaded.show_backlinks_panel);
        assert!(!reloaded.auto_format_tables_on_save);
        assert!(!reloaded.auto_check_updates);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn border_and_icon_kinds_cycle_and_roundtrip_toml() {
        for &b in &BorderKind::ALL {
            assert_eq!(b.next().prev(), b);
            let mut cfg = AppConfig::default();
            cfg.border_style = b;
            let raw = toml::to_string_pretty(&cfg).unwrap();
            let parsed: AppConfig = toml::from_str(&raw).unwrap();
            assert_eq!(parsed.border_style, b);
        }
        for &i in &IconKind::ALL {
            assert_eq!(i.next().prev(), i);
            let mut cfg = AppConfig::default();
            cfg.icon_set = i;
            let raw = toml::to_string_pretty(&cfg).unwrap();
            let parsed: AppConfig = toml::from_str(&raw).unwrap();
            assert_eq!(parsed.icon_set, i);
        }
    }
}

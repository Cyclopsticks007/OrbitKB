use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::theme::{BorderKind, IconKind};

/// Default GitHub repository slug used by `orbit-kb update`.
/// Can be overridden via `ORBIT_UPDATE_REPO` env var or `update_repo` in config.toml.
pub const DEFAULT_UPDATE_REPO: &str = "Cyclopsticks007/OrbitKB";

#[derive(Debug, Clone)]
pub struct VaultChoice {
    pub name: String,
    pub path: PathBuf,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub default_vault: Option<String>,
    pub recent_vaults: Vec<String>,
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
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(&path, body).with_context(|| format!("Failed to write {}", path.display()))?;
        Ok(path)
    }

    pub fn vault_config_path(vault_root: &Path) -> PathBuf {
        vault_root.join(".orbit-kb").join("config.toml")
    }

    pub fn load(vault_root: &Path) -> Self {
        let global_cfg = Self::load_global();
        let vault_cfg = Self::vault_config_path(vault_root);
        if vault_cfg.exists() {
            if let Ok(raw) = fs::read_to_string(&vault_cfg) {
                if let Ok(mut cfg) = toml::from_str::<AppConfig>(&raw) {
                    if cfg.default_vault.is_none() {
                        cfg.default_vault = global_cfg.default_vault.clone();
                    }
                    if cfg.recent_vaults.is_empty() {
                        cfg.recent_vaults = global_cfg.recent_vaults.clone();
                    }
                    if cfg.update_repo.is_none() {
                        cfg.update_repo = global_cfg.update_repo.clone();
                    }
                    cfg.apply_env_overrides();
                    return cfg;
                }
            }
        }
        global_cfg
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

    /// Record a vault path as default & most recent in `~/.config/orbit-kb/config.toml`.
    pub fn record_vault_selection(&mut self, vault_path: &Path) -> Result<PathBuf> {
        let resolved = vault_path
            .canonicalize()
            .unwrap_or_else(|_| vault_path.to_path_buf());
        let resolved_str = resolved.display().to_string();

        self.default_vault = Some(resolved_str.clone());
        self.recent_vaults.retain(|p| p != &resolved_str);
        self.recent_vaults.insert(0, resolved_str.clone());
        self.recent_vaults.truncate(8);

        let mut global = Self::load_global();
        global.default_vault = Some(resolved_str.clone());
        global.recent_vaults = self.recent_vaults.clone();
        global.theme = self.theme.clone();
        global.border_style = self.border_style;
        global.icon_set = self.icon_set;
        global.save_global()
    }

    pub fn save_to_vault(&self, vault_root: &Path) -> Result<PathBuf> {
        let path = Self::vault_config_path(vault_root);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(&path, body).with_context(|| format!("Failed to write {}", path.display()))?;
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

/// Expand leading `~` or `~/` to the user's home directory.
pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim().trim_matches('"').trim_matches('\'');
    if trimmed == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Automatically detect existing Obsidian vaults and recent Orbit vaults (read-only).
pub fn discover_obsidian_vaults() -> Vec<VaultChoice> {
    let mut found: Vec<VaultChoice> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    let mut push_if_valid = |path: PathBuf, source: &str| {
        if !path.is_dir() {
            return;
        }
        let canon = path.canonicalize().unwrap_or(path);
        if seen.insert(canon.clone()) {
            let name = canon
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Vault")
                .to_string();
            found.push(VaultChoice {
                name,
                path: canon,
                source: source.to_string(),
            });
        }
    };

    // 1. Saved default & recent Orbit KB vaults
    let global = AppConfig::load_global();
    if let Some(def) = global.default_vault {
        push_if_valid(expand_tilde(&def), "Default Vault");
    }
    for recent in global.recent_vaults {
        push_if_valid(expand_tilde(&recent), "Recent Vault");
    }

    // 2. Native Obsidian registry (read-only): macOS & Linux standard paths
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
                            push_if_valid(PathBuf::from(p_str), "Obsidian Vault");
                        }
                    }
                }
            }
        }
    }

    // 3. Scan common directories (1 level deep) for `.obsidian/` marker folders
    let mut search_roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        search_roots.push(home.clone());
        search_roots.push(home.join("Documents"));
        search_roots.push(home.join("Obsidian"));
        search_roots.push(home.join("Notes"));
    }
    if let Some(docs) = dirs::document_dir() {
        search_roots.push(docs);
    }
    for root in search_roots {
        if let Ok(entries) = fs::read_dir(&root) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_dir() && p.join(".obsidian").is_dir() {
                    push_if_valid(p, "Detected .obsidian");
                }
            }
        }
    }

    // 4. Local ./demo-vault if present
    let demo = PathBuf::from("./demo-vault");
    if demo.is_dir() {
        push_if_valid(demo, "Sample Vault");
    }

    found
}

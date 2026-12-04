use anyhow::{Context, Result, anyhow};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::AppConfig;
use crate::update::CURRENT_VERSION;

#[derive(Debug, Clone)]
pub struct InstallReport {
    pub binary_path: PathBuf,
    pub alias_path: PathBuf,
    pub updated_profiles: Vec<PathBuf>,
    pub app_launcher_path: Option<PathBuf>,
    pub path_already_configured: bool,
}

#[derive(Debug, Clone)]
pub struct LauncherStatus {
    pub version: String,
    pub current_exe: Option<PathBuf>,
    pub installed_binary: PathBuf,
    pub binary_installed: bool,
    pub short_alias_installed: bool,
    pub on_path: bool,
    pub app_launcher_path: Option<PathBuf>,
    pub app_launcher_installed: bool,
    pub default_vault: Option<String>,
    pub remote_enabled: bool,
    pub update_repo: String,
}

pub fn binary_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "orbit-kb.exe"
    } else {
        "orbit-kb"
    }
}

pub fn alias_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "orbit.cmd"
    } else {
        "orbit"
    }
}

pub fn install_dir() -> Result<PathBuf> {
    if let Ok(override_dir) = std::env::var("ORBIT_INSTALL_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let base = dirs::data_local_dir()
            .or_else(dirs::home_dir)
            .ok_or_else(|| anyhow!("Could not determine LocalAppData directory"))?;
        Ok(base.join("OrbitKB").join("bin"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not determine home directory"))?;
        Ok(home.join(".local").join("bin"))
    }
}

pub fn macos_app_bundle_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("Applications").join("Orbit KB.app"))
}

pub fn linux_desktop_entry_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| {
        h.join(".local")
            .join("share")
            .join("applications")
            .join("orbit-kb.desktop")
    })
}

pub fn windows_start_menu_shortcut_path() -> Option<PathBuf> {
    dirs::config_dir().map(|appdata| {
        appdata
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Orbit KB.lnk")
    })
}

pub fn is_dir_on_path(dir: &Path) -> bool {
    let Ok(path_var) = std::env::var("PATH") else {
        return false;
    };
    let target_canon = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    std::env::split_paths(&path_var).any(|p| {
        p == dir || p.canonicalize().map(|c| c == target_canon).unwrap_or(false)
    })
}

/// Install `orbit-kb` and short alias `orbit` into the OS bin folder, wire user PATH,
/// and create a native macOS `Orbit KB.app`, Linux `.desktop`, or Windows Start Menu shortcut.
pub fn install_self(skip_binary_copy: bool) -> Result<InstallReport> {
    let dir = install_dir()?;
    fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create install directory {}", dir.display()))?;

    let target_bin = dir.join(binary_filename());
    let alias_path = dir.join(alias_filename());

    if !skip_binary_copy {
        let current_exe =
            std::env::current_exe().context("Could not determine current executable path")?;
        let cur_canon = current_exe.canonicalize().unwrap_or(current_exe.clone());
        let dst_canon = target_bin.canonicalize().unwrap_or(target_bin.clone());

        if cur_canon != dst_canon {
            let tmp_path = dir.join(".orbit-kb.install.tmp");
            fs::copy(&current_exe, &tmp_path).with_context(|| {
                format!(
                    "Failed to copy {} to {}",
                    current_exe.display(),
                    tmp_path.display()
                )
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755))?;
            }
            if target_bin.exists() {
                let _ = fs::remove_file(&target_bin);
            }
            fs::rename(&tmp_path, &target_bin).with_context(|| {
                format!("Failed to install binary at {}", target_bin.display())
            })?;
        }
    }

    // Create short `orbit` command (`orbit` symlink on Unix, `orbit.cmd` wrapper on Windows)
    #[cfg(unix)]
    {
        if alias_path.exists() || alias_path.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&alias_path);
        }
        std::os::unix::fs::symlink(&target_bin, &alias_path).with_context(|| {
            format!(
                "Failed to create `orbit` alias at {}",
                alias_path.display()
            )
        })?;
    }
    #[cfg(target_os = "windows")]
    {
        let cmd_body = format!("@echo off\r\n\"{}\" %*\r\n", target_bin.display());
        fs::write(&alias_path, cmd_body).with_context(|| {
            format!(
                "Failed to create `orbit.cmd` shim at {}",
                alias_path.display()
            )
        })?;
    }

    // Ensure install directory is exported in user's shell PATH (or Windows User Environment)
    let path_already_configured = is_dir_on_path(&dir);
    let updated_profiles = ensure_user_path_configured(&dir)?;

    // Install native OS desktop / Spotlight / Start Menu launcher
    let app_launcher_path = install_os_app_launcher(&target_bin)?;

    Ok(InstallReport {
        binary_path: target_bin,
        alias_path,
        updated_profiles,
        app_launcher_path,
        path_already_configured,
    })
}

/// Remove installed `orbit-kb` binary, `orbit` alias, and OS app launcher (never touches vaults!).
pub fn uninstall_self() -> Result<Vec<String>> {
    let mut removed = Vec::new();
    let dir = install_dir()?;
    let bin = dir.join(binary_filename());
    let alias = dir.join(alias_filename());

    if alias.exists() || alias.symlink_metadata().is_ok() {
        fs::remove_file(&alias)?;
        removed.push(format!("Removed alias {}", alias.display()));
    }
    if bin.exists() {
        fs::remove_file(&bin)?;
        removed.push(format!("Removed binary {}", bin.display()));
    }

    #[cfg(target_os = "macos")]
    if let Some(app_path) = macos_app_bundle_path() {
        if app_path.exists() {
            fs::remove_dir_all(&app_path)?;
            removed.push(format!("Removed macOS launcher {}", app_path.display()));
        }
    }

    #[cfg(target_os = "linux")]
    if let Some(desktop_path) = linux_desktop_entry_path() {
        if desktop_path.exists() {
            fs::remove_file(&desktop_path)?;
            removed.push(format!(
                "Removed desktop launcher {}",
                desktop_path.display()
            ));
        }
    }

    #[cfg(target_os = "windows")]
    if let Some(lnk) = windows_start_menu_shortcut_path() {
        if lnk.exists() {
            fs::remove_file(&lnk)?;
            removed.push(format!("Removed Start Menu shortcut {}", lnk.display()));
        }
    }

    Ok(removed)
}

pub fn check_install_status() -> LauncherStatus {
    let dir = install_dir().unwrap_or_else(|_| PathBuf::from(".local/bin"));
    let installed_binary = dir.join(binary_filename());
    let alias = dir.join(alias_filename());
    let current_exe = std::env::current_exe().ok();

    #[cfg(target_os = "macos")]
    let app_launcher_path = macos_app_bundle_path();
    #[cfg(target_os = "linux")]
    let app_launcher_path = linux_desktop_entry_path();
    #[cfg(target_os = "windows")]
    let app_launcher_path = windows_start_menu_shortcut_path();
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let app_launcher_path: Option<PathBuf> = None;

    let app_launcher_installed = app_launcher_path
        .as_ref()
        .map(|p| p.exists())
        .unwrap_or(false);

    let global_cfg = AppConfig::load_global();

    LauncherStatus {
        version: CURRENT_VERSION.to_string(),
        current_exe,
        binary_installed: installed_binary.exists(),
        installed_binary,
        short_alias_installed: alias.exists() || alias.symlink_metadata().is_ok(),
        on_path: is_dir_on_path(&dir),
        app_launcher_path,
        app_launcher_installed,
        default_vault: global_cfg.default_vault.clone(),
        remote_enabled: global_cfg.server.enabled,
        update_repo: global_cfg.effective_update_repo(),
    }
}

pub fn print_doctor_report() {
    let st = check_install_status();
    let ok = |b: bool| if b { "✓" } else { "✗" };

    println!(
        "◎ Orbit KB Doctor — v{} ({}-{})",
        st.version,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("────────────────────────────────────────────────────────");
    if let Some(cur) = &st.current_exe {
        println!("  Running binary:   {}", cur.display());
    }
    println!(
        "  {} Installed bin:  {}",
        ok(st.binary_installed),
        st.installed_binary.display()
    );
    println!(
        "  {} `orbit` alias:  {}",
        ok(st.short_alias_installed),
        if st.short_alias_installed {
            "ready (`orbit` works from any terminal)"
        } else {
            "not installed (run `orbit-kb install`)"
        }
    );
    println!(
        "  {} PATH configured: {}",
        ok(st.on_path),
        if st.on_path {
            "install directory is on PATH"
        } else if cfg!(target_os = "windows") {
            "open a new Terminal / PowerShell window to pick up PATH"
        } else {
            "restart your terminal or run: source ~/.zshrc"
        }
    );
    if let Some(app_path) = &st.app_launcher_path {
        println!(
            "  {} App Launcher:   {} ({})",
            ok(st.app_launcher_installed),
            app_path.display(),
            if st.app_launcher_installed {
                "OS Launcher ready"
            } else {
                "run `orbit-kb install` to create"
            }
        );
    }
    println!(
        "  Default vault:    {}",
        st.default_vault
            .as_deref()
            .unwrap_or("(not set — will open Vault Picker on launch)")
    );
    println!(
        "  SSH / Remote:     {}",
        if st.remote_enabled {
            "Enabled"
        } else {
            "Off (local-only default)"
        }
    );
    println!("  Update source:    https://github.com/{}", st.update_repo);
    println!("────────────────────────────────────────────────────────");
    println!("Quick commands: `orbit`, `orbit vault`, `orbit daily`, `orbit update`, `orbit install`");
}

fn ensure_user_path_configured(dir: &Path) -> Result<Vec<PathBuf>> {
    #[cfg(target_os = "windows")]
    {
        let dir_str = dir.display().to_string();
        let ps = format!(
            "$d = '{}'; $p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
             if (-not $p) {{ $p = '' }}; \
             $parts = $p -split ';' | Where-Object {{ $_ -ne '' }}; \
             if ($parts -notcontains $d) {{ \
               $newPath = ($parts + $d) -join ';'; \
               [Environment]::SetEnvironmentVariable('Path', $newPath, 'User') \
             }}",
            dir_str.replace('\'', "''")
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .status();
        return Ok(vec![PathBuf::from("HKCU\\Environment\\Path")]);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let Some(home) = dirs::home_dir() else {
            return Ok(Vec::new());
        };
        let dir_str = dir.display().to_string();
        let export_line = if dir == home.join(".local").join("bin") {
            "export PATH=\"$HOME/.local/bin:$PATH\"".to_string()
        } else {
            format!("export PATH=\"{}:$PATH\"", dir_str)
        };

        let mut updated = Vec::new();
        let posix_candidates = [
            home.join(".zshrc"),
            home.join(".bashrc"),
            home.join(".bash_profile"),
        ];

        let mut any_posix_exists = false;
        for profile in &posix_candidates {
            if profile.exists() {
                any_posix_exists = true;
                if append_path_if_missing(profile, &export_line, &dir_str)? {
                    updated.push(profile.clone());
                }
            }
        }

        if !any_posix_exists {
            let default_profile = if cfg!(target_os = "macos") {
                home.join(".zshrc")
            } else {
                home.join(".bashrc")
            };
            if append_path_if_missing(&default_profile, &export_line, &dir_str)? {
                updated.push(default_profile);
            }
        }

        let fish_cfg = home.join(".config").join("fish").join("config.fish");
        if fish_cfg.exists() {
            let fish_line = format!("fish_add_path {}", dir_str);
            if append_path_if_missing(&fish_cfg, &fish_line, &dir_str)? {
                updated.push(fish_cfg);
            }
        }

        Ok(updated)
    }
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn append_path_if_missing(profile: &Path, line: &str, dir_str: &str) -> Result<bool> {
    let existing = fs::read_to_string(profile).unwrap_or_default();
    if existing.contains(line) || existing.contains(".local/bin") || existing.contains(dir_str) {
        return Ok(false);
    }

    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str("\n# Added by Orbit KB\n");
    content.push_str(line);
    content.push('\n');
    fs::write(profile, content)
        .with_context(|| format!("Failed to update shell profile {}", profile.display()))?;
    Ok(true)
}

fn install_os_app_launcher(binary_path: &Path) -> Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        let Some(app_dir) = macos_app_bundle_path() else {
            return Ok(None);
        };
        let contents = app_dir.join("Contents");
        let macos_dir = contents.join("MacOS");
        fs::create_dir_all(&macos_dir)?;

        let info_plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Orbit KB</string>
  <key>CFBundleDisplayName</key>
  <string>Orbit KB</string>
  <key>CFBundleIdentifier</key>
  <string>com.orbitkb.launcher</string>
  <key>CFBundleVersion</key>
  <string>{ver}</string>
  <key>CFBundleShortVersionString</key>
  <string>{ver}</string>
  <key>CFBundleExecutable</key>
  <string>launch</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
</dict>
</plist>
"#,
            ver = CURRENT_VERSION
        );
        fs::write(contents.join("Info.plist"), info_plist)?;

        let bin_display = binary_path.display().to_string().replace('"', "\\\"");
        let launch_script = format!(
            r#"#!/usr/bin/env sh
BIN="{bin}"
if [ ! -x "$BIN" ]; then
  BIN="$HOME/.local/bin/orbit-kb"
fi
if [ ! -x "$BIN" ]; then
  BIN="$HOME/.cargo/bin/orbit-kb"
fi
osascript -e 'tell application "Terminal"' \
          -e 'activate' \
          -e "do script \"'$BIN'\"" \
          -e 'end tell'
"#,
            bin = bin_display
        );
        let launcher_exe = macos_dir.join("launch");
        fs::write(&launcher_exe, launch_script)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&launcher_exe, fs::Permissions::from_mode(0o755))?;
        }

        return Ok(Some(app_dir));
    }

    #[cfg(target_os = "linux")]
    {
        let Some(desktop_path) = linux_desktop_entry_path() else {
            return Ok(None);
        };
        if let Some(parent) = desktop_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let desktop_entry = format!(
            "[Desktop Entry]\nType=Application\nName=Orbit KB\nComment=Terminal-native Second Brain & Obsidian vault companion\nExec={}\nTerminal=true\nCategories=Utility;Office;TextEditor;\n",
            binary_path.display()
        );
        fs::write(&desktop_path, desktop_entry)?;
        return Ok(Some(desktop_path));
    }

    #[cfg(target_os = "windows")]
    {
        let Some(lnk_path) = windows_start_menu_shortcut_path() else {
            return Ok(None);
        };
        if let Some(parent) = lnk_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let ps = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             $sc = $ws.CreateShortcut('{}'); \
             $sc.TargetPath = '{}'; \
             $sc.WorkingDirectory = $env:USERPROFILE; \
             $sc.Description = 'Orbit Knowledge Base — Terminal Second Brain'; \
             $sc.Save()",
            lnk_path.display().to_string().replace('\'', "''"),
            binary_path.display().to_string().replace('\'', "''")
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .status();
        return Ok(Some(lnk_path));
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = binary_path;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_path_is_idempotent() {
        let tmp = std::env::temp_dir().join(format!("orbit_zshrc_test_{}", std::process::id()));
        let _ = fs::remove_file(&tmp);

        let line = "export PATH=\"$HOME/.local/bin:$PATH\"";
        assert!(append_path_if_missing(&tmp, line, "/tmp/.local/bin").unwrap());
        assert!(!append_path_if_missing(&tmp, line, "/tmp/.local/bin").unwrap());

        let content = fs::read_to_string(&tmp).unwrap();
        assert_eq!(content.matches(".local/bin").count(), 1);
        let _ = fs::remove_file(&tmp);
    }
}

use anyhow::Result;
use clap::{Parser, Subcommand};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::{CrosstermBackend, TestBackend};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tokio::sync::mpsc;

use orbit_kb::app::{ActiveTab, App, sanitize_vault_folder_name};
use orbit_kb::config::{AppConfig, discover_obsidian_vaults, expand_tilde};
use orbit_kb::launcher::{install_self, print_doctor_report, uninstall_self};
use orbit_kb::markdown::tables::format_markdown_tables;
use orbit_kb::mindmap::MindMapSubMode;
use orbit_kb::seed::{
    VaultTemplate, create_orbit_vault, import_vault_into_orbit, seed_sample_vault,
};
use orbit_kb::theme::Theme;
use orbit_kb::transfer::{TransferRegistry, spawn_transfer_server};
use orbit_kb::ui;
use orbit_kb::update::{UpdateStatus, cleanup_old_update_backup, run_self_update};
use orbit_kb::vault::VaultIndex;

#[derive(Parser, Debug)]
#[command(
    name = "orbit-kb",
    version,
    about = "Orbit Knowledge Base — Fast terminal-native Second Brain & Obsidian vault companion"
)]
struct Cli {
    /// Path to your Obsidian / Markdown vault folder (opens interactive Vault Picker on first run if omitted)
    #[arg(value_name = "VAULT_PATH")]
    vault: Option<PathBuf>,

    /// Enable the optional SSH & HTTP File Transfer server on startup (off by default)
    #[arg(long)]
    remote: bool,

    /// Set Cloudflare Tunnel / public base URL for optional remote file links (implies --remote)
    #[arg(long)]
    public_url: Option<String>,

    /// Bind address for the optional HTTP file transfer server (default: 127.0.0.1:7878, implies --remote)
    #[arg(long)]
    bind: Option<String>,

    /// Force-disable the optional HTTP file transfer server even if enabled in vault config
    #[arg(long)]
    no_server: bool,

    /// Override starting Orbit theme name
    #[arg(long)]
    theme: Option<String>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Install `orbit` & `orbit-kb` into PATH and create macOS Spotlight / Dock launcher (`Orbit KB.app`)
    Install {
        /// Skip copying the binary (used when install.sh already placed it in ~/.local/bin)
        #[arg(long, hide = true)]
        skip_binary_copy: bool,
    },
    /// Remove installed `orbit-kb` binary, `orbit` alias, and app launcher (never touches your vaults)
    Uninstall,
    /// Check installation, PATH, Spotlight launcher and update source, then test that every
    /// file in the vault can be opened, typed in and saved (exit code 1 if any can't)
    Doctor {
        /// Vault folder to check (defaults to your default vault)
        path: Option<PathBuf>,
    },
    /// Open a specific vault folder (same as `orbit <VAULT_PATH>`)
    Open {
        /// Path to your Obsidian / Markdown vault folder
        path: PathBuf,
    },
    /// Launch the interactive Onboarding & Vault Hub (create, link, import, or switch vaults)
    #[command(visible_alias = "vault")]
    Setup,
    /// List all vaults in your Orbit Library and auto-detected Obsidian / local vaults
    Vaults,
    /// Create a brand-new standalone Orbit KB vault independent of Obsidian
    New {
        /// Name for the new vault (e.g. "Personal Brain", "Work Notes")
        name: String,
        /// Parent directory (defaults to ~/Orbit Vaults)
        #[arg(long)]
        path: Option<PathBuf>,
        /// Starter template: clean, blank, or demo
        #[arg(long, default_value = "clean")]
        template: String,
        /// Create & register the vault without launching the TUI immediately
        #[arg(long)]
        no_open: bool,
    },
    /// Add an existing folder or Obsidian vault from any location (link in-place or --import into Orbit)
    Add {
        /// Path to the existing folder or Obsidian vault
        path: PathBuf,
        /// Custom display name in Orbit's Vault Library
        #[arg(long)]
        name: Option<String>,
        /// Copy the vault into ~/Orbit Vaults instead of linking in-place
        #[arg(long)]
        import: bool,
        /// When using --import, also copy the .obsidian/ settings folder
        #[arg(long)]
        keep_obsidian: bool,
        /// Register/import the vault without launching the TUI immediately
        #[arg(long)]
        no_open: bool,
    },
    /// Set the default vault folder used whenever you run `orbit` / `orbit-kb` with no path
    SetVault {
        /// Path to your Obsidian / Second Brain vault directory
        path: PathBuf,
    },
    /// Jump straight into today's Daily Note inside Orbit KB
    Daily {
        /// Optional vault path (defaults to configured vault)
        path: Option<PathBuf>,
    },
    /// Launch Orbit KB with the optional SSH & HTTP Remote Transfer hub enabled
    Remote {
        /// Optional vault path (defaults to configured vault)
        path: Option<PathBuf>,
    },
    /// Seed a sample Second Brain vault (notes, tables, wikilinks, .base, .canvas, CSV, PNG)
    Init {
        #[arg(default_value = "./demo-vault")]
        path: PathBuf,
    },
    /// Check for and install the latest Orbit KB release from GitHub (SHA-256 verified)
    #[command(visible_alias = "up")]
    Update {
        /// Only check if a newer release is available without modifying the binary
        #[arg(long)]
        check: bool,
        /// Override the GitHub repository slug (e.g. Cyclopsticks007/OrbitKB)
        #[arg(long)]
        repo: Option<String>,
    },
    /// Quick check if a newer Orbit KB release is available on GitHub
    Check {
        /// Override the GitHub repository slug
        #[arg(long)]
        repo: Option<String>,
    },
    /// Scan all Markdown files in a vault and auto-format every Markdown table cleanly
    FormatTables {
        /// Vault directory (defaults to configured default vault)
        path: Option<PathBuf>,
    },
    /// List all built-in Orbit color themes
    Themes,
    /// Display all keyboard shortcuts and colon commands
    Keys,
    /// Render a headless snapshot of any TUI view to stdout
    Snapshot {
        /// Vault directory (defaults to configured default vault)
        path: Option<PathBuf>,
        #[arg(long, default_value = "vault")]
        tab: String,
        #[arg(long, default_value_t = 120)]
        width: u16,
        #[arg(long, default_value_t = 36)]
        height: u16,
        /// Note to open first (vault-relative path), e.g. "Projects/Plan.md"
        #[arg(long)]
        note: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    // Clean up any leftover `.orbit-kb.old.exe` / `.bak` from a prior in-place update
    cleanup_old_update_backup();

    let cli = Cli::parse();
    let mut force_vault_picker = false;
    let mut open_daily_on_start = false;
    let mut force_remote = cli.remote;
    let mut explicit_vault = cli.vault;

    match cli.command {
        Some(Commands::Install { skip_binary_copy }) => {
            let report = install_self(skip_binary_copy)?;
            println!("◎ Orbit KB Launcher Installed!");
            println!("  ✓ Binary:    {}", report.binary_path.display());
            println!("  ✓ Command:   {} (short alias: `orbit`)", report.alias_path.display());
            if let Some(app_path) = &report.app_launcher_path {
                println!(
                    "  ✓ Launcher:  {} (search \"Orbit KB\" in Spotlight or Applications!)",
                    app_path.display()
                );
            }
            if !report.updated_profiles.is_empty() {
                for p in &report.updated_profiles {
                    println!("  ✓ Updated:   {}", p.display());
                }
            }
            if !report.path_already_configured {
                println!("\nRun once to activate in this terminal (new terminals work automatically):");
                println!("  source ~/.zshrc");
            }
            println!("\nQuick commands ready:");
            println!("  orbit                 Launch Orbit KB (opens Onboarding & Vault Hub on first run)");
            println!("  orbit vault           Open Vault Hub (switch, create, add, or import vaults)");
            println!("  orbit new \"My Vault\"  Create a new standalone Orbit vault (no Obsidian needed)");
            println!("  orbit add <PATH>      Link an existing folder (add --import to bring into Orbit)");
            println!("  orbit vaults          List your Orbit Library & detected vaults");
            println!("  orbit daily           Jump straight to today's Daily Note");
            println!("  orbit update          Check & install updates from GitHub");
            println!("  orbit doctor          Verify install & launcher health");
            return Ok(());
        }
        Some(Commands::Uninstall) => {
            let removed = uninstall_self()?;
            if removed.is_empty() {
                println!("◎ Orbit KB was not installed in ~/.local/bin.");
            } else {
                println!("◎ Orbit KB uninstalled cleanly (your vaults and notes were NOT touched):");
                for item in removed {
                    println!("  ✓ {}", item);
                }
            }
            return Ok(());
        }
        Some(Commands::Doctor { path }) => {
            print_doctor_report();
            if print_editing_check(path)? {
                std::process::exit(1);
            }
            return Ok(());
        }
        Some(Commands::Open { path }) => {
            explicit_vault = Some(path);
        }
        Some(Commands::Setup) => {
            force_vault_picker = true;
        }
        Some(Commands::Vaults) => {
            let discovered = discover_obsidian_vaults();
            let global = AppConfig::load_global();
            println!("◎ Orbit KB Vault Library");
            println!("  Managed folder: {}\n", global.effective_vaults_home().display());
            if discovered.is_empty() {
                println!("  No vaults registered or detected yet.");
                println!("  Create one:  orbit new \"My Vault\"");
                println!("  Add folder:  orbit add ~/Documents/MyNotes");
                println!("  Import copy: orbit add ~/Documents/ObsidianVault --import");
            } else {
                for (idx, v) in discovered.iter().enumerate() {
                    let count = match v.note_count {
                        Some(n) if n >= 500 => " (500+ notes)".to_string(),
                        Some(1) => " (1 note)".to_string(),
                        Some(n) => format!(" ({} notes)", n),
                        None => String::new(),
                    };
                    println!("  {}. {} [{}]{}", idx + 1, v.name, v.source, count);
                    println!("     {}", v.path.display());
                }
            }
            return Ok(());
        }
        Some(Commands::New {
            name,
            path,
            template,
            no_open,
        }) => {
            let mut global_cfg = AppConfig::load_global();
            let parent = path
                .map(|p| expand_tilde(&p.to_string_lossy()))
                .unwrap_or_else(|| global_cfg.effective_vaults_home());
            let folder = sanitize_vault_folder_name(&name);
            let dest = parent.join(&folder);
            let tpl = VaultTemplate::parse_loose(&template);
            create_orbit_vault(&dest, &name, tpl)?;
            global_cfg.register_vault(Some(&name), &dest, "orbit", true)?;
            println!(
                "◎ Created standalone {} Orbit vault '{}' at:",
                tpl.label(),
                name
            );
            println!("  {}", dest.display());
            if no_open {
                println!("  Launch anytime with: orbit");
                return Ok(());
            }
            explicit_vault = Some(dest);
        }
        Some(Commands::Add {
            path,
            name,
            import,
            keep_obsidian,
            no_open,
        }) => {
            let src = expand_tilde(&path.to_string_lossy());
            if !src.is_dir() {
                anyhow::bail!("Folder not found: {}", src.display());
            }
            let mut global_cfg = AppConfig::load_global();
            let display_name = name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    src.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Orbit Vault")
                        .to_string()
                });
            let target_path = if import {
                let dest = global_cfg
                    .effective_vaults_home()
                    .join(sanitize_vault_folder_name(&display_name));
                let stats = import_vault_into_orbit(&src, &dest, keep_obsidian)?;
                global_cfg.register_vault(Some(&display_name), &dest, "imported", true)?;
                println!(
                    "◎ Brought '{}' into Orbit ({} notes, {} files copied):",
                    display_name, stats.notes_copied, stats.files_copied
                );
                println!("  {}", dest.display());
                dest
            } else {
                let kind = if src.join(".obsidian").is_dir() {
                    "obsidian"
                } else {
                    "linked"
                };
                global_cfg.register_vault(Some(&display_name), &src, kind, true)?;
                println!("◎ Added '{}' to Orbit Library (linked in-place):", display_name);
                println!("  {}", src.display());
                src
            };
            if no_open {
                println!("  Launch anytime with: orbit");
                return Ok(());
            }
            explicit_vault = Some(target_path);
        }
        Some(Commands::Daily { path }) => {
            if path.is_some() {
                explicit_vault = path;
            }
            open_daily_on_start = true;
        }
        Some(Commands::Remote { path }) => {
            if path.is_some() {
                explicit_vault = path;
            }
            force_remote = true;
        }
        Some(Commands::SetVault { path }) => {
            let expanded = expand_tilde(&path.to_string_lossy());
            let resolved = if expanded.exists() {
                expanded.canonicalize().unwrap_or(expanded)
            } else {
                expanded
            };
            let mut global_cfg = AppConfig::load_global();
            let saved_path = global_cfg.record_vault_selection(&resolved)?;
            println!(
                "◎ Default Orbit KB vault set to: {}",
                resolved.display()
            );
            println!("  Saved in: {}", saved_path.display());
            println!("  Now simply run `orbit` (or `orbit-kb`) from anywhere!");
            return Ok(());
        }
        Some(Commands::Init { path }) => {
            let expanded = expand_tilde(&path.to_string_lossy());
            seed_sample_vault(&expanded)?;
            println!(
                "◎ Initialized sample Orbit Second Brain vault at {}",
                expanded.display()
            );
            println!("  Launch with: orbit \"{}\"", expanded.display());
            return Ok(());
        }
        Some(Commands::Update { check, repo }) => {
            let global_cfg = AppConfig::load_global();
            let target_repo = repo.unwrap_or_else(|| global_cfg.effective_update_repo());
            run_self_update(&target_repo, check).await?;
            return Ok(());
        }
        Some(Commands::Check { repo }) => {
            let global_cfg = AppConfig::load_global();
            let target_repo = repo.unwrap_or_else(|| global_cfg.effective_update_repo());
            run_self_update(&target_repo, true).await?;
            return Ok(());
        }
        Some(Commands::FormatTables { path }) => {
            let (target, _) = resolve_vault_with_first_run(path)?;
            let vault = VaultIndex::scan(&target)?;
            let mut files_updated = 0usize;
            let mut tables_formatted = 0usize;
            for (rel, note) in &vault.notes {
                let (formatted, count) = format_markdown_tables(&note.raw_content);
                if count > 0 && formatted != note.raw_content {
                    std::fs::write(vault.root.join(rel), formatted)?;
                    files_updated += 1;
                    tables_formatted += count;
                    println!("  ✓ {} ({} table(s))", rel, count);
                }
            }
            println!(
                "◎ Done: formatted {} table(s) across {} Markdown file(s).",
                tables_formatted, files_updated
            );
            return Ok(());
        }
        Some(Commands::Themes) => {
            println!("◎ Built-in Orbit KB Themes:");
            for (idx, t) in Theme::built_in().iter().enumerate() {
                println!("  {:>2}. {}", idx + 1, t.name);
            }
            return Ok(());
        }
        Some(Commands::Keys) => {
            print_keymap_reference();
            return Ok(());
        }
        Some(Commands::Snapshot {
            path,
            tab,
            width,
            height,
            note,
        }) => {
            let (target, _) = resolve_vault_with_first_run(path)?;
            run_headless_snapshot(&target, &tab, width, height, note.as_deref())?;
            return Ok(());
        }
        None => {}
    }

    let (vault_path, needs_first_run_picker) = resolve_vault_with_first_run(explicit_vault)?;
    let mut config = AppConfig::load(&vault_path);

    // Optional SSH / Remote server: OFF by default unless explicitly enabled in config or via CLI flags
    if force_remote {
        config.server.enabled = true;
    }
    if let Some(url) = cli.public_url {
        config.server.public_url = Some(url.trim_end_matches('/').to_string());
        config.server.enabled = true;
    }
    if let Some(bind) = cli.bind {
        config.server.bind_addr = bind;
        config.server.enabled = true;
    }
    if cli.no_server {
        config.server.enabled = false;
    }
    if let Some(th) = cli.theme {
        config.theme = th;
    }

    let vault = VaultIndex::scan(&vault_path)?;
    let (tx, rx) = mpsc::unbounded_channel();
    let transfer_reg = TransferRegistry::new(
        vault.root.clone(),
        config.attachments_folder.clone(),
        tx,
    );

    if config.server.enabled {
        spawn_transfer_server(transfer_reg.clone(), config.server.bind_addr.clone());
    }

    let mut app = App::new(vault, config, transfer_reg, rx);
    if open_daily_on_start && !needs_first_run_picker {
        if let Ok(rel) = app
            .vault
            .open_or_create_daily_note(&app.config.daily_notes_folder)
        {
            app.open_file_and_switch_tab(&rel, false);
            app.status_msg = format!("Opened today's daily note: {}", rel);
        }
    }
    if force_remote && !needs_first_run_picker {
        app.tab = ActiveTab::Transfers;
    }
    if force_vault_picker || needs_first_run_picker {
        app.open_vault_picker(needs_first_run_picker);
    }
    // Check GitHub Releases asynchronously on launch (0ms startup delay; opens Update Dialog if newer)
    app.spawn_startup_update_check();
    run_tui(&mut app).await
}

/// Resolve the vault to open and report whether this is a clean first-run that should open the Vault Picker.
fn resolve_vault_with_first_run(explicit: Option<PathBuf>) -> Result<(PathBuf, bool)> {
    if let Some(p) = explicit {
        let expanded = expand_tilde(&p.to_string_lossy());
        if !expanded.exists() {
            std::fs::create_dir_all(&expanded)?;
        }
        return Ok((expanded, false));
    }
    if let Ok(env_vault) = std::env::var("ORBIT_VAULT") {
        let trimmed = env_vault.trim();
        if !trimmed.is_empty() {
            let p = expand_tilde(trimmed);
            if p.exists() {
                return Ok((p, false));
            }
        }
    }
    let global_cfg = AppConfig::load_global();
    if let Some(default_v) = global_cfg.default_vault {
        let trimmed = default_v.trim();
        if !trimmed.is_empty() {
            let p = expand_tilde(trimmed);
            if p.exists() {
                return Ok((p, false));
            }
        }
    }

    // No explicit or saved vault yet: open clean first-run Onboarding & Vault Hub!
    // Use demo-vault if present in CWD, otherwise a tiny empty staging directory so we never scan $HOME.
    let demo = PathBuf::from("./demo-vault");
    if demo.exists() {
        return Ok((demo, true));
    }
    Ok((AppConfig::onboarding_staging_dir(), true))
}

async fn run_tui(app: &mut App) -> Result<()> {
    // Ensure terminal raw mode & alternate screen are ALWAYS restored even on panic
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        original_hook(panic_info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    while !app.should_quit {
        app.drain_transfer_events();

        // Run in-app self-update cleanly by suspending TUI, running verified update, and resuming!
        if app.pending_self_update {
            app.pending_self_update = false;
            disable_raw_mode()?;
            execute!(
                terminal.backend_mut(),
                LeaveAlternateScreen,
                DisableMouseCapture
            )?;
            terminal.show_cursor()?;

            let repo = app.config.effective_update_repo();
            println!();
            let outcome = run_self_update(&repo, false).await;
            match &outcome {
                Ok(()) => {
                    println!("\nPress Enter to return to Orbit KB (restart `orbit` to run the new version)...");
                }
                Err(e) => {
                    eprintln!("\nUpdate error: {}", e);
                    println!("Press Enter to return to Orbit KB...");
                }
            }
            let _ = io::stdout().flush();
            let mut pause = String::new();
            let _ = io::stdin().read_line(&mut pause);

            enable_raw_mode()?;
            execute!(
                terminal.backend_mut(),
                EnterAlternateScreen,
                EnableMouseCapture
            )?;
            terminal.clear()?;
            match outcome {
                Ok(()) => {
                    app.update_status = UpdateStatus::Idle;
                    app.status_msg =
                        "✓ Update check/install complete — restart `orbit` if a new version was installed."
                            .to_string();
                }
                Err(e) => {
                    app.update_status = UpdateStatus::Error(e.to_string());
                    app.status_msg = format!("Update failed: {}", e);
                }
            }
        }

        // Launch external $EDITOR (`nvim`/`vim`/`nano`) if requested, cleanly suspending TUI
        if let Some((abs_path, line_num)) = app.pending_external_editor.take() {
            disable_raw_mode()?;
            execute!(
                terminal.backend_mut(),
                LeaveAlternateScreen,
                DisableMouseCapture
            )?;
            terminal.show_cursor()?;

            launch_external_editor(&abs_path, line_num);

            enable_raw_mode()?;
            execute!(
                terminal.backend_mut(),
                EnterAlternateScreen,
                EnableMouseCapture
            )?;
            terminal.clear()?;
            let _ = app.vault.rescan();
            if let Some(cur) = app.active_file.clone() {
                app.load_file(&cur, false);
            }
            app.refresh_todos_state();
            app.refresh_bases_state();
            app.refresh_canvas_state();
            app.status_msg = format!("Returned from external $EDITOR ({})", abs_path.display());
        }

        terminal.draw(|f| ui::draw(f, app))?;
        app.after_draw();

        if event::poll(Duration::from_millis(50))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    app.handle_key(key);
                }
                Event::Mouse(mouse) => {
                    let size = terminal.size()?;
                    app.handle_mouse(mouse, size.width, size.height);
                }
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

fn launch_external_editor(path: &Path, line: usize) {
    let default_editor = if cfg!(target_os = "windows") {
        "notepad"
    } else {
        "vim"
    };
    let editor = std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| default_editor.to_string());

    let mut cmd = Command::new(&editor);
    if editor.contains("vim") || editor.contains("nvim") || editor.contains("nano") {
        cmd.arg(format!("+{}", line.max(1)));
    }
    let _ = cmd.arg(path).status();
}

/// `orbit-kb doctor`: the in-app `:doctor` editing check, printed. Returns true when a file
/// can't be opened, typed in or saved.
fn print_editing_check(explicit: Option<PathBuf>) -> Result<bool> {
    use orbit_kb::vault::editability::Severity;
    let root = match explicit {
        Some(p) => {
            let p = expand_tilde(&p.to_string_lossy());
            if !p.is_dir() {
                println!("✗ Editing check: '{}' isn't a folder.", p.display());
                return Ok(true);
            }
            p
        }
        None => match resolve_vault_with_first_run(None)? {
            (p, false) => p,
            (_, true) => {
                println!("Editing check: no default vault yet — run `orbit-kb doctor <vault folder>`.");
                return Ok(false);
            }
        },
    };
    let vault = VaultIndex::scan(&root)?;
    let config = AppConfig::load(&root);
    let vim = config.vim_mode;
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    let mut app = App::new(vault, config, reg, rx);
    let report = app.check_editing();

    println!();
    println!("◎ Editing check — {}", root.display());
    println!("────────────────────────────────────────────────────────");
    for (_, line) in report.report_lines() {
        println!("  {line}");
    }
    println!();
    println!(
        "  Editor opens ready to type · Vim keys {} · nothing was changed by this check",
        if vim { "on (Esc → NORMAL, i to type)" } else { "off" }
    );
    println!("────────────────────────────────────────────────────────");
    Ok(report.count(Severity::Error) > 0)
}

fn run_headless_snapshot(
    path: &Path,
    tab_name: &str,
    width: u16,
    height: u16,
    note: Option<&str>,
) -> Result<()> {
    let vault = VaultIndex::scan(path)?;
    let config = AppConfig::load(path);
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    let mut app = App::new(vault, config, reg, rx);
    if let Some(note) = note {
        app.load_file(note, false);
    }

    match tab_name.to_ascii_lowercase().as_str() {
        "note" => app.tab = ActiveTab::Note,
        "doctor" => {
            app.tab = ActiveTab::Note;
            app.execute_colon_command("doctor");
        }
        "todos" | "todo" => {
            app.refresh_todos_state();
            app.tab = ActiveTab::Todos;
        }
        "bases" | "base" => app.tab = ActiveTab::Bases,
        "mindmap" | "tree" => {
            app.tab = ActiveTab::MindMap;
            app.mind_mode = MindMapSubMode::HeadingTree;
        }
        "graph" => {
            app.tab = ActiveTab::MindMap;
            app.mind_mode = MindMapSubMode::KnowledgeGraph;
        }
        "canvas" => {
            app.tab = ActiveTab::MindMap;
            app.mind_mode = MindMapSubMode::CanvasBoard;
        }
        "settings" => app.tab = ActiveTab::Settings,
        "remote" | "ssh" | "transfers" | "dl" => app.tab = ActiveTab::Transfers,
        "setup" | "picker" | "onboarding" => {
            app.open_vault_picker(true);
        }
        "create-vault" | "new-vault" => {
            app.open_create_vault_modal();
        }
        "add-vault" => {
            app.open_add_vault_modal(false);
        }
        "import-vault" => {
            app.open_add_vault_modal(true);
        }
        "update-dialog" | "update" => {
            app.modal = orbit_kb::app::ModalOverlay::UpdateDialog {
                current: env!("CARGO_PKG_VERSION").to_string(),
                latest: "0.5.0".to_string(),
                release_url: "https://github.com/Cyclopsticks007/OrbitKB/releases/tag/v0.5.0"
                    .to_string(),
                release_notes:
                    "- Added full Windows & Linux support\n- Automatic startup update dialog\n- Platform Install/ and Launchers/ folders"
                        .to_string(),
            };
        }
        "vault-edit" => {
            app.tab = ActiveTab::Vault;
            app.start_builtin_editor(Some("Welcome to Orbit KB.md".to_string()));
        }
        "image-picker" | "images" => {
            app.tab = ActiveTab::Note;
            app.open_image_picker();
        }
        _ => app.tab = ActiveTab::Vault,
    }

    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|f| ui::draw(f, &app))?;
    // Let size-aware views (mind map auto-fit) settle, then capture the final frame.
    app.after_draw();
    terminal.draw(|f| ui::draw(f, &app))?;

    let buf = terminal.backend().buffer();
    for y in 0..height {
        let mut row = String::new();
        for x in 0..width {
            if let Some(cell) = buf.cell((x, y)) {
                row.push_str(cell.symbol());
            }
        }
        println!("{}", row.trim_end());
    }
    Ok(())
}

fn print_keymap_reference() {
    println!(
        r#"◎ Orbit Knowledge Base — Quick Commands & Keymap Reference

QUICK CLI COMMANDS (`orbit` or `orbit-kb`)
  orbit                 Launch Orbit KB (opens Onboarding & Vault Hub on first run)
  orbit <PATH>          Open a specific Obsidian / Markdown vault
  orbit vault           Open Onboarding & Vault Hub (switch, create, add, or import)
  orbit vaults          List your Orbit Library & auto-detected vaults
  orbit new <NAME>      Create a standalone Orbit vault (--template clean|blank|demo)
  orbit add <PATH>      Link an existing folder (--import copies it into ~/Orbit Vaults)
  orbit daily           Jump straight into today's Daily Note
  orbit update (up)     Download, verify SHA-256, and update to latest GitHub release
  orbit check           Check if an update is available
  orbit install         Install `orbit` into PATH & create macOS `Orbit KB.app` Spotlight launcher
  orbit uninstall       Cleanly remove binary & launcher (never touches your vaults)
  orbit doctor          Check PATH, launcher, active vault, and update status
  orbit remote          Launch with optional SSH & HTTP File Transfer enabled

IN-APP GLOBAL SHORTCUTS
  1..7                  Switch Tabs (1 Vault, 2 Note, 3 Todos, 4 Bases, 5 Mind Map, 6 Settings, 7 Remote)
  V / :vault            Open Orbit Vault Hub (switch, create standalone, link, or import vaults)
  /                     Fuzzy Search (titles, YAML aliases, #tags, headings, .todo tasks, full text)
  :                     Command Palette (:vault, :todo, :image, :new-vault, :add-vault, :daily, :update, :q)
  t / T / i            Cycle Orbit themes / icon sets (Unicode / Nerd Fonts / ASCII)
  Alt+D                Open or create today's Daily Note
  Alt+Left / Bksp      Navigate backward in [[Wikilink]] history
  ? / q                In-app Help Overlay / Quit

TAB 3: TODOS (.todo CHECKLISTS & COMPLETION LOG)
  O (Tab 1) / n / :todo Create a new .todo checklist file
  Space / Enter / Click Check off task (records completion timestamp & history log)
  a / e / x            Add task · Edit task text · Delete task
  J / K / f / h        Reorder task down/up · Filter (All/Open/Done) · Toggle Activity Log
  [ / ]                Switch between All Vault Todos and individual .todo files

TAB 5: MIND MAP, KNOWLEDGE GRAPH & .CANVAS
  m                    Switch mode: Heading Mind Map -> [[Wikilink]] Graph -> Obsidian .canvas
  L / c / Space / e    Heading Map: Radial/Tree · Compact/Boxed · Fold branch · Fold/Expand all
  g / L / # / O / f    Graph: Local/Global · Force/Radial · #Tag nodes · Orphans · Live Filter
  a / A / e / c / x    Canvas: Add text · Add file · Edit · Connect · Delete · HJKL move

TAB 6: SETTINGS, LAUNCHER & UPDATER
  [V] Switch Vault · [U] Check / Install Update · [I] Install `orbit` & Spotlight Launcher · [s] Save

TAB 7: REMOTE / SSH ACCESS (OPTIONAL — OFF BY DEFAULT)
  [E] Enable/Disable Remote Server · [d] Share Link · [Z] Vault .zip · [P] Web Portal · [U] Tunnel URL
"#
    );
}

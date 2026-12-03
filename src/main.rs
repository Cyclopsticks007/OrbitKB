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
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tokio::sync::mpsc;

use orbit_kb::app::{ActiveTab, App};
use orbit_kb::config::{AppConfig, expand_tilde};
use orbit_kb::markdown::tables::format_markdown_tables;
use orbit_kb::mindmap::MindMapSubMode;
use orbit_kb::seed::seed_sample_vault;
use orbit_kb::theme::Theme;
use orbit_kb::transfer::{TransferRegistry, spawn_transfer_server};
use orbit_kb::ui;
use orbit_kb::update::run_self_update;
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
    /// Launch the interactive Vault Setup / Picker to point Orbit KB at your Obsidian vault
    Setup,
    /// Set the default vault folder used whenever you run `orbit-kb` with no path
    SetVault {
        /// Path to your Obsidian / Second Brain vault directory
        path: PathBuf,
    },
    /// Seed a sample Second Brain vault (notes, tables, wikilinks, .base, .canvas, CSV, PNG)
    Init {
        #[arg(default_value = "./demo-vault")]
        path: PathBuf,
    },
    /// Check for and install the latest Orbit KB release from GitHub
    Update {
        /// Only check if a newer release is available without modifying the binary
        #[arg(long)]
        check: bool,
        /// Override the GitHub repository slug (e.g. owner/orbit-kb)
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
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut force_vault_picker = false;

    match cli.command {
        Some(Commands::Setup) => {
            force_vault_picker = true;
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
            println!("  Now simply run `orbit-kb` from anywhere!");
            return Ok(());
        }
        Some(Commands::Init { path }) => {
            let expanded = expand_tilde(&path.to_string_lossy());
            seed_sample_vault(&expanded)?;
            println!(
                "◎ Initialized sample Orbit Second Brain vault at {}",
                expanded.display()
            );
            println!("  Launch with: orbit-kb \"{}\"", expanded.display());
            return Ok(());
        }
        Some(Commands::Update { check, repo }) => {
            let global_cfg = AppConfig::load_global();
            let target_repo = repo.unwrap_or_else(|| global_cfg.effective_update_repo());
            run_self_update(&target_repo, check).await?;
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
        }) => {
            let (target, _) = resolve_vault_with_first_run(path)?;
            run_headless_snapshot(&target, &tab, width, height)?;
            return Ok(());
        }
        None => {}
    }

    let (vault_path, needs_first_run_picker) = resolve_vault_with_first_run(cli.vault)?;
    let mut config = AppConfig::load(&vault_path);

    // Optional SSH / Remote server: OFF by default unless explicitly enabled in config or via CLI flags
    if cli.remote {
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
    if force_vault_picker || needs_first_run_picker {
        app.open_vault_picker(needs_first_run_picker);
    }
    run_tui(&mut app)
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

    // No explicit or saved vault yet: open clean first-run Vault Picker!
    let demo = PathBuf::from("./demo-vault");
    if demo.exists() {
        return Ok((demo, true));
    }
    Ok((std::env::current_dir()?, true))
}

fn run_tui(app: &mut App) -> Result<()> {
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
            app.refresh_bases_state();
            app.refresh_canvas_state();
            app.status_msg = format!("Returned from external $EDITOR ({})", abs_path.display());
        }

        terminal.draw(|f| ui::draw(f, app))?;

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
    let editor = std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| "vim".to_string());

    let mut cmd = Command::new(&editor);
    if editor.contains("vim") || editor.contains("nvim") || editor.contains("nano") {
        cmd.arg(format!("+{}", line.max(1)));
    }
    let _ = cmd.arg(path).status();
}

fn run_headless_snapshot(path: &Path, tab_name: &str, width: u16, height: u16) -> Result<()> {
    let vault = VaultIndex::scan(path)?;
    let config = AppConfig::load(path);
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    let mut app = App::new(vault, config, reg, rx);

    match tab_name.to_ascii_lowercase().as_str() {
        "note" => app.tab = ActiveTab::Note,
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
        "setup" | "picker" => {
            app.open_vault_picker(true);
        }
        _ => app.tab = ActiveTab::Vault,
    }

    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend)?;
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
        r#"◎ Orbit Knowledge Base — Keymap & Commands Reference

GLOBAL
  1..6             Switch Tabs (1 Vault, 2 Note, 3 Bases, 4 Mind Map, 5 Settings, 6 Remote)
  V / :vault       Switch or point Orbit KB to any Obsidian vault folder
  /                Fuzzy Search (titles, YAML aliases, #tags, headings, full text)
  :                Command Palette (:vault, :new, :daily, :fmt, :fmt-all, :theme, :fetch, :remote, :q)
  t / T            Cycle built-in Orbit themes forward / backward
  i                Cycle icon sets (Unicode / Nerd Fonts / ASCII)
  Alt+D            Open or create today's Daily Note
  Alt+Left / Bksp  Navigate backward in [[Wikilink]] history
  ?                In-app Help Overlay
  q                Quit Orbit KB

TAB 1: VAULT EXPLORER
  j/k, Up/Down     Navigate file tree (live right-hand preview for .md, .base, .csv, PNG/JPG, PDF)
  Enter / l        Open file or expand folder
  h                Collapse folder
  n / B / C        New Markdown Note / New .base Database / New .canvas Board
  r                Rename file (auto-refactors [[Wikilinks]] across the entire vault!)
  x                Move file safely to .orbit-kb/trash/
  u                Fetch external URL/PDF/webpage into vault

TAB 2: NOTE READER & EDITOR
  e / E            Built-in TUI Editor (Vim + Standard keys + Split Preview) / External $EDITOR
  F / Ctrl+T       Smart Table Finder & Formatter (aligns jagged Markdown tables!)
  Ctrl+K           Insert 3×2 Markdown table skeleton (in editor)
  Ctrl+P           Toggle live side-by-side Split Preview (in editor)
  [[               Triggers live [[Wikilink]] autocomplete popup (in Insert mode)
  p                Interactive YAML Frontmatter Property Editor
  Tab / Enter      Highlight & follow [[Wikilinks]] (auto-creates missing notes!)
  Space            Toggle task checkbox (- [ ] <-> - [x])

TAB 3: OBSIDIAN .BASE DATABASES
  [ / ]            Switch between .base files
  Tab              Switch defined views inside .base file
  v                Cycle layout mode (Table / Cards / Kanban / List)
  Enter            Open selected note

TAB 4: MIND MAP, KNOWLEDGE GRAPH & .CANVAS
  m                Switch mode: Heading Mind Map -> [[Wikilink]] Graph -> Obsidian .canvas
  L / c / Space    Heading Map: Radial/Tree · Compact/Boxed · Fold branch · [e] Fold/Expand all
  g / L / # / O    Graph: Local/Global · Force/Radial · #Tag nodes · Orphans · [f] Filter · [ / ] Hops
  a / A / e / c    Canvas: Add text card · Add file card · Edit card · Connect edge · [x] Delete · HJKL move

TAB 5: SETTINGS (LOCAL)
  j/k, h/l, Enter  Switch Vault, Theme, Border Style, Icons, Editor & Folder settings
  s                Save settings

TAB 6: REMOTE / SSH ACCESS (OPTIONAL — OFF BY DEFAULT)
  E                Enable or disable optional SSH & HTTP File Transfer Server
  d / Z / P        Share expiring download link · Full vault .zip · Web Upload/Download Portal
  U / O / B / H    Cloudflare Tunnel URL · OSC 52 SSH Clipboard · Bind Address · SSH Host Hint

CLI UTILITIES
  orbit-kb setup           Interactive Vault Picker
  orbit-kb set-vault PATH  Set default vault directory
  orbit-kb update          Update to the latest GitHub release (--check to inspect only)
"#
    );
}

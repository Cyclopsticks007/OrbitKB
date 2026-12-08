use anyhow::{Context, Result, bail};
use chrono::Local;
use image::{ImageBuffer, Rgba};
use std::fs;
use std::path::Path;

use crate::config::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultTemplate {
    Clean,
    Blank,
    Demo,
}

impl VaultTemplate {
    pub fn label(self) -> &'static str {
        match self {
            VaultTemplate::Clean => "Clean Starter",
            VaultTemplate::Blank => "Blank Vault",
            VaultTemplate::Demo => "Full Demo",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            VaultTemplate::Clean => {
                "Home.md + Notes/, Daily/, Projects/, Attachments/ (standalone Orbit vault)"
            }
            VaultTemplate::Blank => {
                "Empty folder with .orbit-kb/ config — build your own structure from scratch"
            }
            VaultTemplate::Demo => {
                "Rich sample notes, .base database, .canvas board, tables, and wikilinks"
            }
        }
    }

    pub fn next(self) -> Self {
        match self {
            VaultTemplate::Clean => VaultTemplate::Blank,
            VaultTemplate::Blank => VaultTemplate::Demo,
            VaultTemplate::Demo => VaultTemplate::Clean,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            VaultTemplate::Clean => VaultTemplate::Demo,
            VaultTemplate::Blank => VaultTemplate::Clean,
            VaultTemplate::Demo => VaultTemplate::Blank,
        }
    }

    pub fn parse_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "blank" | "empty" => VaultTemplate::Blank,
            "demo" | "sample" | "showcase" => VaultTemplate::Demo,
            _ => VaultTemplate::Clean,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ImportStats {
    pub files_copied: usize,
    pub dirs_created: usize,
    pub notes_copied: usize,
}

/// Create a brand-new standalone Orbit KB vault independent of Obsidian.
pub fn create_orbit_vault(root: &Path, vault_name: &str, template: VaultTemplate) -> Result<()> {
    let display_name = if vault_name.trim().is_empty() {
        root.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Orbit Vault")
    } else {
        vault_name.trim()
    };

    fs::create_dir_all(root)
        .with_context(|| format!("Failed to create vault directory '{}'", root.display()))?;

    match template {
        VaultTemplate::Blank => {
            fs::create_dir_all(root.join("Notes"))?;
        }
        VaultTemplate::Clean => {
            fs::create_dir_all(root.join("Notes"))?;
            fs::create_dir_all(root.join("Daily"))?;
            fs::create_dir_all(root.join("Projects"))?;
            fs::create_dir_all(root.join("Attachments"))?;

            let today = Local::now().format("%Y-%m-%d").to_string();
            let home_path = root.join("Home.md");
            if !home_path.exists() {
                fs::write(
                    &home_path,
                    format!(
                        r#"---
title: "{name}"
created: {today}
tags:
  - home
  - orbit
---

# {name}

Welcome to your standalone **Orbit KB** vault — plain Markdown files stored locally with zero lock-in.

## Quick Shortcuts

| Action | Key |
| :--- | :--- |
| New Note (in current folder) | `n` |
| New Folder | `N` |
| Edit Note (inline right pane) | `e` |
| Save Note | `Ctrl+S` |
| Today's Daily Note | `t` |
| Fuzzy Search | `/` |
| Switch / Add / Create Vaults | `V` |
| Copy Selection / Copy All | Drag or `y` / `Y` |

## Starting Points

- [[Notes/Getting Started]]
"#,
                        name = display_name,
                        today = today
                    ),
                )?;
            }

            let guide_path = root.join("Notes/Getting Started.md");
            if !guide_path.exists() {
                fs::write(
                    &guide_path,
                    format!(
                        r#"---
title: Getting Started
created: {today}
tags:
  - guide
  - orbit
---

# Getting Started with {name}

Everything in Orbit KB is standard Markdown (`.md`), YAML frontmatter, wikilinks (`[[Home]]`), `.base` views, and `.canvas` boards.

## Organizing Your Vault

- **Folders**: Press `N` in the Vault Explorer to create a folder anywhere, or select a folder and press `n` to create a note directly inside it.
- **Links**: Type `[[Note Name]]` to connect ideas — press `4` to explore them in the Mind Map & Knowledge Graph.
- **Tables**: Press `F` (or `Ctrl+T` in the editor) to auto-format Markdown tables.
- **Multiple Vaults**: Press `V` anytime to switch vaults, link another folder, bring an external vault into Orbit, or create a new vault.
"#,
                        name = display_name,
                        today = today
                    ),
                )?;
            }
        }
        VaultTemplate::Demo => {
            seed_sample_vault(root)?;
        }
    }

    // Write standalone `.orbit-kb/config.toml` marker so Orbit recognizes it independently of Obsidian
    let cfg_path = AppConfig::vault_config_path(root);
    if !cfg_path.exists() {
        let cfg = AppConfig::load_global();
        cfg.save_to_vault(root)?;
    }

    Ok(())
}

/// Import (copy) an existing folder or Obsidian vault from another location into Orbit KB.
pub fn import_vault_into_orbit(
    source: &Path,
    dest: &Path,
    include_obsidian_meta: bool,
) -> Result<ImportStats> {
    if !source.is_dir() {
        bail!("Source folder does not exist: {}", source.display());
    }
    let src_canon = source.canonicalize().unwrap_or_else(|_| source.to_path_buf());

    if dest.exists() {
        let dest_canon = dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf());
        if dest_canon == src_canon {
            bail!("Destination is the same folder as the source — use 'Link In-Place' instead.");
        }
        if dest_canon.starts_with(&src_canon) {
            bail!("Destination cannot be inside the source folder.");
        }
        let has_entries = fs::read_dir(dest)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(false);
        if has_entries {
            bail!(
                "Destination '{}' already exists and is not empty. Choose a different vault name.",
                dest.display()
            );
        }
    } else if let Some(parent) = dest.parent() {
        if parent.exists() {
            let parent_canon = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
            if parent_canon.starts_with(&src_canon) {
                bail!("Destination cannot be inside the source folder.");
            }
        }
    }

    fs::create_dir_all(dest)
        .with_context(|| format!("Failed to create destination '{}'", dest.display()))?;

    let mut stats = ImportStats::default();
    copy_dir_recursive(&src_canon, dest, include_obsidian_meta, &mut stats)?;

    let cfg_path = AppConfig::vault_config_path(dest);
    if !cfg_path.exists() {
        let cfg = AppConfig::load_global();
        let _ = cfg.save_to_vault(dest);
    }

    Ok(stats)
}

fn copy_dir_recursive(
    src: &Path,
    dst: &Path,
    include_obsidian_meta: bool,
    stats: &mut ImportStats,
) -> Result<()> {
    for ent in fs::read_dir(src).with_context(|| format!("Failed reading {}", src.display()))? {
        let ent = ent?;
        let file_name = ent.file_name();
        let name_s = file_name.to_string_lossy();

        // Always skip VCS/cache/junk files
        if matches!(
            name_s.as_ref(),
            ".git" | ".DS_Store" | "Thumbs.db" | "desktop.ini" | "node_modules" | ".Trash"
        ) {
            continue;
        }
        if !include_obsidian_meta && name_s == ".obsidian" {
            continue;
        }

        let src_path = ent.path();
        let dst_path = dst.join(&file_name);
        let ft = ent.file_type()?;

        if ft.is_dir() {
            fs::create_dir_all(&dst_path)?;
            stats.dirs_created += 1;
            copy_dir_recursive(&src_path, &dst_path, include_obsidian_meta, stats)?;
        } else if ft.is_file() {
            fs::copy(&src_path, &dst_path).with_context(|| {
                format!(
                    "Failed copying '{}' to '{}'",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
            stats.files_copied += 1;
            if src_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("md"))
                .unwrap_or(false)
            {
                stats.notes_copied += 1;
            }
        }
    }
    Ok(())
}

pub fn seed_sample_vault(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("Projects"))?;
    fs::create_dir_all(root.join("Notes"))?;
    fs::create_dir_all(root.join("Todos"))?;
    fs::create_dir_all(root.join("Bases"))?;
    fs::create_dir_all(root.join("Canvases"))?;
    fs::create_dir_all(root.join("Attachments"))?;

    // 1. Welcome to Orbit KB.md
    fs::write(
        root.join("Welcome to Orbit KB.md"),
        r#"---
title: Welcome to Orbit Knowledge Base
aliases:
  - Home
  - Index
tags:
  - second-brain
  - orbit
  - guide
status: active
priority: 1
owner: "[[Orbit Migration]]"
---

# Welcome to Orbit Knowledge Base

> [!TIP] Drop-In Obsidian Replacement Over SSH & Cloudflare Tunnel
> Orbit KB runs natively in your terminal with **Ratatui** and works directly on any existing Obsidian vault folder — zero proprietary lock-in.

## Core Capabilities

| Capability | Status | Keybinding | Reference Note |
| :--- | :---: | :---: | :--- |
| Rich Markdown & YAML | Ready | `2` / `p` | [[Second Brain Workflow]] |
| Smart Table Formatter | Ready | `F` / `Ctrl+T` | [[Orbit Migration\|Migration Plan]] |
| Obsidian `.base` Views | Ready | `3` / `v` | [[Projects Tracker.base]] |
| Mind Map, Graph & `.canvas` | Ready | `4` / `m` | [[System Architecture.canvas]] |
| SSH + Cloudflare Downloads | Ready | `5` / `d` | [[Cloudflare Tunnel Setup]] |

## Quick Checklist

- [x] Point `orbit-kb` at your existing Obsidian vault folder
- [x] Configure `cloudflared` SSH & optional HTTP download tunnel
- [ ] Press `/` to fuzzy-search notes, aliases, `#tags`, and full text
- [ ] Press `4` then `m` to explore your Heading Mind Map, Knowledge Graph, and `.canvas` boards

## Live Embedded `.base` View

```base
filters:
  and:
    - file.hasTag("project")
views:
  - type: table
    name: "Active Initiatives"
    order:
      - file.name
      - status
      - priority
      - budget
```

## Embedded Vault Artwork

![[orbit-badge.png]]
"#,
    )?;

    // 2. Projects/Orbit Migration.md
    fs::write(
        root.join("Projects/Orbit Migration.md"),
        r#"---
title: Orbit Second Brain Migration
aliases:
  - Migration
tags:
  - project
  - rust
  - second-brain
status: in-progress
priority: 1
budget: 1200
months: 3
---

# Orbit Second Brain Migration

Migrating our entire corporate engineering knowledge base from desktop Obsidian to **Orbit KB** hosted on our home/cloud Linux server and accessed securely via [[Cloudflare Tunnel Setup]].

## Architecture Pillars

### Storage & Zero Lock-In
- Plain `.md` files with standard YAML frontmatter
- Native Obsidian `.base` YAML databases & `.canvas` spatial JSON boards
- Safe trash directory under `.orbit-kb/trash/`

### Smart Table Engine
- Automatically detects standard, missing-pipe, and tab-separated tables
- Preserves `[[Wikilink|Aliases]]` inside table cells without breaking columns!

### Linked Notes
- Back to [[Welcome to Orbit KB|Home]]
- Related engineering notes: [[Rust Async Architecture]]
"#,
    )?;

    // 3. Projects/Cloudflare Tunnel Setup.md
    fs::write(
        root.join("Projects/Cloudflare Tunnel Setup.md"),
        r#"---
title: Cloudflare Tunnel & SSH Access
aliases:
  - Tunnel
  - SSH Access
tags:
  - project
  - infra
  - cloudflare
status: active
priority: 1
budget: 240
months: 12
---

# Cloudflare Tunnel & SSH Access

> [!IMPORTANT] Accessing Orbit KB From Restricted Workstations
> Even when desktop apps like Obsidian are blocked, standard SSH + browser HTTPS over Cloudflare Tunnel lets you read, edit, and transfer files effortlessly.

## SSH Setup

1. Run `orbit-kb /path/to/vault --public-url https://kb.example.com` inside `tmux` on your server.
2. Expose SSH via Cloudflare Zero Trust (`cloudflared access ssh`) or standard SSH.
3. Expose port `127.0.0.1:7878` on a Cloudflare Tunnel hostname (`https://kb.example.com -> http://127.0.0.1:7878`) if you want browser file downloads & drag-and-drop uploads!

## File Transfer Matrix

| Direction | Mechanism | Shortcut | Notes |
| :--- | :--- | :---: | :--- |
| Server → Laptop | Signed expiring `/dl/<token>/<file>` URL | `d` | Auto-copies URL to laptop clipboard via **OSC 52**! |
| Server → Laptop | Full Vault `.zip` bundle | `Z` | Streams compressed PKZIP archive |
| Laptop → Server | Orbit Dark Browser Portal | `P` | Drag-and-drop files over HTTPS into `Attachments/` |
| Web → Server | Built-in Async URL Fetcher | `u` / `:fetch` | Clips HTML pages to `.md` or saves PDFs/images |

See also [[Orbit Migration]] and [[Welcome to Orbit KB]].
"#,
    )?;

    // 4. Projects/Q4 Engineering Roadmap.md
    fs::write(
        root.join("Projects/Q4 Engineering Roadmap.md"),
        r#"---
title: Q4 Engineering Roadmap
tags:
  - project
  - roadmap
status: planned
priority: 2
budget: 900
months: 3
---

# Q4 Engineering Roadmap

## Milestones

- [x] Core Second Brain Vault Indexer & Backlinks
- [x] Obsidian `.base` Query & Formula Evaluator
- [ ] Team onboarding runbooks in [[Second Brain Workflow]]
- [ ] Benchmark latency metrics from [[server-metrics.csv]]

## Service Targets

| Service | P50 Latency | P99 Latency | Owner |
| :--- | ---: | ---: | :--- |
| Vault Indexer | 2.1 ms | 8.4 ms | [[Rust Async Architecture]] |
| Base Query Engine | 0.8 ms | 3.2 ms | [[Orbit Migration]] |
| Tunnel Transfer | 11.0 ms | 29.5 ms | [[Cloudflare Tunnel Setup]] |
"#,
    )?;

    // 5. Notes/Rust Async Architecture.md
    fs::write(
        root.join("Notes/Rust Async Architecture.md"),
        r#"---
title: Rust Async & TUI Architecture
tags:
  - rust
  - architecture
  - note
status: active
---

# Rust Async & TUI Architecture

Orbit KB pairs synchronous 60fps **Ratatui** rendering on the main thread with background **Tokio** tasks for:
- **Axum** HTTP signed-token file downloads & multipart/raw browser uploads
- **Reqwest** (`rustls-tls`) external URL clipping & attachment fetching

Connected to [[Orbit Migration]] and [[Q4 Engineering Roadmap]].
"#,
    )?;

    // 6. Notes/Second Brain Workflow.md
    fs::write(
        root.join("Notes/Second Brain Workflow.md"),
        r#"---
title: Second Brain Zettelkasten Workflow
aliases:
  - PARA
  - Zettelkasten
tags:
  - workflow
  - second-brain
status: active
---

# Second Brain Zettelkasten Workflow

## Capture
- Press `Alt+D` (or `:daily`) to capture fleeting thoughts in today's Daily Note.
- Press `u` (or `:fetch <url>`) to clip external documentation or PDFs straight into `Attachments/`.

## Connect
- Link concepts with `[[Wikilinks]]` — typing `[[` in Insert mode triggers live autocomplete!
- Inspect incoming **Backlinks** and **Unlinked Mentions** in the right drawer (`b`).

## Synthesize
- Query structured YAML properties in [[Projects Tracker.base]].
- Map ideas visually in [[System Architecture.canvas]] or press `4` for live Mind Maps!
"#,
    )?;

    // 7. Bases/Projects Tracker.base (Authentic Obsidian Bases YAML schema!)
    fs::write(
        root.join("Bases/Projects Tracker.base"),
        r#"filters:
  and:
    - file.hasTag("project")

formulas:
  monthly_burn: "(budget / months).toFixed(2)"

properties:
  status:
    displayName: "Status"
  priority:
    displayName: "Priority"
  budget:
    displayName: "Budget ($)"
  formula.monthly_burn:
    displayName: "$ / Month"

views:
  - type: table
    name: "Projects Table"
    groupBy:
      property: status
      direction: ASC
    order:
      - file.name
      - status
      - priority
      - budget
      - formula.monthly_burn
    summaries:
      budget: Sum
  - type: kanban
    name: "Kanban Board"
    groupBy:
      property: status
      direction: ASC
    order:
      - file.name
      - formula.monthly_burn
  - type: cards
    name: "Project Cards"
    order:
      - file.name
      - status
      - budget
      - formula.monthly_burn
"#,
    )?;

    // 8. Bases/Knowledge Index.base
    fs::write(
        root.join("Bases/Knowledge Index.base"),
        r#"filters:
  and:
    - 'file.ext == "md"'

views:
  - type: table
    name: "All Vault Notes"
    order:
      - file.name
      - file.folder
      - status
      - tags
      - file.backlinks
    summaries:
      file.backlinks: Sum
  - type: list
    name: "By Folder"
    groupBy:
      property: file.folder
      direction: ASC
    order:
      - file.name
      - tags
"#,
    )?;

    // 9. Canvases/System Architecture.canvas (Authentic JSON Canvas 1.0!)
    fs::write(
        root.join("Canvases/System Architecture.canvas"),
        r##"{
  "nodes": [
    {
      "id": "laptop",
      "type": "text",
      "x": -380,
      "y": -60,
      "width": 250,
      "height": 120,
      "color": "5",
      "text": "# Corporate Laptop\nSSH Client + Browser\n(No Obsidian Needed)"
    },
    {
      "id": "tunnel",
      "type": "file",
      "x": -40,
      "y": -60,
      "width": 260,
      "height": 120,
      "color": "4",
      "file": "Projects/Cloudflare Tunnel Setup.md"
    },
    {
      "id": "orbit",
      "type": "file",
      "x": 310,
      "y": -140,
      "width": 270,
      "height": 120,
      "color": "6",
      "file": "Welcome to Orbit KB.md"
    },
    {
      "id": "bases",
      "type": "file",
      "x": 310,
      "y": 40,
      "width": 270,
      "height": 120,
      "color": "2",
      "file": "Bases/Projects Tracker.base"
    }
  ],
  "edges": [
    {
      "id": "e1",
      "fromNode": "laptop",
      "fromSide": "right",
      "toNode": "tunnel",
      "toSide": "left",
      "label": "SSH + HTTPS"
    },
    {
      "id": "e2",
      "fromNode": "tunnel",
      "fromSide": "right",
      "toNode": "orbit",
      "toSide": "left",
      "label": "Ratatui TUI"
    },
    {
      "id": "e3",
      "fromNode": "tunnel",
      "fromSide": "right",
      "toNode": "bases",
      "toSide": "left",
      "label": ".base + Downloads"
    }
  ]
}
"##,
    )?;

    // 10. Attachments/server-metrics.csv
    fs::write(
        root.join("Attachments/server-metrics.csv"),
        "Region,Endpoint,RequestsPerSec,P95_ms,Availability\nus-west,ssh-gateway,1420,6.4,99.99%\nus-east,cf-tunnel-dl,890,11.2,99.98%\neu-central,vault-sync,640,14.8,99.97%\n",
    )?;

    // 11. Attachments/orbit-badge.png — Generate a crisp cosmic Orbit planetary ring icon!
    let img_w = 48u32;
    let img_h = 24u32;
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(img_w, img_h);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let fx = (x as f64 - 24.0) / 10.0;
        let fy = (y as f64 - 12.0) / 6.0;
        let r2 = fx * fx + fy * fy;
        // Tilted orbital ring
        let rx = (x as f64 - 24.0) / 18.0;
        let ry = ((y as f64 - 12.0) + (x as f64 - 24.0) * 0.22) / 3.2;
        let ring_d = (rx * rx + ry * ry).sqrt();

        *pixel = if (ring_d - 1.0).abs() < 0.16 {
            Rgba([168, 85, 247, 255]) // Neon violet orbital ring
        } else if r2 <= 0.85 {
            Rgba([56, 189, 248, 255]) // Electric cyan core planet
        } else if r2 <= 1.25 {
            Rgba([30, 64, 120, 255]) // Atmospheric glow
        } else {
            Rgba([11, 14, 23, 255]) // Deep space obsidian
        };
    }
    img.save(root.join("Attachments/orbit-badge.png"))?;

    // 12. Todos/Orbit Setup.todo — Interactive checklist with recorded completion timestamps!
    fs::write(
        root.join("Todos/Orbit Setup.todo"),
        r#"{
  "version": 1,
  "title": "Orbit Setup",
  "created_at": "2026-12-08T09:00:00-08:00",
  "updated_at": "2026-12-08T10:15:00-08:00",
  "items": [
    {
      "id": "t_1",
      "text": "Point Orbit KB at your vault folder",
      "done": true,
      "created_at": "2026-12-08T09:00:00-08:00",
      "completed_at": "2026-12-08T09:12:00-08:00",
      "history": [
        { "action": "created", "at": "2026-12-08T09:00:00-08:00" },
        { "action": "checked", "at": "2026-12-08T09:12:00-08:00" }
      ]
    },
    {
      "id": "t_2",
      "text": "Try checking off a task with Space or mouse click",
      "done": true,
      "created_at": "2026-12-08T09:05:00-08:00",
      "completed_at": "2026-12-08T10:15:00-08:00",
      "history": [
        { "action": "created", "at": "2026-12-08T09:05:00-08:00" },
        { "action": "checked", "at": "2026-12-08T10:15:00-08:00" }
      ]
    },
    {
      "id": "t_3",
      "text": "Press [a] to add your own task to this checklist",
      "done": false,
      "created_at": "2026-12-08T09:10:00-08:00",
      "history": [
        { "action": "created", "at": "2026-12-08T09:10:00-08:00" }
      ]
    },
    {
      "id": "t_4",
      "text": "Press [n] or :todo to start a new .todo checklist",
      "done": false,
      "created_at": "2026-12-08T09:10:00-08:00",
      "history": [
        { "action": "created", "at": "2026-12-08T09:10:00-08:00" }
      ]
    }
  ]
}
"#,
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{expand_tilde, list_subdirectories};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_tmp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("orbit-kb-test-{}-{}", tag, nanos))
    }

    #[test]
    fn creates_standalone_clean_and_blank_orbit_vaults_without_obsidian() {
        let root = unique_tmp_dir("standalone");
        let clean = root.join("Work Brain");
        create_orbit_vault(&clean, "Work Brain", VaultTemplate::Clean).unwrap();

        assert!(clean.join("Home.md").is_file());
        assert!(clean.join("Notes/Getting Started.md").is_file());
        assert!(clean.join("Daily").is_dir());
        assert!(clean.join("Projects").is_dir());
        assert!(clean.join(".orbit-kb/config.toml").is_file());
        assert!(!clean.join(".obsidian").exists());

        let blank = root.join("Blank Space");
        create_orbit_vault(&blank, "Blank Space", VaultTemplate::Blank).unwrap();
        assert!(blank.join("Notes").is_dir());
        assert!(blank.join(".orbit-kb/config.toml").is_file());
        assert!(!blank.join("Home.md").exists());
        assert!(!blank.join(".obsidian").exists());

        let dirs = list_subdirectories(&root);
        assert_eq!(dirs.len(), 2);
        assert!(dirs.iter().all(|d| d.has_orbit && !d.has_obsidian));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn imports_external_vault_and_respects_obsidian_meta_flag() {
        let root = unique_tmp_dir("import");
        let src = root.join("ExternalObsidian");
        fs::create_dir_all(src.join(".obsidian")).unwrap();
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::create_dir_all(src.join("Projects")).unwrap();
        fs::write(src.join(".obsidian/app.json"), "{}").unwrap();
        fs::write(src.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(src.join("Index.md"), "# Index\n").unwrap();
        fs::write(src.join("Projects/Plan.md"), "# Plan\n").unwrap();

        // Import as clean standalone Orbit vault (skip .obsidian & .git)
        let dest_clean = root.join("OrbitVaults/ImportedClean");
        let stats = import_vault_into_orbit(&src, &dest_clean, false).unwrap();
        assert_eq!(stats.notes_copied, 2);
        assert_eq!(stats.files_copied, 2);
        assert!(dest_clean.join("Index.md").is_file());
        assert!(dest_clean.join("Projects/Plan.md").is_file());
        assert!(dest_clean.join(".orbit-kb/config.toml").is_file());
        assert!(!dest_clean.join(".obsidian").exists());
        assert!(!dest_clean.join(".git").exists());

        // Import keeping .obsidian metadata
        let dest_keep = root.join("OrbitVaults/ImportedKeepObsidian");
        let stats2 = import_vault_into_orbit(&src, &dest_keep, true).unwrap();
        assert_eq!(stats2.notes_copied, 2);
        assert!(dest_keep.join(".obsidian/app.json").is_file());
        assert!(!dest_keep.join(".git").exists());

        // Guard against copying into self or nested child
        assert!(import_vault_into_orbit(&src, &src, false).is_err());
        assert!(import_vault_into_orbit(&src, &src.join("Sub"), false).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn expand_tilde_handles_drag_and_drop_quotes_and_escaped_spaces() {
        let p = expand_tilde("  '/tmp/My\\ Vault'  ");
        if !cfg!(windows) {
            assert_eq!(p, std::path::PathBuf::from("/tmp/My Vault"));
        }
    }
}

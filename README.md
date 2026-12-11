# ◎ Orbit Knowledge Base (`orbit-kb`)

[![CI](https://github.com/Cyclopsticks007/OrbitKB/actions/workflows/ci.yml/badge.svg)](https://github.com/Cyclopsticks007/OrbitKB/actions/workflows/ci.yml)
[![Release](https://github.com/Cyclopsticks007/OrbitKB/actions/workflows/release.yml/badge.svg)](https://github.com/Cyclopsticks007/OrbitKB/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-cyan.svg)](LICENSE)

A fast, **local-first**, terminal-native **Second Brain & drop-in Obsidian vault companion** built in Rust with **Ratatui**, inspired by [`sihooleebd/orbit`](https://github.com/sihooleebd/orbit).

Point `orbit-kb` directly at any existing Obsidian vault or folder of Markdown files. Your notes stay 100% plain files on disk with **zero lock-in**, **zero telemetry**, and **zero open network ports** by default. When you want remote access over SSH or a Cloudflare Tunnel, an optional Remote Access hub lives cleanly in its own opt-in section.

---

## Table of Contents

- [Features](#-features)
- [Clean Install](#-clean-install)
- [Point Orbit KB to Your Vault](#-point-orbit-kb-to-your-vault)
- [Updating Orbit KB](#-updating-orbit-kb)
- [Keyboard Shortcuts & Commands](#-keyboard-shortcuts--commands)
- [Configuration & Vault Storage](#-configuration--vault-storage)
- [Security & Privacy](#-security--privacy)
- [Optional: Remote Access over SSH & Cloudflare Tunnel](#-optional-remote-access-over-ssh--cloudflare-tunnel)
- [Development & Releases](#-development--releases)
- [License](#-license)

---

## ✨ Features

### 100% Obsidian Vault Compatible (Zero Lock-In)
- Works directly on your existing Obsidian vault directory — no import step, no proprietary database.
- Reads and writes plain `.md` files, YAML frontmatter, `[[Wikilinks]]`, `![[Transclusions]]`, `#tags`, `.todo` checklists, `.base` databases, `.canvas` spatial boards, and attachments cleanly.
- Stores non-destructive app preferences and safe trash inside `.orbit-kb/`.

### Instant Clean Onboarding & Live Vault Switching
- Run `orbit-kb` on a clean install to launch the interactive **Vault Picker**.
- Automatically detects existing Obsidian vaults (read-only) and remembers recent vaults.
- Point to any directory (`~` expansion supported) or generate a starter Second Brain vault in one keypress.
- Switch vaults live anytime with **`V`** or **`:vault`** without restarting.

### 3-in-1 Visual Suite (`4 Mind Map`, press `m` to cycle)
1. **Heading Mind Map — a live, editable map of any note**:
   - **Organic style**: the note as a center card, color-filled main branches on heavy trunks, and lightweight wrapped text for deeper ideas — nothing is cut off. Classic boxed **Cards** style with `c`.
   - **Uses your whole screen**: labels get as much room as the panel allows (roomy on a wide terminal, tighter on a laptop), wrapped ideas are spaced apart so each one reads clearly, and the map re-fits when you resize.
   - **Auto layout** (`L` cycles Auto → Radial → Tree): balanced Radial when the note fits, a one-sided Tree when it doesn't, and **auto-fit folding** of the outermost branches on open (`⊕12` badges; `Space` unfolds, `e` expands all).
   - **Tables and numbered steps are ideas too**: each table row becomes a branch (`Need → Open`, read-only), and numbered lists keep their step numbers.
   - **Edit from the map** — changes are written straight back into the Markdown: `a` add idea (bullet under a heading, nested bullet under a bullet, sub-heading where the section already has them), `A` add sibling, `r` rename (keeps `[[links]]`, checkboxes and heading levels), `x` tick task.
   - Nested bullet outlines become real branches; headings show **task progress** (`☑3/5`).
   - **Inspector panel** (`p`): the selected idea's notes, task progress bar, clickable `[[links]]`, and an **overview minimap** with the visible region shaded when the map is larger than the screen.
   - **Focus mode** (`z` / `Backspace`) re-centers the map on one branch; **`o` dives into the mind map of a linked note** (`Alt+←` to come back); `Enter` / double-click jumps to the heading in your note.
   - Also renders explicit ```` ```mindmap ```` indented code blocks (read-only).
2. **`[[Wikilink]]` Knowledge Graph — with the Link Map**:
   - **Link Map** (the default local view): your note in the center, **backlinks on the left**, **links on the right** — grouped into colored folder branches when there are many — and each neighbour's own links one level further out (`[` / `]` sets 1–4 hops). `⇄` marks two-way links, `↩` notes that link back. Every name is readable; nothing piles up.
   - **Travel your vault**: `Enter` (or double-click) re-centers the map on that note, `Backspace` goes back, `o` opens it; `Space` / `e` fold branches; the inspector shows the note's folder, link counts, tags and a preview. Busy maps auto-fold their outermost branches to fit.
   - `L` cycles **Link Map → Force-Directed → Radial Rings**; `g` switches to the whole vault. The scatter layouts draw a tidy **link skeleton** (each note's first connection) and reveal every link of the selected note, with **collision-free, padded labels**.
   - **Obsidian focus dimming**: selecting a node brightly highlights its direct outgoing & incoming connections and 1-hop neighbors while dimming unrelated nodes.
   - Full interactive controls: Local (`1`–`4` hops via `[` / `]`) vs Global (`g`), `#tag` nodes (`#`), orphan note toggle (`O`), live filter (`f` supporting text, `#tag`, and `path:folder`), folder color groups, clickable nodes, and clickable outgoing/backlink inspector links.
3. **Obsidian `.canvas` Spatial Board**:
   - Full JSON Canvas 1.0 `.canvas` reader & editor rendered with **crisp Unicode box-drawn cards** (honoring Obsidian color codes `1`–`6`), card type icons (`▤` text, `◈` file, `⌘` link), title dividers, and cleanly clipped word-wrapped preview text.
   - Routed orthogonal connectors with directional arrowheads, group frames, auto-fit zoom (`0`), pan (`w`/`s`/`h`/`l`), clickable cards, and live editing (`a` add text card, `A` add vault note card, `e` edit card, `c` connect edge, `x` delete card, `HJKL` nudge card position).

### `.todo` Interactive Checklists & Completion History (`3 Todos`)
- First-class human-readable JSON `.todo` files that record task `created_at`, `completed_at`, and a full chronological check/uncheck/edit **Activity Log**.
- Dedicated `3 Todos` tab with **All Vault Todos** aggregation, visual progress bar, `All` / `Open` / `Done` filters (`f`), clickable checkboxes, quick-add (`a`), edit (`e`), reorder (`J`/`K`), and live interactive preview inside `1 Vault`.
- Create new `.todo` lists anytime with **`O`** in `1 Vault`, **`n`** in `3 Todos`, or **`:todo <name>`** from anywhere.

### Obsidian `.base` Database Engine (`4 Bases`)
- Parses standalone `.base` YAML files and embedded ```` ```base ```` blocks inside Markdown notes.
- Evaluates `filters` (`and`, `or`, `not`, `file.hasTag(...)`, `file.hasLink(...)`, `file.inFolder(...)`, comparisons), `formulas` (`if(...)`, arithmetic, `.toFixed(n)`, `.round(n)`), `groupBy`, `order`, and `summaries` (`Sum`, `Average`, `Count`, `Min`, `Max`).
- Cycle between **Table**, **Cards**, **Kanban Board**, and **Grouped List** layouts with `v`.

### Rich Markdown Reader, Built-in Split Editor & Smart Table Engine (`2 Note`)
- **Built-in TUI Editor (`e`)**: Opens ready to type. Optional Vim modal keys (`Esc` → `Normal` for `dd`, `yy`, `p`, undo/redo; `i` to type again — turn them off in `6 Settings`) or standard editing, toggleable **live side-by-side Split Preview (`Ctrl+P`)**, **interactive Inline Image Picker (`Ctrl+G` / `I` / `:image`)**, and live **`[[` / `![[` autocomplete popup**. Or jump directly into your external `$EDITOR` (`E` / `:e!`).
- **Inline Note Images**: Renders both Obsidian `![[image.png|size]]` (with `small`/`medium`/`large`/`full` or pixel widths like `|400`) and standard Markdown `![caption](path/to/image.png)` inline using cached, theme-aware truecolor Unicode half-blocks (`▀`) with clickable captions.
- **Smart Table Finder & Formatter (`F` / `Ctrl+T` / `orbit-kb format-tables`)**: Detects standard pipe tables, jagged/missing-outer-pipe tables, headerless pipe blocks, TSVs, and CSVs; preserves `[[Target|Alias]]` wikilinks inside cells without breaking columns; renders crisp Unicode box tables in reader mode.
- **YAML Frontmatter & Backlinks**: Collapsible Properties Card with `#tag` pills and interactive YAML Property Editor (`p`), plus incoming **Backlinks** drawer (`b`) and vault-wide automatic `[[Wikilink]]` refactoring when renaming notes (`r`).
- **Multi-Format Vault Previews (`1 Vault`)**: Previews `.md`, `.base`, `.canvas`, `.csv`/`.tsv`, code/config files, truecolor Unicode half-block (`▀`) images (`.png`, `.jpg`, `.gif`, `.webp`), and binary/PDF metadata inspectors.

### 13 Built-in Orbit Themes & Live Customization (`5 Settings`)
- `Orbit Dark`, `Catppuccin Mocha`, `Catppuccin Latte`, `Tokyo Night`, `Dracula`, `Nord`, `Gruvbox Dark`, `Rose Pine`, `Kanagawa`, `Everforest`, `One Dark`, `Solarized Dark`, and `Synthwave 84` — live-switchable anywhere with `t` / `T`.
- 5 border styles (`Rounded`, `Plain`, `Double`, `Thick`, `Quadrant`) and 3 icon sets (`Unicode` default, `Nerd Fonts`, `ASCII` — cycle with `i`).

---

## 🚀 Clean Install & Built-in Launchers (macOS · Linux · Windows)

Dedicated platform installers live in [`Install/`](Install/) and ready-to-use OS launchers live in [`Launchers/`](Launchers/):

| Platform | Installer | Launcher |
| :--- | :--- | :--- |
| **Apple Silicon Mac** (M1–M4) | [`Install/macOS-Apple-Silicon/install-orbit-kb.command`](Install/macOS-Apple-Silicon/install-orbit-kb.command) | `~/Applications/Orbit KB.app` & [`Launchers/macOS/`](Launchers/macOS/) |
| **Intel Mac** (`x86_64`) | [`Install/macOS-Intel/install-orbit-kb.command`](Install/macOS-Intel/install-orbit-kb.command) | `~/Applications/Orbit KB.app` & [`Launchers/macOS/`](Launchers/macOS/) |
| **Linux** (`x86_64` & `ARM64`) | [`Install/Linux/install-orbit-kb.sh`](Install/Linux/install-orbit-kb.sh) | `~/.local/share/applications/orbit-kb.desktop` & [`Launchers/Linux/`](Launchers/Linux/) |
| **Windows 10 / 11** (`x64` & `ARM64`) | [`Install/Windows/Install-OrbitKB.bat`](Install/Windows/Install-OrbitKB.bat) / [`install-orbit-kb.ps1`](Install/Windows/install-orbit-kb.ps1) | Start Menu `Orbit KB` & [`Launchers/Windows/`](Launchers/Windows/) |

### Option 1: One-Line Installers
**macOS & Linux:**
```bash
curl -fsSL https://raw.githubusercontent.com/Cyclopsticks007/OrbitKB/main/install.sh | sh
```

**Windows (PowerShell):**
```powershell
irm https://raw.githubusercontent.com/Cyclopsticks007/OrbitKB/main/Install/Windows/install-orbit-kb.ps1 | iex
```

*(Testing while the repo is private? Export `GITHUB_TOKEN` — or sign in with `gh auth login` — and run the script in `Install/`.)*

### Option 2: Direct Binary Download (No Rust Required)
Download the release archive for your OS from [GitHub Releases](https://github.com/Cyclopsticks007/OrbitKB/releases/latest), extract `orbit-kb` (or `orbit-kb.exe`), and run its built-in self-installer once:

```bash
./orbit-kb install
```

That single command automatically installs `orbit` & `orbit-kb`, wires your `PATH`, and creates your OS app launcher (**Orbit KB.app** on macOS, `.desktop` on Linux, **Start Menu shortcut** on Windows).

### Option 3: Install from Source with Cargo
Requires [Rust](https://rustup.rs/) (edition 2024 / Rust 1.85+):

```bash
git clone https://github.com/Cyclopsticks007/OrbitKB.git
cd OrbitKB
cargo install --path .
orbit-kb install
```

### Uninstall
```bash
orbit uninstall
```
*(Removes the binary, `orbit` alias, and OS app launcher cleanly — never touches your vaults or notes.)*

---

## 📂 Point Orbit KB to Your Vault

Run `orbit-kb` with no arguments:

```bash
orbit-kb
```

On first launch, the interactive **Vault Picker** opens automatically:
- Select any auto-detected Obsidian vault with `j`/`k` + `Enter`
- Press `p` or `Tab` to type/paste any folder path (e.g. `~/Documents/MyObsidianVault`)
- Press `s` to create and open a sample Starter Vault at `~/Orbit-Vault`

You can also point directly via CLI:

```bash
# Open a specific vault immediately
orbit-kb "~/Documents/My Obsidian Vault"

# Save your default vault permanently (so `orbit-kb` opens it automatically)
orbit-kb set-vault "~/Documents/My Obsidian Vault"

# Re-open the interactive Vault Picker anytime
orbit-kb setup

# Seed a demo Second Brain vault to explore features safely
orbit-kb init ./demo-vault
```

Inside the app, press **`V`** or run **`:vault`** anytime to switch vaults live.

---

## 🔄 Automatic Startup Update Check & In-App Updater

On every launch, Orbit KB checks GitHub Releases asynchronously in the background (0ms startup delay, silently ignored if offline). Whenever a newer release is available, an **Update Dialog** pops up inside the app with release notes and one-key actions:
- **`[Enter]` / `[u]` Update Now** — downloads the matching platform archive (`.tar.gz` on macOS/Linux, `.zip` on Windows), verifies its SHA-256 checksum against `checksums.txt`, and swaps the binary atomically in place!
- **`[s]` / `[Esc]` Later** — dismisses for now
- **`[d]` Disable Auto-Check** — disables startup checks (toggle anytime under **`5 Settings` → `Auto-Check Updates on Launch`**)

You can also check or update manually anytime:
- **From your terminal**:
  ```bash
  orbit check       # Check if a newer release is available
  orbit update      # Download, verify SHA-256, and update in place (alias: `orbit up`)
  ```
- **From inside Orbit KB**:
  - Open **`5 Settings`** and press **`U`** (or click **`[U] Check for Updates`**), or type **`:update`** in the command palette!

---

## ⚡ Quick CLI Commands (`orbit` or `orbit-kb`)

| Command | What it does |
| :--- | :--- |
| `orbit` | Launch Orbit KB (opens Vault Picker on first run, otherwise opens your default vault) |
| `orbit <PATH>` | Open a specific Obsidian / Markdown vault folder |
| `orbit vault` | Open interactive Vault Picker (switch or point to another Obsidian vault) |
| `orbit daily` | Jump straight into today's Daily Note |
| `orbit update` / `orbit up` | Download, verify SHA-256, and install the latest GitHub release |
| `orbit check` | Quick check if a newer version is available on GitHub |
| `orbit install` | Install `orbit` into `PATH` & create macOS `Orbit KB.app` / Linux `.desktop` launcher |
| `orbit uninstall` | Remove binary & launcher cleanly (never touches your vaults) |
| `orbit doctor [vault]` | Check binary, `PATH`, app launcher and update source, then test that every file in the vault opens, takes typing and can be saved — with the reason and fix for any that can't (exit code 1 if so) |
| `orbit remote` | Launch with the optional SSH & HTTP Remote Transfer hub enabled |

---

## ⌨️ Keyboard Shortcuts & Commands

### Global

| Key | Action |
| :--- | :--- |
| `1` – `7` | Switch Tabs: `1 Vault` · `2 Note` · `3 Todos` · `4 Bases` · `5 Mind Map` · `6 Settings` · `7 Remote` |
| `Drag` / `y` / `Y` | Click-and-drag to select & copy text as displayed · `y` Copy selection/view · `Y` Copy All as displayed |
| `V` | Open Vault Picker / switch vaults live |
| `/` | Fuzzy Finder across titles, YAML `aliases`, `#tags`, `.todo` tasks, headings & full text with live preview |
| `:` | Command Prompt (`:vault`, `:new`, `:todo`, `:daily`, `:fmt`, `:fmt-all`, `:theme`, `:fetch`, `:remote`, `:w`, `:q!` discard edits, `:q`) |
| `:doctor` | **Editing check**: opens and types into every text file with the real editor (nothing is saved) and lists any file that can't be opened or saved — read-only, locked in Finder, blocked by macOS privacy settings, cloud-only — with the fix. `c` copies the report. Orbit KB also warns at start-up and when you press `e` on such a file |
| `t` / `T` | Cycle built-in Orbit themes forward / backward |
| `i` | Cycle icon sets (`Unicode` → `Nerd Fonts` → `ASCII`) |
| `Alt+D` | Open or create today's Daily Note |
| `Alt+←` / `Alt+→` | Navigate backward / forward in `[[Wikilink]]` history (clickable `◀ ▶` pills in top bar) |
| `?` / `q` | Toggle Help Overlay / Quit |

### Vault Explorer (`1 Vault`)

| Key | Action |
| :--- | :--- |
| `j` / `k` / `↑` / `↓` | Move cursor & live-preview highlighted file |
| `Enter` / `l` / `h` | Open file or expand / collapse folder |
| `f` / `Esc` | Inline filter file tree / clear filter |
| `n` / `O` / `B` / `C` | New Markdown note / `.todo` checklist / `.base` database / `.canvas` board |
| `e` / `E` | Edit file in built-in editor / external `$EDITOR` |
| `r` / `x` | Rename file (auto-refactors `[[Wikilinks]]` vault-wide!) / Move safely to `.orbit-kb/trash/` |
| `u` / `R` | Fetch external `http(s)://` URL into vault / Re-index vault |

### Note Reader & Built-in Editor (`2 Note`)

| Key | Action |
| :--- | :--- |
| `e` / `E` | Open built-in split editor / external `$EDITOR` |
| `F` / `Ctrl+T` | Smart Table Finder & Auto-Formatter |
| `Ctrl+S` / `Ctrl+P` / `Ctrl+G` / `Ctrl+K` | Save buffer / Toggle live Split Preview / Open Image Picker / Insert 3×2 table (in editor) |
| `I` / `:image` | Open interactive Image Picker to embed vault images inline (`![[...]]` or `![...](...)`) |
| `[[` | Trigger live `[[Wikilink]]` autocomplete popup (in Insert mode) |
| `p` | Interactive YAML Frontmatter Property Editor |
| `Tab` / `Enter` | Select & follow `[[Wikilinks]]` (creates missing notes on demand, or click directly!) |
| `Space` | Toggle task checkboxes (`- [ ]` ↔ `- [x]`) |
| `b` / `[` / `]` / `o` | Toggle Backlinks drawer, cycle backlinks, and open linking note |

### `.todo` Checklists & Activity Log (`3 Todos`)

| Key | Action |
| :--- | :--- |
| `[` / `]` | Switch between `All Vault Todos` and individual `.todo` files |
| `Space` / `Enter` / Click | Check or uncheck task (records exact completion date/time & logs history) |
| `a` / `e` / `x` | Add new task · Edit selected task · Delete task |
| `J` / `K` | Reorder selected task down / up |
| `f` / `h` | Cycle filter (`All` → `Open` → `Done`) · Toggle Activity Log drawer |
| `n` / `E` | Create new `.todo` checklist · Edit raw `.todo` JSON in external `$EDITOR` |

### Obsidian `.base` Databases (`4 Bases`)

| Key | Action |
| :--- | :--- |
| `[` / `]` | Switch between `.base` files in your vault |
| `Tab` | Switch defined views inside the active `.base` file |
| `v` | Cycle layout (`Table` → `Cards` → `Kanban` → `List`) |
| `Enter` / `e` | Open highlighted note / Edit `.base` YAML |

### Mind Map, Knowledge Graph & `.canvas` (`4 Mind Map`)

| Mode | Key | Action |
| :--- | :--- | :--- |
| **All Modes** | `m` | Cycle `Heading Mind Map` → `Wikilink Graph` → `Obsidian .canvas` |
| **Heading Map** | `a` / `A` / `r` / `x` | Add idea · Add sibling · Rename · Tick task — all saved into the note |
| **Heading Map** | `z` / `Backspace` / `o` / `p` | Focus branch · Zoom out · Dive into a linked note's map · Toggle inspector |
| **Heading Map** | `L` / `c` / `d` | Cycle Auto/Radial/Tree · Organic/Cards style · Include/Hide bullets & tasks |
| **Heading Map** | `Space` / `e` / `Enter` | Fold/unfold branch · Fold/expand all · Jump to heading in note |
| **Heading Map** | `h`/`j`/`k`/`l` · `H`/`J`/`K` · `0` | Navigate nodes · Pan canvas · Re-center |
| **Link Map** | `Enter` / `Backspace` / `o` | Travel to the selected note (re-center) · Go back · Open the note |
| **Link Map** | `h`/`j`/`k`/`l` · `Space` / `e` · `p` | Navigate · Fold branch / fold-expand all · Toggle inspector |
| **Knowledge Graph** | `g` / `L` / `[` / `]` | Toggle Local/Global · Cycle Link Map/Force/Radial · Adjust hop depth (`1–4`) |
| **Knowledge Graph** | `#` / `O` / `f` / `Esc` | Toggle `#tag` nodes · Toggle orphans · Live filter · Clear filter |
| **Knowledge Graph** | `Tab` / `Enter` / `o` / `+/-` / `0` | Select node · Re-center graph · Open note · Zoom · Auto-fit |
| **Obsidian `.canvas`** | `[` / `]` / `Tab` / `Enter` | Switch `.canvas` file · Select card · Open linked note |
| **Obsidian `.canvas`** | `a` / `A` / `e` / `c` / `x` | Add text card · Add vault file card · Edit card · Connect edge · Delete card |
| **Obsidian `.canvas`** | `H`/`J`/`K`/`L` · `+/-` · `0` | Move card spatially · Zoom · Fit board to screen |

### CLI Subcommands

```bash
orbit-kb [VAULT_PATH]           # Launch TUI (opens Vault Picker if no default vault is set)
orbit-kb setup                  # Launch interactive Vault Picker
orbit-kb set-vault <PATH>       # Persist default vault directory
orbit-kb init [PATH]            # Seed sample Second Brain vault
orbit-kb update [--check]       # Check or install latest GitHub Release
orbit-kb format-tables [PATH]   # Batch-format all Markdown tables in a vault
orbit-kb themes                 # List built-in themes
orbit-kb keys                   # Print full keyboard reference
orbit-kb snapshot [PATH] --tab <vault|note|todos|bases|mindmap|graph|canvas|settings|remote|setup>
```

---

## ⚙️ Configuration & Vault Storage

- **Global config**: `~/.config/orbit-kb/config.toml` — stores your `default_vault`, `recent_vaults`, and preferred appearance defaults.
- **Per-vault config** *(optional, saved on `s` in Settings)*: `<your-vault>/.orbit-kb/config.toml` — overrides theme, folders, or optional remote settings per vault.
- **Safe Trash**: Deleting a file with `x` moves it into `<your-vault>/.orbit-kb/trash/` rather than permanently unlinking it.
- **Environment variables**:
  - `ORBIT_VAULT` — override default vault path
  - `ORBIT_UPDATE_REPO` — override GitHub repo slug for `orbit-kb update`
  - `GITHUB_TOKEN` — optional bearer token when checking/installing releases from a private repository

---

## 🔒 Security & Privacy

- **Local-First & Offline by Default**: `server.enabled` defaults to `false`. Orbit KB binds zero listening sockets and makes zero background network calls on startup or during normal editing.
- **Memory & Type Safety**: Written in 100% safe Rust (`0` `unsafe` blocks across the codebase).
- **Path Traversal Protection**: Every file create, rename, trash, upload, and download path is validated through `sanitize_rel_path` (rejects `..`, `.`, null bytes, and escaping vault root).
- **Verified Self-Updates**: `orbit-kb update` and `install.sh` enforce HTTPS downloads, verify SHA-256 checksums against release `checksums.txt`, and swap binaries atomically with rollback on error.
- **URL Fetcher Guardrails**: `:fetch` / `u` only permits `http://` and `https://` schemes and writes strictly into your configured vault attachments folder.
- **Hardened Optional Remote Server**: When explicitly enabled, binds to `127.0.0.1:7878` (loopback only, never `0.0.0.0` by default) and requires 24-character cryptographically random expiring tokens on every `/dl/<token>` and `/portal/<token>` route.

---

## 🌐 Optional: Remote Access over SSH & Cloudflare Tunnel

> **Completely optional and OFF by default.** You only need this section if you host your vault on a server/homelab and want to access it over SSH with browser/CLI file downloads & uploads.

1. **Enable inside Orbit KB**: Press **`6`** (`6 Remote`), then press **`E`** to start or stop the optional HTTP File Transfer server live. From that tab you can also configure:
   - `[B]` Local bind address (default `127.0.0.1:7878`)
   - `[U]` Cloudflare Tunnel public base URL (e.g. `https://kb-dl.yourdomain.com`)
   - `[O]` OSC 52 SSH clipboard copy (copies links straight to your laptop clipboard over SSH/`tmux`)
   - `[H]` Optional SSH host hint
2. **Or start directly with `--remote` inside `tmux`**:
   ```bash
   tmux new -s brain
   orbit-kb --remote ~/SecondBrain --bind 127.0.0.1:7878 --public-url https://kb-dl.yourdomain.com
   ```
3. **Example Cloudflare Tunnel config (`~/.cloudflared/config.yml`)**:
   ```yaml
   tunnel: <YOUR-TUNNEL-UUID>
   credentials-file: /home/user/.cloudflared/<YOUR-TUNNEL-UUID>.json

   ingress:
     - hostname: ssh-kb.yourdomain.com
       service: ssh://localhost:22
     - hostname: kb-dl.yourdomain.com
       service: http://127.0.0.1:7878
     - service: http_status:404
   ```
   *(Pair `kb-dl.yourdomain.com` with Cloudflare Access for an extra authentication layer if desired.)*
4. **Transferring files when enabled**:
   - Press **`d`** on any file or folder to mint a signed expiring download URL (auto-copied via OSC 52).
   - Press **`Z`** in `6 Remote` to generate a full vault `.zip` download link.
   - Press **`P`** in `6 Remote` to copy your private Browser Upload/Download Portal URL.

---

## 🛠 Development & Releases

```bash
# Run unit & end-to-end integration tests
cargo test --all-targets

# Build optimized release binary
cargo build --release

# Preview any TUI tab headlessly in stdout
cargo run -- snapshot ./demo-vault --tab mindmap --width 124 --height 32
cargo run -- snapshot ./demo-vault --tab graph --width 124 --height 32
cargo run -- snapshot ./demo-vault --tab canvas --width 124 --height 32
```

### Publishing a New Release
Pushing a semantic version tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which cross-compiles macOS (ARM64 + Intel) and Linux (`x86_64` + `arm64`) binaries, computes `checksums.txt`, and publishes a GitHub Release automatically:

```bash
git tag v0.2.0
git push origin v0.2.0
```

---

## 📄 License

Licensed under the [MIT License](LICENSE).

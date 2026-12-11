use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use ratatui::layout::Rect;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use tokio::sync::mpsc;

use crate::base::{BaseSpec, BaseViewKind, EvaluatedBaseView, evaluate_base_view, parse_base_yaml};
use crate::config::{
    AppConfig, DirEntryInfo, VaultChoice, complete_directory_path, discover_obsidian_vaults,
    expand_tilde, list_subdirectories,
};
use crate::editor::{EditorMode, TextEditor};
use crate::launcher::install_self;
use crate::markdown::tables::format_markdown_tables;
use crate::markdown::{
    ImageSizeHint, ParsedDocument, parse_markdown_document, toggle_task_on_line,
};
use crate::mindmap::canvas::CanvasDoc;
use crate::mindmap::graph::{GraphOptions, KnowledgeGraph};
use crate::mindmap::edit::{self as mind_edit, EditTarget};
use crate::mindmap::linkmap::{LinkMap, build_link_map};
use crate::mindmap::tree::{
    MindSide, PositionedMindNode, build_note_mind_tree, layout_mind_tree_fit, next_fold_to_fit,
};
use crate::mindmap::{GraphLayoutMode, MindDensity, MindMapLayout, MindMapSubMode, MindStyle};
use crate::seed::{VaultTemplate, create_orbit_vault, import_vault_into_orbit};
use crate::theme::{IconSet, Theme};
use crate::todo::{TodoActivityEntry, TodoDoc, TodoFilter, TodoItem};
use crate::transfer::{
    ShareEntry, TransferEvent, TransferRegistry, copy_to_system_clipboard, spawn_transfer_server,
    spawn_url_fetch,
};
use crate::ui::note_view::render_parsed_document;
use crate::update::{UpdateStatus, check_latest_release};
use crate::vault::preview::{FilePreview, load_non_md_preview};
use crate::vault::{
    FileKind, TextEncoding, VaultIndex, describe_io_error, looks_like_text_file, read_text_file,
};
use crate::yaml::{YamlValue, extract_frontmatter, replace_frontmatter};

/// Shown whenever the editor is in Vim NORMAL mode and a key would otherwise do nothing.
const NORMAL_MODE_HINT: &str = "press i to type · Esc saves & closes · Vim keys can be turned off in 6 Settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Vault,
    Note,
    Todos,
    Bases,
    MindMap,
    Settings,
    Transfers,
}

impl ActiveTab {
    pub const ALL: [ActiveTab; 7] = [
        ActiveTab::Vault,
        ActiveTab::Note,
        ActiveTab::Todos,
        ActiveTab::Bases,
        ActiveTab::MindMap,
        ActiveTab::Settings,
        ActiveTab::Transfers,
    ];

    pub fn index(self) -> usize {
        match self {
            ActiveTab::Vault => 0,
            ActiveTab::Note => 1,
            ActiveTab::Todos => 2,
            ActiveTab::Bases => 3,
            ActiveTab::MindMap => 4,
            ActiveTab::Settings => 5,
            ActiveTab::Transfers => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ActiveTab::Vault => "1 Vault",
            ActiveTab::Note => "2 Note",
            ActiveTab::Todos => "3 Todos",
            ActiveTab::Bases => "4 Bases",
            ActiveTab::MindMap => "5 Mind Map",
            ActiveTab::Settings => "6 Settings",
            ActiveTab::Transfers => "7 Remote",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ModalOverlay {
    None,
    Help,
    /// A scrollable report (`:doctor`): each line with the severity that colours it.
    Report {
        title: String,
        lines: Vec<(crate::vault::editability::Severity, String)>,
        scroll: usize,
    },
    FuzzySearch {
        query: String,
        selected: usize,
        results: Vec<SearchHit>,
    },
    ImagePicker {
        query: String,
        selected: usize,
        size: Option<ImageSizeHint>,
        use_markdown_syntax: bool,
    },
    CommandPrompt {
        input: String,
    },
    InputDialog {
        title: String,
        prompt: String,
        value: String,
        action: InputAction,
    },
    PropertyEditor {
        entries: Vec<(String, String)>,
        selected: usize,
        editing_key: bool,
        editing_active: bool,
    },
    SharePopup {
        entry: ShareEntry,
        direct_url: String,
        portal_url: String,
        copied_osc52: bool,
    },
    VaultPicker(VaultHubState),
    UpdateDialog {
        current: String,
        latest: String,
        release_url: String,
        release_notes: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultHubMode {
    Library,
    CreateNew,
    AddOrImport,
    BrowseDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowsePurpose {
    AddOrImportSource,
    CreateNewParent,
}

#[derive(Debug, Clone)]
pub struct VaultHubState {
    pub mode: VaultHubMode,
    pub is_first_run: bool,
    pub detected: Vec<VaultChoice>,
    pub selected: usize,
    // Create New Standalone Orbit Vault
    pub new_name: String,
    pub new_parent: String,
    pub new_template: VaultTemplate,
    pub new_field: usize, // 0 = name, 1 = parent dir, 2 = template
    // Add Existing Folder or Bring Into Orbit (Import Copy)
    pub source_path: String,
    pub display_name: String,
    pub import_into_orbit: bool,
    pub keep_obsidian_meta: bool,
    pub add_field: usize, // 0 = link/import mode, 1 = source path, 2 = display name, 3 = keep .obsidian
    // Interactive Filesystem Folder Browser
    pub browse_dir: PathBuf,
    pub browse_entries: Vec<DirEntryInfo>,
    pub browse_selected: usize,
    pub browse_purpose: BrowsePurpose,
    // Inline status / validation message (message, is_error)
    pub feedback: Option<(String, bool)>,
}

impl VaultHubState {
    pub fn new(vaults_home: &PathBuf, is_first_run: bool) -> Self {
        let detected = discover_obsidian_vaults();
        let browse_dir = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let browse_entries = list_subdirectories(&browse_dir);
        Self {
            mode: VaultHubMode::Library,
            is_first_run,
            detected,
            selected: 0,
            new_name: String::new(),
            new_parent: format_path_with_tilde(vaults_home),
            new_template: VaultTemplate::Clean,
            new_field: 0,
            source_path: String::new(),
            display_name: String::new(),
            import_into_orbit: false,
            keep_obsidian_meta: false,
            add_field: 1,
            browse_dir,
            browse_entries,
            browse_selected: 0,
            browse_purpose: BrowsePurpose::AddOrImportSource,
            feedback: None,
        }
    }

    pub fn refresh_detected(&mut self) {
        self.detected = discover_obsidian_vaults();
        if self.selected >= self.detected.len() {
            self.selected = self.detected.len().saturating_sub(1);
        }
    }

    pub fn enter_browser(&mut self, start_dir: PathBuf, purpose: BrowsePurpose) {
        let dir = if start_dir.is_dir() {
            start_dir
        } else {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
        };
        self.browse_dir = dir;
        self.browse_entries = list_subdirectories(&self.browse_dir);
        self.browse_selected = 0;
        self.browse_purpose = purpose;
        self.feedback = None;
        self.mode = VaultHubMode::BrowseDir;
    }

    pub fn navigate_browser(&mut self, dir: PathBuf) {
        if dir.is_dir() {
            self.browse_dir = dir;
            self.browse_entries = list_subdirectories(&self.browse_dir);
            self.browse_selected = 0;
        }
    }

    pub fn resolved_new_vault_path(&self) -> PathBuf {
        let parent = expand_tilde(&self.new_parent);
        let folder = sanitize_vault_folder_name(&self.new_name);
        parent.join(folder)
    }

    pub fn resolved_import_dest_path(&self, vaults_home: &PathBuf) -> PathBuf {
        let fallback_name = expand_tilde(&self.source_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported-Vault")
            .to_string();
        let chosen_name = if self.display_name.trim().is_empty() {
            fallback_name
        } else {
            self.display_name.trim().to_string()
        };
        vaults_home.join(sanitize_vault_folder_name(&chosen_name))
    }
}

pub fn format_path_with_tilde(path: &std::path::Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if path == home {
            return "~".to_string();
        }
        if let Ok(rel) = path.strip_prefix(&home) {
            let sep = if cfg!(windows) { "\\" } else { "/" };
            return format!("~{}{}", sep, rel.display());
        }
    }
    path.display().to_string()
}

pub fn sanitize_vault_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "My Orbit Vault".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Size and scroll of the heading mind map panel, recorded while drawing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MindViewport {
    pub width: u16,
    pub height: u16,
    pub scroll: (i32, i32),
    pub extent: (i32, i32),
}

/// Which mind map edit dialog to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindEditKind {
    AddChild,
    AddSibling,
    Rename,
}

#[derive(Debug, Clone)]
pub enum InputAction {
    NewNote,
    NewFolder,
    NewTodo,
    AddTodoItem { file_rel: String },
    EditTodoItem { file_rel: String, item_idx: usize },
    NewBase,
    NewCanvas,
    RenameFile(String),
    FetchUrl,
    SetPublicUrl,
    SetBindAddr,
    SetSshHost,
    SetDailyFolder,
    SetAttachmentsFolder,
    AddCanvasNode,
    AddCanvasFileNode,
    EditCanvasNode(usize),
    MindAddChild(EditTarget),
    MindAddSibling(EditTarget),
    MindRename(EditTarget),
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub rel_path: String,
    pub title: String,
    pub subtitle: String,
    pub score: i64,
    pub line: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ClickRegion {
    pub rect: Rect,
    pub target: ClickTarget,
}

#[derive(Debug, Clone)]
pub enum ClickTarget {
    SwitchTab(ActiveTab),
    NavigateBack,
    NavigateForward,
    FollowWikiLink {
        target: String,
        subpath: Option<String>,
    },
    ToggleTaskLine(usize),
    JumpToNoteLine(usize),
    OpenFile(String),
    TreeRow(usize),
    SelectTodoList(usize),
    SelectTodoRow(usize),
    ToggleTodoItem {
        file_rel: String,
        item_idx: usize,
    },
    SetTodoFilter(TodoFilter),
    ToggleTodoLog,
    CreateNewTodo,
    AddTodoItem,
    SelectBaseFile(usize),
    SelectBaseView(usize),
    CycleBaseLayout,
    OpenBaseRow(usize),
    SwitchMindMode(MindMapSubMode),
    SelectMindNode(usize),
    SelectGraphNode(usize),
    SelectLinkNode(usize),
    SelectCanvasNode(usize),
    EditorPosition {
        row: usize,
        col: usize,
    },
    TransferFileRow(usize),
    ToggleRemoteServer,
    SettingRow(usize),
    SelectTheme(String),
    TriggerUpdateAction,
    TriggerInstallLauncher,
}

#[derive(Debug, Clone)]
pub struct VisibleTodoRow {
    pub file_rel: String,
    pub list_title: String,
    pub item_idx: usize,
    pub item: TodoItem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyPane {
    pub rect: Rect,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: (u16, u16),
    pub focus: (u16, u16),
    pub active_drag: bool,
    pub pane: Option<Rect>,
}

impl TextSelection {
    /// Return `((start_col, start_row), (end_col, end_row))` sorted in reading order.
    pub fn normalized(&self) -> ((u16, u16), (u16, u16)) {
        if (self.anchor.1, self.anchor.0) <= (self.focus.1, self.focus.0) {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn is_non_empty(&self) -> bool {
        self.anchor != self.focus
    }

    /// Check whether screen cell `(col, row)` falls inside this pane-aware selection.
    pub fn contains_cell(&self, col: u16, row: u16) -> bool {
        let ((sc, sr), (ec, er)) = self.normalized();
        if row < sr || row > er {
            return false;
        }
        let (min_c, max_c) = if let Some(p) = self.pane {
            (p.x, p.x.saturating_add(p.width).saturating_sub(1))
        } else {
            (0, u16::MAX)
        };
        if col < min_c || col > max_c {
            return false;
        }
        if sr == er {
            col >= sc && col <= ec
        } else if row == sr {
            col >= sc
        } else if row == er {
            col <= ec
        } else {
            true
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScreenSnapshot {
    pub width: u16,
    pub height: u16,
    pub rows: Vec<Vec<String>>,
}

impl ScreenSnapshot {
    pub fn capture_from_buffer(&mut self, buf: &ratatui::buffer::Buffer) {
        let area = *buf.area();
        self.width = area.width;
        self.height = area.height;
        self.rows.clear();
        self.rows.reserve(area.height as usize);
        for y in 0..area.height {
            let mut row = Vec::with_capacity(area.width as usize);
            for x in 0..area.width {
                let sym = buf
                    .cell((area.x + x, area.y + y))
                    .map(|c| c.symbol().to_string())
                    .unwrap_or_else(|| " ".to_string());
                row.push(sym);
            }
            self.rows.push(row);
        }
    }

    /// Extract the exact rendered text inside a `TextSelection` (clamped to its pane if any).
    pub fn extract_selection(&self, sel: &TextSelection) -> String {
        if self.rows.is_empty() || self.width == 0 {
            return String::new();
        }
        let ((sc, sr), (ec, er)) = sel.normalized();
        let (pane_left, pane_right_incl) = if let Some(p) = sel.pane {
            let l = p.x.min(self.width.saturating_sub(1));
            let r = p
                .x
                .saturating_add(p.width)
                .saturating_sub(1)
                .min(self.width.saturating_sub(1));
            (l, r)
        } else {
            (0, self.width.saturating_sub(1))
        };

        let mut lines = Vec::new();
        for row_idx in sr..=er.min(self.height.saturating_sub(1)) {
            let Some(row_cells) = self.rows.get(row_idx as usize) else {
                continue;
            };
            let (col_start, col_end) = if sr == er {
                (sc.max(pane_left), ec.min(pane_right_incl))
            } else if row_idx == sr {
                (sc.max(pane_left), pane_right_incl)
            } else if row_idx == er {
                (pane_left, ec.min(pane_right_incl))
            } else {
                (pane_left, pane_right_incl)
            };
            if col_start > col_end {
                lines.push(String::new());
                continue;
            }
            let mut line = String::new();
            for col in col_start..=col_end {
                if let Some(sym) = row_cells.get(col as usize) {
                    line.push_str(sym);
                }
            }
            lines.push(line.trim_end().to_string());
        }

        // Trim trailing completely-blank lines while preserving intentional internal spacing
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Extract all visible on-screen text inside `rect`, trimming trailing whitespace cleanly.
    pub fn extract_rect(&self, rect: Rect) -> String {
        if self.rows.is_empty() || rect.width == 0 || rect.height == 0 {
            return String::new();
        }
        let x1 = rect.x.min(self.width);
        let x2 = rect.x.saturating_add(rect.width).min(self.width);
        let y1 = rect.y.min(self.height);
        let y2 = rect.y.saturating_add(rect.height).min(self.height);
        let mut lines = Vec::new();
        for y in y1..y2 {
            let Some(row_cells) = self.rows.get(y as usize) else {
                continue;
            };
            let mut line = String::new();
            for x in x1..x2 {
                if let Some(sym) = row_cells.get(x as usize) {
                    line.push_str(sym);
                }
            }
            lines.push(line.trim_end().to_string());
        }
        while lines.first().is_some_and(|l| l.is_empty()) {
            lines.remove(0);
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}

pub struct App {
    pub should_quit: bool,
    pub pending_external_editor: Option<(PathBuf, usize)>,
    pub pending_self_update: bool,
    pub update_status: UpdateStatus,
    pub config: AppConfig,
    pub theme: Theme,
    pub vault: VaultIndex,
    pub tab: ActiveTab,
    pub modal: ModalOverlay,
    pub status_msg: String,
    pub click_regions: RefCell<Vec<ClickRegion>>,
    pub copy_panes: RefCell<Vec<CopyPane>>,
    pub last_screen: RefCell<ScreenSnapshot>,
    pub mouse_down_pos: Option<(u16, u16)>,
    pub selection: Option<TextSelection>,

    // Vault tab state
    pub tree_cursor: usize,
    pub tree_filter: String,
    pub filtering_tree: bool,
    pub preview_scroll: u16,
    pub cached_non_md_preview: Option<(String, FilePreview)>,

    // Active Note & History state
    pub active_file: Option<String>,
    pub parsed_note: Option<ParsedDocument>,
    pub note_scroll: u16,
    pub selected_link_idx: usize,
    pub selected_backlink_idx: usize,
    pub nav_back_stack: Vec<String>,
    pub nav_forward_stack: Vec<String>,
    pub editor: Option<TextEditor>,

    // Todos tab state
    pub todo_docs: Vec<(String, TodoDoc)>,
    /// `0` = All Vault Todos, `1..=todo_docs.len()` = specific `.todo` list
    pub selected_todo_list_idx: usize,
    pub todo_item_cursor: usize,
    pub todo_filter: TodoFilter,
    pub todo_show_log: bool,

    // Bases tab state
    pub selected_base_idx: usize,
    pub active_base_spec: Option<(String, BaseSpec)>,
    pub base_view_idx: usize,
    pub base_kind_override: Option<BaseViewKind>,
    pub base_row_cursor: usize,
    pub base_col_cursor: usize,
    pub evaluated_base: Option<EvaluatedBaseView>,

    // Mind Map / Graph / Canvas state
    pub mind_mode: MindMapSubMode,
    pub mind_layout: MindMapLayout,
    pub mind_style: MindStyle,
    /// Focus-mode stack of node ids (last = branch currently shown as the map's center).
    pub mind_focus: Vec<usize>,
    /// Labels from the note root down to (not including) the focused branch.
    pub mind_focus_trail: Vec<String>,
    /// Show the right-hand node inspector panel when there is room.
    pub mind_inspector: bool,
    /// Layout actually used for the current map (resolves `Auto`).
    pub mind_effective_layout: MindMapLayout,
    /// Label density the current layout settled on (roomiest that fits).
    pub mind_effective_density: MindDensity,
    /// Panel size the current layout was computed for.
    pub mind_layout_view: (u16, u16),
    /// Map panel geometry from the last frame (used for auto-fit and the minimap).
    pub mind_viewport: std::cell::Cell<MindViewport>,
    /// Fold deeper branches to fit the panel once the note's first frame has been drawn.
    pub mind_autofit_pending: bool,
    pub mind_include_bullets: bool,
    pub mind_collapsed: HashSet<usize>,
    pub mind_nodes: Vec<PositionedMindNode>,
    pub mind_selected_idx: usize,
    pub mind_pan: (i32, i32),

    pub graph: Option<KnowledgeGraph>,
    pub graph_local_mode: bool,
    pub graph_hops: usize,
    pub graph_layout: GraphLayoutMode,
    pub graph_show_orphans: bool,
    pub graph_show_tags: bool,
    pub graph_filter: String,
    pub graph_filtering: bool,
    pub graph_selected_idx: usize,
    pub graph_zoom: f64,
    pub graph_pan: (f64, f64),
    /// Link Map (the graph's default local view): the neighbourhood as a mind map.
    pub link_map: Option<LinkMap>,
    pub link_nodes: Vec<PositionedMindNode>,
    pub link_collapsed: HashSet<usize>,
    pub link_selected: usize,
    pub link_pan: (i32, i32),
    pub link_viewport: std::cell::Cell<MindViewport>,
    pub link_layout_view: (u16, u16),
    pub link_autofit_pending: bool,
    /// Note the link map was last built around (re-centering resets folds and selection).
    pub link_center: Option<String>,

    pub selected_canvas_idx: usize,
    pub active_canvas: Option<(String, CanvasDoc)>,
    pub canvas_selected_node: usize,
    pub canvas_link_source: Option<usize>,
    pub canvas_pan: (f64, f64),
    pub canvas_zoom: f64,

    // Transfers tab state
    pub transfer_reg: TransferRegistry,
    pub transfer_rx: mpsc::UnboundedReceiver<TransferEvent>,
    pub transfer_file_cursor: usize,
    pub transfer_share_cursor: usize,
    pub transfer_focus_shares: bool,

    // Settings tab state
    pub settings_cursor: usize,
}

impl App {
    pub fn new(
        vault: VaultIndex,
        config: AppConfig,
        transfer_reg: TransferRegistry,
        transfer_rx: mpsc::UnboundedReceiver<TransferEvent>,
    ) -> Self {
        let theme = Theme::by_name(&config.theme);
        let mut app = Self {
            should_quit: false,
            pending_external_editor: None,
            pending_self_update: false,
            update_status: UpdateStatus::Idle,
            config,
            theme,
            vault,
            tab: ActiveTab::Vault,
            modal: ModalOverlay::None,
            status_msg: String::from(
                "Welcome to Orbit KB — [V] switch vault · / search · : commands · ? help",
            ),
            click_regions: RefCell::new(Vec::new()),
            copy_panes: RefCell::new(Vec::new()),
            last_screen: RefCell::new(ScreenSnapshot::default()),
            mouse_down_pos: None,
            selection: None,
            tree_cursor: 0,
            tree_filter: String::new(),
            filtering_tree: false,
            preview_scroll: 0,
            cached_non_md_preview: None,
            active_file: None,
            parsed_note: None,
            note_scroll: 0,
            selected_link_idx: 0,
            selected_backlink_idx: 0,
            nav_back_stack: Vec::new(),
            nav_forward_stack: Vec::new(),
            editor: None,
            todo_docs: Vec::new(),
            selected_todo_list_idx: 0,
            todo_item_cursor: 0,
            todo_filter: TodoFilter::All,
            todo_show_log: true,
            selected_base_idx: 0,
            active_base_spec: None,
            base_view_idx: 0,
            base_kind_override: None,
            base_row_cursor: 0,
            base_col_cursor: 0,
            evaluated_base: None,
            mind_mode: MindMapSubMode::HeadingTree,
            mind_layout: MindMapLayout::Auto,
            mind_style: MindStyle::Organic,
            mind_focus: Vec::new(),
            mind_focus_trail: Vec::new(),
            mind_inspector: true,
            mind_effective_layout: MindMapLayout::Radial,
            mind_effective_density: MindDensity::Normal,
            mind_layout_view: (0, 0),
            mind_viewport: std::cell::Cell::new(MindViewport::default()),
            mind_autofit_pending: true,
            mind_include_bullets: true,
            mind_collapsed: HashSet::new(),
            mind_nodes: Vec::new(),
            mind_selected_idx: 0,
            mind_pan: (0, 0),
            graph: None,
            graph_local_mode: true,
            graph_hops: 2,
            graph_layout: GraphLayoutMode::LinkMap,
            graph_show_orphans: true,
            graph_show_tags: false,
            graph_filter: String::new(),
            graph_filtering: false,
            graph_selected_idx: 0,
            graph_zoom: 1.0,
            graph_pan: (0.0, 0.0),
            link_map: None,
            link_nodes: Vec::new(),
            link_collapsed: HashSet::new(),
            link_selected: 0,
            link_pan: (0, 0),
            link_viewport: std::cell::Cell::new(MindViewport::default()),
            link_layout_view: (0, 0),
            link_autofit_pending: true,
            link_center: None,
            selected_canvas_idx: 0,
            active_canvas: None,
            canvas_selected_node: 0,
            canvas_link_source: None,
            canvas_pan: (0.0, 0.0),
            canvas_zoom: 1.0,
            transfer_reg,
            transfer_rx,
            transfer_file_cursor: 0,
            transfer_share_cursor: 0,
            transfer_focus_shares: false,
            settings_cursor: 0,
        };

        // Pre-select Home / Welcome note or first Markdown note
        let initial_note = app
            .vault
            .notes
            .keys()
            .find(|k| {
                let lower = k.to_ascii_lowercase();
                !lower.contains('/') && (lower.contains("home") || lower.contains("welcome"))
            })
            .or_else(|| {
                app.vault
                    .notes
                    .keys()
                    .find(|k| k.to_ascii_lowercase().contains("welcome"))
            })
            .cloned()
            .or_else(|| app.vault.notes.keys().next().cloned());
        if let Some(rel) = initial_note {
            app.load_file(&rel, false);
        }
        app.refresh_todos_state();
        app.refresh_bases_state();
        app.refresh_canvas_state();
        app.refresh_mindmap_and_graph();
        app.warn_unsavable_files();
        app
    }

    pub fn clear_click_regions(&self) {
        self.click_regions.borrow_mut().clear();
        self.copy_panes.borrow_mut().clear();
    }

    pub fn register_click_region(&self, rect: Rect, target: ClickTarget) {
        if rect.width > 0 && rect.height > 0 {
            self.click_regions
                .borrow_mut()
                .push(ClickRegion { rect, target });
        }
    }

    pub fn register_copy_pane(&self, rect: Rect, is_primary: bool) {
        if rect.width > 0 && rect.height > 0 {
            self.copy_panes
                .borrow_mut()
                .push(CopyPane { rect, is_primary });
        }
    }

    pub fn capture_screen_buffer(&self, buf: &ratatui::buffer::Buffer) {
        self.last_screen.borrow_mut().capture_from_buffer(buf);
    }

    fn pane_at(&self, col: u16, row: u16) -> Option<Rect> {
        self.copy_panes
            .borrow()
            .iter()
            .rev()
            .find(|p| {
                col >= p.rect.x
                    && col < p.rect.x.saturating_add(p.rect.width)
                    && row >= p.rect.y
                    && row < p.rect.y.saturating_add(p.rect.height)
            })
            .map(|p| p.rect)
    }

    fn primary_copy_pane(&self) -> Option<Rect> {
        let panes = self.copy_panes.borrow();
        panes
            .iter()
            .rev()
            .find(|p| p.is_primary)
            .or_else(|| panes.last())
            .map(|p| p.rect)
    }

    pub fn perform_clipboard_copy(&mut self, text: &str, label: &str) {
        if text.is_empty() {
            self.status_msg = "Nothing to copy.".to_string();
            return;
        }
        let line_count = text.lines().count().max(1);
        let char_count = text.chars().count();
        match copy_to_system_clipboard(text, self.config.server.osc52_clipboard) {
            Ok(backend) => {
                self.status_msg = format!(
                    "✓ Copied {} ({} chars, {} line{}) via {}",
                    label,
                    char_count,
                    line_count,
                    if line_count == 1 { "" } else { "s" },
                    backend
                );
            }
            Err(e) => {
                self.status_msg = format!("Clipboard error: {}", e);
            }
        }
    }

    /// Copy the active mouse drag selection (if any), else copy the currently visible primary pane as displayed on screen!
    pub fn copy_selection_or_visible(&mut self) {
        if let Some(sel) = self.selection {
            if sel.is_non_empty() {
                let text = self.last_screen.borrow().extract_selection(&sel);
                self.perform_clipboard_copy(&text, "selection");
                return;
            }
        }
        if let Some(rect) = self.primary_copy_pane() {
            let text = self.last_screen.borrow().extract_rect(rect);
            self.perform_clipboard_copy(&text, "visible view");
        } else {
            let snap = self.last_screen.borrow();
            let full = Rect::new(0, 0, snap.width, snap.height);
            let text = snap.extract_rect(full);
            drop(snap);
            self.perform_clipboard_copy(&text, "screen");
        }
    }

    /// Build the exact full rendered text of the active view as it appears on screen!
    pub fn render_all_as_displayed(&self) -> (&'static str, String) {
        if let Some(ed) = &self.editor {
            return ("entire editor buffer", ed.text());
        }

        if matches!(self.tab, ActiveTab::Note | ActiveTab::Vault) {
            if let Some(doc) = &self.parsed_note {
                let render_w = self
                    .primary_copy_pane()
                    .map(|r| r.width.saturating_sub(2) as usize)
                    .unwrap_or(84)
                    .max(40);
                let mut lc = 0usize;
                let lines = render_parsed_document(
                    doc,
                    render_w,
                    &self.theme,
                    self.config.border_style,
                    &self.icons(),
                    &self.vault,
                    None,
                    &mut lc,
                    0,
                );
                let mut rendered_rows: Vec<String> = lines
                    .into_iter()
                    .map(|line| {
                        let s: String = line
                            .spans
                            .into_iter()
                            .map(|sp| sp.content.into_owned())
                            .collect();
                        s.trim_end().to_string()
                    })
                    .collect();
                while rendered_rows.first().is_some_and(|l| l.is_empty()) {
                    rendered_rows.remove(0);
                }
                while rendered_rows.last().is_some_and(|l| l.is_empty()) {
                    rendered_rows.pop();
                }
                return ("all rendered note content", rendered_rows.join("\n"));
            }
        }

        if let Some(rect) = self.primary_copy_pane() {
            (
                "all visible view content",
                self.last_screen.borrow().extract_rect(rect),
            )
        } else {
            let snap = self.last_screen.borrow();
            let full = Rect::new(0, 0, snap.width, snap.height);
            ("entire screen", snap.extract_rect(full))
        }
    }

    /// Copy ALL content of the active document/view exactly as it appears on screen!
    pub fn copy_all_as_displayed(&mut self) {
        let (label, text) = self.render_all_as_displayed();
        self.perform_clipboard_copy(&text, label);
    }

    pub fn icons(&self) -> IconSet {
        self.config.icon_set.icons()
    }

    pub fn drain_transfer_events(&mut self) {
        while let Ok(ev) = self.transfer_rx.try_recv() {
            match ev {
                TransferEvent::ServerStarted { bound_addr } => {
                    self.status_msg = format!(
                        "⚡ Remote/SSH transfer server online at {}",
                        self.config.effective_base_url(Some(&bound_addr))
                    );
                }
                TransferEvent::ServerStopped => {
                    self.status_msg = "Remote/SSH transfer server stopped (local-only mode).".to_string();
                }
                TransferEvent::ServerFailed { error } => {
                    self.status_msg = format!("Transfer server warning: {}", error);
                }
                TransferEvent::FileDownloaded { rel_path, count } => {
                    self.status_msg = format!("⇩ Downloaded '{}' ({}x)", rel_path, count);
                }
                TransferEvent::FileUploaded {
                    rel_path,
                    size_bytes,
                } => {
                    let _ = self.vault.rescan();
                    self.status_msg =
                        format!("⇧ Uploaded '{}' ({} bytes) into vault!", rel_path, size_bytes);
                }
                TransferEvent::FetchSuccess {
                    rel_path,
                    size_bytes,
                } => {
                    let _ = self.vault.rescan();
                    self.status_msg =
                        format!("⇩ Fetched '{}' ({} bytes) into vault!", rel_path, size_bytes);
                }
                TransferEvent::FetchError { url, error } => {
                    self.status_msg = format!("Fetch failed for {}: {}", url, error);
                }
                TransferEvent::UpdateCheckResult { status, is_startup } => {
                    if let UpdateStatus::Available {
                        ref latest,
                        ref url,
                        ref notes,
                    } = status
                    {
                        self.status_msg = format!(
                            "✦ Orbit KB v{} available! Press [u] or open Settings to update.",
                            latest
                        );
                        if matches!(self.modal, ModalOverlay::None) {
                            self.modal = ModalOverlay::UpdateDialog {
                                current: crate::update::CURRENT_VERSION.to_string(),
                                latest: latest.clone(),
                                release_url: url.clone(),
                                release_notes: notes.clone(),
                            };
                        }
                    } else if !is_startup {
                        self.status_msg = format!("Updater: {}", status.summary());
                    }
                    self.update_status = status;
                }
            }
        }
    }

    pub fn spawn_startup_update_check(&mut self) {
        if !self.config.auto_check_updates {
            return;
        }
        self.update_status = UpdateStatus::Checking;
        let repo = self.config.effective_update_repo();
        let tx = self.transfer_reg.event_tx.clone();
        tokio::spawn(async move {
            let res = check_latest_release(&repo).await;
            let _ = tx.send(TransferEvent::UpdateCheckResult {
                status: res,
                is_startup: true,
            });
        });
    }

    pub fn trigger_update_action(&mut self) {
        if let UpdateStatus::Available {
            latest,
            url,
            notes,
        } = &self.update_status
        {
            self.modal = ModalOverlay::UpdateDialog {
                current: crate::update::CURRENT_VERSION.to_string(),
                latest: latest.clone(),
                release_url: url.clone(),
                release_notes: notes.clone(),
            };
            return;
        }
        self.update_status = UpdateStatus::Checking;
        self.status_msg = "Checking GitHub Releases for Orbit KB updates...".to_string();
        let repo = self.config.effective_update_repo();
        let tx = self.transfer_reg.event_tx.clone();
        tokio::spawn(async move {
            let res = check_latest_release(&repo).await;
            let _ = tx.send(TransferEvent::UpdateCheckResult {
                status: res,
                is_startup: false,
            });
        });
    }

    pub fn trigger_install_launcher(&mut self) {
        match install_self(false) {
            Ok(report) => {
                let app_note = report
                    .app_launcher_path
                    .map(|p| format!(" + {}", p.display()))
                    .unwrap_or_default();
                self.status_msg = format!(
                    "✓ Installed `orbit` & `orbit-kb` to {}{}",
                    report.binary_path.display(),
                    app_note
                );
            }
            Err(e) => {
                self.status_msg = format!("Launcher install failed: {}", e);
            }
        }
    }

    pub fn load_file(&mut self, rel_path: &str, push_history: bool) {
        if push_history {
            if let Some(prev) = &self.active_file {
                if prev != rel_path {
                    self.nav_back_stack.push(prev.clone());
                    self.nav_forward_stack.clear();
                }
            }
        }

        let Some(vf) = self.vault.files.iter().find(|f| f.rel_path == rel_path).cloned() else {
            return;
        };

        self.active_file = Some(rel_path.to_string());
        self.note_scroll = 0;
        self.preview_scroll = 0;
        self.selected_link_idx = 0;
        self.selected_backlink_idx = 0;

        match vf.kind {
            FileKind::Markdown => {
                if let Some(note) = self.vault.notes.get(rel_path) {
                    self.parsed_note = Some(parse_markdown_document(&note.raw_content));
                }
                self.mind_collapsed.clear();
                self.mind_focus.clear();
                self.mind_autofit_pending = true;
                self.mind_selected_idx = 0;
                self.mind_pan = (0, 0);
                self.refresh_mindmap_and_graph();
            }
            FileKind::Todo => {
                self.refresh_todos_state();
                if let Some(pos) = self
                    .todo_docs
                    .iter()
                    .position(|(p, _)| p == rel_path)
                {
                    self.selected_todo_list_idx = pos + 1;
                    self.todo_item_cursor = 0;
                }
            }
            FileKind::Base => {
                if let Some(pos) = self
                    .vault
                    .base_files()
                    .iter()
                    .position(|b| b.rel_path == rel_path)
                {
                    self.selected_base_idx = pos;
                    self.refresh_bases_state();
                }
            }
            FileKind::Canvas => {
                if let Some(pos) = self
                    .vault
                    .canvas_files()
                    .iter()
                    .position(|c| c.rel_path == rel_path)
                {
                    self.selected_canvas_idx = pos;
                    self.refresh_canvas_state();
                    self.mind_mode = MindMapSubMode::CanvasBoard;
                }
            }
            _ => {
                let prev = load_non_md_preview(&vf.abs_path, 76, 32);
                self.cached_non_md_preview = Some((rel_path.to_string(), prev));
            }
        }
    }

    pub fn open_file_and_switch_tab(&mut self, rel_path: &str, push_history: bool) {
        let kind = self
            .vault
            .files
            .iter()
            .find(|f| f.rel_path == rel_path)
            .map(|f| f.kind);
        self.load_file(rel_path, push_history);
        match kind {
            Some(FileKind::Markdown) => self.tab = ActiveTab::Note,
            Some(FileKind::Todo) => {
                self.refresh_todos_state();
                self.tab = ActiveTab::Todos;
            }
            Some(FileKind::Base) => self.tab = ActiveTab::Bases,
            Some(FileKind::Canvas) => {
                self.mind_mode = MindMapSubMode::CanvasBoard;
                self.tab = ActiveTab::MindMap;
            }
            Some(_) => self.tab = ActiveTab::Vault,
            None => {}
        }
    }

    /// Called after every frame: lets the mind map views react to the panel size they got.
    pub fn after_draw(&mut self) {
        if self.tab != ActiveTab::MindMap {
            return;
        }
        match self.mind_mode {
            MindMapSubMode::HeadingTree => {
                let view = self.mind_viewport.get();
                if view.width == 0 {
                    return;
                }
                // Re-fit when the panel size changed (first frame, terminal resize).
                if self.mind_layout_view != (view.width, view.height) {
                    self.refresh_mindmap();
                }
                if self.mind_autofit_pending {
                    self.mind_autofit_pending = false;
                    self.mind_autofit();
                }
            }
            MindMapSubMode::KnowledgeGraph if self.link_map_active() => {
                let view = self.link_viewport.get();
                if view.width == 0 {
                    return;
                }
                if self.link_layout_view != (view.width, view.height) {
                    self.relayout_link_map();
                }
                if self.link_autofit_pending {
                    self.link_autofit_pending = false;
                    self.link_autofit();
                }
            }
            _ => {}
        }
    }

    /// Fold branches one at a time — always the one reaching furthest out (or, for height, the
    /// deepest branch with the most visible ideas) — until the map fits the panel.
    pub fn mind_autofit(&mut self) {
        let view = self.mind_viewport.get();
        let (vw, vh) = (view.width as i32, view.height as i32);
        if vw == 0 || !self.mind_collapsed.is_empty() || !self.mind_focus.is_empty() {
            return;
        }
        let mut folded = 0usize;
        for _ in 0..256 {
            let Some(Some(id)) = next_fold_to_fit(&self.mind_nodes, vw, vh) else {
                break;
            };
            self.mind_collapsed.insert(id);
            folded += 1;
            self.refresh_mindmap();
        }
        if folded > 0 {
            self.mind_selected_idx = self.mind_nodes.iter().position(|n| n.depth == 0).unwrap_or(0);
            self.status_msg = format!(
                "Folded {} branch{} to fit — Space unfolds · e expands all · z focuses a branch",
                folded,
                if folded == 1 { "" } else { "es" }
            );
        }
    }

    // ------------------------------------------------------------------------
    // Link Map: the graph's neighbourhood view
    // ------------------------------------------------------------------------

    /// The Link Map replaces the scatter graph in the local scope.
    pub fn link_map_active(&self) -> bool {
        self.graph_layout == GraphLayoutMode::LinkMap && self.graph_local_mode
    }

    /// Rebuild the link map around the active file (keeps folds while the center is unchanged).
    pub fn refresh_link_map(&mut self) {
        let Some(center) = self.active_file.clone() else {
            self.link_map = None;
            self.link_nodes.clear();
            return;
        };
        if self.link_center.as_deref() != Some(center.as_str()) {
            self.link_collapsed.clear();
            self.link_selected = 0;
            self.link_pan = (0, 0);
            self.link_autofit_pending = true;
            self.link_center = Some(center.clone());
        }
        self.link_map = build_link_map(&self.vault, &center, self.graph_hops, &self.graph_filter);
        self.relayout_link_map();
    }

    /// Force the next refresh to start the link map fresh (new hops / filter change the ids).
    fn reset_link_map(&mut self) {
        self.link_center = None;
    }

    pub fn relayout_link_map(&mut self) {
        let Some(map) = &self.link_map else {
            self.link_nodes.clear();
            return;
        };
        let view = self.link_viewport.get();
        let (mut nodes, _, _) = layout_mind_tree_fit(
            &map.tree,
            &self.link_collapsed,
            MindMapLayout::Radial,
            self.mind_style,
            (view.width, view.height),
        );
        for n in &mut nodes {
            if let Some(info) = map.info.get(&n.id) {
                n.branch_idx = info.color_group;
            }
        }
        self.link_nodes = nodes;
        self.link_layout_view = (view.width, view.height);
        if self.link_selected >= self.link_nodes.len() {
            self.link_selected = 0;
        }
    }

    pub fn link_autofit(&mut self) {
        let view = self.link_viewport.get();
        let (vw, vh) = (view.width as i32, view.height as i32);
        if vw == 0 || !self.link_collapsed.is_empty() {
            return;
        }
        let mut folded = 0usize;
        for _ in 0..256 {
            let Some(Some(id)) = next_fold_to_fit(&self.link_nodes, vw, vh) else {
                break;
            };
            self.link_collapsed.insert(id);
            folded += 1;
            self.relayout_link_map();
        }
        if folded > 0 {
            self.status_msg = format!(
                "Link Map: folded {} branch{} to fit — Space unfolds · e expands all",
                folded,
                if folded == 1 { "" } else { "es" }
            );
        }
    }

    /// Vault path behind a link map node (`None` for folder groups).
    pub fn link_node_path(&self, idx: usize) -> Option<String> {
        let node = self.link_nodes.get(idx)?;
        self.link_map.as_ref()?.info.get(&node.id)?.rel_path.clone()
    }

    /// Re-center the link map on the selected note (`Enter` / double-click). Other files open.
    pub fn link_travel(&mut self, idx: usize) {
        let Some(node) = self.link_nodes.get(idx).cloned() else {
            return;
        };
        let Some(rel) = self.link_node_path(idx) else {
            // Folder group: toggle it instead.
            self.link_toggle_fold(idx);
            return;
        };
        if node.depth == 0 {
            self.open_file_and_switch_tab(&rel, true);
        } else if self.vault.notes.contains_key(&rel) {
            self.load_file(&rel, true);
            self.status_msg = format!("Link Map → {}  (⌫ back · o open note)", node.label.trim_start_matches(['⇄', '↩', ' ']));
        } else {
            self.open_file_and_switch_tab(&rel, true);
        }
    }

    fn link_toggle_fold(&mut self, idx: usize) {
        if let Some(node) = self.link_nodes.get(idx) {
            if node.has_children {
                let id = node.id;
                if !self.link_collapsed.remove(&id) {
                    self.link_collapsed.insert(id);
                }
                self.relayout_link_map();
                if let Some(pos) = self.link_nodes.iter().position(|n| n.id == id) {
                    self.link_selected = pos;
                }
            }
        }
    }

    /// Go back to the previous note while staying in the current view.
    pub fn navigate_back_in_place(&mut self) {
        if let Some(prev) = self.nav_back_stack.pop() {
            if let Some(cur) = &self.active_file {
                self.nav_forward_stack.push(cur.clone());
            }
            self.load_file(&prev, false);
        } else {
            self.status_msg = "No earlier note in history.".to_string();
        }
    }

    /// Keys for the Link Map; returns false to let the shared graph keys handle the rest.
    fn handle_link_map_key(&mut self, key: KeyEvent) -> bool {
        let len = self.link_nodes.len();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
                if len > 0 {
                    self.link_selected = (self.link_selected + 1) % len;
                    self.link_pan = (0, 0);
                }
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                if len > 0 {
                    self.link_selected = (self.link_selected + len - 1) % len;
                    self.link_pan = (0, 0);
                }
            }
            KeyCode::Char('h') | KeyCode::Left => match map_step(&self.link_nodes, self.link_selected, false) {
                Some(i) => {
                    self.link_selected = i;
                    self.link_pan = (0, 0);
                }
                None => self.link_pan.0 -= 6,
            },
            KeyCode::Char('l') | KeyCode::Right => match map_step(&self.link_nodes, self.link_selected, true) {
                Some(i) => {
                    self.link_selected = i;
                    self.link_pan = (0, 0);
                }
                None => self.link_pan.0 += 6,
            },
            KeyCode::Char('H') => self.link_pan.0 -= 8,
            KeyCode::Char('J') => self.link_pan.1 += 3,
            KeyCode::Char('K') => self.link_pan.1 -= 3,
            KeyCode::Char('0') => self.link_pan = (0, 0),
            KeyCode::Char(' ') => self.link_toggle_fold(self.link_selected),
            KeyCode::Char('e') => {
                if !self.link_collapsed.is_empty() {
                    self.link_collapsed.clear();
                    self.status_msg = "Link Map: expanded all branches".to_string();
                } else if let Some(map) = &self.link_map {
                    let mut ids = Vec::new();
                    map.tree.collect_branch_ids(&mut ids);
                    // Fold each neighbour (keep folder groups open so every neighbour shows).
                    for id in ids {
                        if map.info.get(&id).is_some_and(|i| i.rel_path.is_some()) {
                            self.link_collapsed.insert(id);
                        }
                    }
                    self.status_msg = "Link Map: folded every neighbour".to_string();
                }
                self.link_pan = (0, 0);
                self.relayout_link_map();
            }
            KeyCode::Enter => self.link_travel(self.link_selected),
            KeyCode::Char('o') => {
                if let Some(rel) = self.link_node_path(self.link_selected) {
                    self.open_file_and_switch_tab(&rel, true);
                }
            }
            KeyCode::Backspace => self.navigate_back_in_place(),
            KeyCode::Char('c') => {
                self.mind_style = self.mind_style.toggle();
                self.refresh_mindmap();
                self.relayout_link_map();
                self.status_msg = format!("Map Style → {}", self.mind_style.label());
            }
            KeyCode::Char('p') => {
                self.mind_inspector = !self.mind_inspector;
                self.status_msg = format!(
                    "Inspector → {}",
                    if self.mind_inspector { "Shown" } else { "Hidden" }
                );
            }
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------------------
    // Heading mind map: focus, write-back editing, links
    // ------------------------------------------------------------------------

    fn mind_selected(&self) -> Option<PositionedMindNode> {
        self.mind_nodes.get(self.mind_selected_idx).cloned()
    }

    fn mind_select_line(&mut self, line: usize) -> bool {
        if let Some(pos) = self.mind_nodes.iter().position(|n| n.source_line == line) {
            self.mind_selected_idx = pos;
            self.mind_pan = (0, 0);
            true
        } else {
            false
        }
    }

    /// Show only the selected branch, centered (`z`).
    pub fn mind_focus_selected(&mut self) {
        let Some(node) = self.mind_selected() else {
            return;
        };
        if node.depth == 0 {
            self.status_msg = format!("Already centered on '{}' — Backspace zooms out", node.label);
            return;
        }
        if !node.has_children {
            self.status_msg = format!("'{}' has no sub-ideas to focus on", node.label);
            return;
        }
        self.mind_collapsed.remove(&node.id);
        self.mind_focus.push(node.id);
        self.refresh_mindmap_and_graph();
        self.mind_selected_idx = self.mind_nodes.iter().position(|n| n.id == node.id).unwrap_or(0);
        self.mind_pan = (0, 0);
        self.status_msg = format!("◎ Focus: {} — Backspace to zoom out", node.label);
    }

    /// Leave the innermost focus (`Backspace` / `Z`).
    pub fn mind_unfocus(&mut self) {
        let Some(id) = self.mind_focus.pop() else {
            self.status_msg = "Showing the whole note".to_string();
            return;
        };
        self.refresh_mindmap_and_graph();
        self.mind_selected_idx = self.mind_nodes.iter().position(|n| n.id == id).unwrap_or(0);
        self.mind_pan = (0, 0);
        self.status_msg = if self.mind_focus.is_empty() {
            "Showing the whole note".to_string()
        } else {
            "Zoomed out one level".to_string()
        };
    }

    fn mind_note_raw(&self) -> Option<(String, String)> {
        let rel = self.active_file.clone()?;
        let raw = self.vault.notes.get(&rel)?.raw_content.clone();
        Some((rel, raw))
    }

    /// Open the add/rename dialog for the selected node (`a`, `A`, `r`).
    pub fn mind_open_edit_dialog(&mut self, kind: MindEditKind) {
        let Some(node) = self.mind_selected() else {
            return;
        };
        if node.kind == crate::mindmap::tree::MindNodeKind::Row {
            self.status_msg =
                "Table rows are read-only in the map — edit the table in the note ([e] in 2 Note)."
                    .to_string();
            return;
        }
        if !node.editable {
            self.status_msg =
                "This map comes from a ```mindmap block — edit the block in the note ([e] in 2 Note)."
                    .to_string();
            return;
        }
        let Some((_, raw)) = self.mind_note_raw() else {
            return;
        };
        let target = EditTarget::from(&node);
        let is_root = node.kind == crate::mindmap::tree::MindNodeKind::Root;
        self.modal = match kind {
            MindEditKind::AddChild => ModalOverlay::InputDialog {
                title: "Add Idea".to_string(),
                prompt: format!("New idea under '{}':", node.label),
                value: String::new(),
                action: InputAction::MindAddChild(target),
            },
            MindEditKind::AddSibling if is_root => ModalOverlay::InputDialog {
                title: "Add Idea".to_string(),
                prompt: format!("New main branch for '{}':", node.label),
                value: String::new(),
                action: InputAction::MindAddChild(target),
            },
            MindEditKind::AddSibling => ModalOverlay::InputDialog {
                title: "Add Sibling Idea".to_string(),
                prompt: format!("New idea next to '{}':", node.label),
                value: String::new(),
                action: InputAction::MindAddSibling(target),
            },
            MindEditKind::Rename => {
                let Some(current) = mind_edit::raw_text(&raw, &target) else {
                    self.status_msg = if is_root {
                        "The center is the note itself — rename the note with [r] in 1 Vault."
                            .to_string()
                    } else {
                        "Couldn't read this idea's text from the note.".to_string()
                    };
                    return;
                };
                ModalOverlay::InputDialog {
                    title: "Rename Idea".to_string(),
                    prompt: format!("Rename '{}' to:", node.label),
                    value: current,
                    action: InputAction::MindRename(target),
                }
            }
        };
    }

    /// Tick / untick the selected task (`x`).
    pub fn mind_toggle_selected_task(&mut self) {
        let Some(node) = self.mind_selected() else {
            return;
        };
        if !matches!(node.kind, crate::mindmap::tree::MindNodeKind::Task(_)) {
            self.status_msg = "Select a task (☐) to tick it off".to_string();
            return;
        }
        let line = node.source_line;
        self.mind_apply_edit(|md| mind_edit::toggle_task(md, line), Some(line), None);
    }

    fn mind_apply_insert(&mut self, f: impl FnOnce(&str) -> Option<mind_edit::Inserted>) {
        let Some((_, raw)) = self.mind_note_raw() else {
            return;
        };
        let Some(ins) = f(&raw) else {
            self.status_msg = "Couldn't add that idea to the note.".to_string();
            return;
        };
        let line = ins.line;
        self.mind_apply_edit(move |_| Some(ins.content), Some(line), Some(line));
    }

    /// Save an edited version of the active note and keep the map's folds, focus and selection.
    fn mind_apply_edit(
        &mut self,
        f: impl FnOnce(&str) -> Option<String>,
        select_line: Option<usize>,
        inserted_line: Option<usize>,
    ) {
        let Some((rel, raw)) = self.mind_note_raw() else {
            self.status_msg = "Open a Markdown note to edit its mind map.".to_string();
            return;
        };
        let Some(updated) = f(&raw) else {
            self.status_msg = "Couldn't apply that change to the note.".to_string();
            return;
        };
        if let Err(e) = self.vault.save_text_file(&rel, &updated) {
            self.status_msg = format!("✗ {}", e);
            return;
        }
        let Some(note) = self.vault.notes.get(&rel) else {
            return;
        };
        self.parsed_note = Some(parse_markdown_document(&note.raw_content));
        let tree = build_note_mind_tree(
            note.display_title(),
            &note.raw_content,
            self.mind_include_bullets,
        );

        let mut shown_hint = "";
        if let Some(new_id) = inserted_line.and_then(|l| tree.id_at_line(l)) {
            // Ids follow document order, so every node after the new one moved up by one.
            let shift = |id: usize| if id >= new_id { id + 1 } else { id };
            self.mind_collapsed = self.mind_collapsed.iter().map(|&id| shift(id)).collect();
            for id in &mut self.mind_focus {
                *id = shift(*id);
            }
            // Unfold the branch the idea went into; leave focus if it landed outside it.
            if let Some(path) = tree.path_to(new_id) {
                for n in &path {
                    self.mind_collapsed.remove(&n.id);
                }
                if let Some(&focus) = self.mind_focus.last() {
                    if !path.iter().any(|n| n.id == focus) {
                        self.mind_focus.clear();
                    }
                }
            }
        } else if inserted_line.is_some() && !self.mind_include_bullets {
            shown_hint = " (bullets are hidden — press [d] to show them)";
        }

        self.refresh_mindmap_and_graph();
        if let Some(line) = select_line {
            self.mind_select_line(line);
        }
        self.status_msg = format!("✓ Saved {}{}", rel, shown_hint);
    }

    /// `[[links]]` inside the node's part of the note (whole note for the center).
    pub fn mind_node_links(&self, node: &PositionedMindNode) -> Vec<crate::markdown::wikilinks::WikiLink> {
        let Some((_, raw)) = self.mind_note_raw() else {
            return Vec::new();
        };
        let end = match node.kind {
            crate::mindmap::tree::MindNodeKind::Root | crate::mindmap::tree::MindNodeKind::Heading(_) => {
                node.end_line
            }
            _ => node.last_line + 1,
        };
        let mut links = Vec::new();
        for (idx, line) in raw.lines().enumerate().take(end).skip(node.source_line) {
            crate::markdown::wikilinks::extract_wikilinks_from_line(line, idx, &mut links);
        }
        let mut seen = HashSet::new();
        links.retain(|l| !l.target.is_empty() && !l.is_embed && seen.insert(l.target.to_ascii_lowercase()));
        links
    }

    /// Plain-text preview of the node's own content (until its first sub-heading).
    pub fn mind_node_preview(&self, node: &PositionedMindNode, max_lines: usize) -> Vec<String> {
        let Some((_, raw)) = self.mind_note_raw() else {
            return Vec::new();
        };
        let lines: Vec<&str> = raw.lines().collect();
        let (start, end) = match node.kind {
            crate::mindmap::tree::MindNodeKind::Root => {
                // Skip frontmatter and the note's own `# Title` line.
                let body = crate::yaml::extract_frontmatter(&raw).2;
                let title_line = lines
                    .get(node.source_line)
                    .is_some_and(|l| l.trim_start().starts_with('#'));
                let start = if title_line { node.source_line + 1 } else { body };
                (start.max(body), node.end_line)
            }
            crate::mindmap::tree::MindNodeKind::Heading(_) => (node.source_line + 1, node.end_line),
            _ => (node.source_line, node.last_line + 1),
        };
        let mut out = Vec::new();
        let mut in_fence = false;
        for line in lines.iter().take(end.min(lines.len())).skip(start) {
            let t = line.trim();
            if t.starts_with("```") || t.starts_with("~~~") {
                in_fence = !in_fence;
                continue;
            }
            if !in_fence && t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
                break; // stop at the first sub-heading
            }
            if t.is_empty() || in_fence || t.starts_with("|") || t.starts_with("![[") {
                continue;
            }
            // Blockquotes / callouts: drop `>` markers and turn `[!TIP] Title` into `TIP · Title`.
            let t = t.trim_start_matches('>').trim();
            let t = match t.strip_prefix("[!").and_then(|r| r.split_once(']')) {
                Some((kind, rest)) => format!(
                    "{} · {}",
                    kind.trim_end_matches(['+', '-']).to_uppercase(),
                    rest.trim()
                ),
                None => t.to_string(),
            };
            if t.is_empty() {
                continue;
            }
            out.push(crate::mindmap::tree::clean_inline_markup(&t));
            if out.len() >= max_lines {
                break;
            }
        }
        out
    }

    /// Dive into the mind map of the first note linked from the selected branch (`o`).
    pub fn mind_follow_first_link(&mut self) {
        let Some(node) = self.mind_selected() else {
            return;
        };
        let target = self
            .mind_node_links(&node)
            .into_iter()
            .filter_map(|l| self.vault.resolve_link_target(&l.target))
            .find(|rel| self.vault.notes.contains_key(rel));
        match target {
            Some(rel) => {
                self.load_file(&rel, true);
                self.tab = ActiveTab::MindMap;
                self.status_msg = format!("↗ Mind map of {} — Alt+← to go back", rel);
            }
            None => {
                self.status_msg = format!("No [[links]] to other notes in '{}'", node.label);
            }
        }
    }

    pub fn refresh_mindmap_and_graph(&mut self) {
        self.refresh_mindmap();
        self.refresh_graph();
    }

    /// Rebuild and lay out the heading mind map for the active note.
    pub fn refresh_mindmap(&mut self) {
        if let Some(rel) = &self.active_file {
            if let Some(note) = self.vault.notes.get(rel) {
                let tree = build_note_mind_tree(
                    note.display_title(),
                    &note.raw_content,
                    self.mind_include_bullets,
                );
                // Focus mode: show only the focused branch (drop stale ids after edits).
                while let Some(&id) = self.mind_focus.last() {
                    if tree.find(id).is_some_and(|n| !n.children.is_empty()) {
                        break;
                    }
                    self.mind_focus.pop();
                }
                self.mind_focus_trail = self
                    .mind_focus
                    .last()
                    .and_then(|&id| tree.path_to(id))
                    .map(|path| {
                        path[..path.len() - 1]
                            .iter()
                            .map(|n| n.label.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let shown = self
                    .mind_focus
                    .last()
                    .and_then(|&id| tree.find(id))
                    .unwrap_or(&tree);
                // The roomiest layout and label density that fits the panel.
                let view = self.mind_viewport.get();
                let (nodes, layout, density) = layout_mind_tree_fit(
                    shown,
                    &self.mind_collapsed,
                    self.mind_layout,
                    self.mind_style,
                    (view.width, view.height),
                );
                self.mind_effective_density = density;
                self.mind_effective_layout = layout;
                let view = self.mind_viewport.get();
                self.mind_layout_view = (view.width, view.height);
                self.mind_nodes = nodes;
                if self.mind_selected_idx >= self.mind_nodes.len() {
                    self.mind_selected_idx = 0;
                }
            }
        }
    }

    /// Rebuild the wikilink graph and the Link Map around the active note.
    pub fn refresh_graph(&mut self) {
        let opts = GraphOptions {
            local_mode: self.graph_local_mode,
            max_hops: self.graph_hops,
            show_orphans: self.graph_show_orphans,
            show_tags: self.graph_show_tags,
            layout_mode: self.graph_layout,
            filter_query: self.graph_filter.clone(),
        };
        let g = KnowledgeGraph::build(&self.vault, self.active_file.as_deref(), &opts);
        if let Some(center) = &self.active_file {
            if let Some(idx) = g.nodes.iter().position(|n| &n.rel_path == center) {
                self.graph_selected_idx = idx;
            } else if self.graph_selected_idx >= g.nodes.len() {
                self.graph_selected_idx = 0;
            }
        } else if self.graph_selected_idx >= g.nodes.len() {
            self.graph_selected_idx = 0;
        }
        self.graph = Some(g);
        self.refresh_link_map();
    }

    pub fn open_vault_picker(&mut self, is_first_run: bool) {
        let home = self.config.effective_vaults_home();
        let state = VaultHubState::new(&home, is_first_run);
        self.modal = ModalOverlay::VaultPicker(state);
    }

    pub fn open_create_vault_modal(&mut self) {
        let home = self.config.effective_vaults_home();
        let mut state = VaultHubState::new(&home, false);
        state.mode = VaultHubMode::CreateNew;
        state.new_field = 0;
        self.modal = ModalOverlay::VaultPicker(state);
    }

    pub fn open_add_vault_modal(&mut self, import_into_orbit: bool) {
        let home = self.config.effective_vaults_home();
        let mut state = VaultHubState::new(&home, false);
        state.mode = VaultHubMode::AddOrImport;
        state.import_into_orbit = import_into_orbit;
        state.add_field = 1;
        self.modal = ModalOverlay::VaultPicker(state);
    }

    pub fn switch_vault(&mut self, path: PathBuf, save_as_default: bool) {
        let kind = if path.join(".orbit-kb").is_dir() && !path.join(".obsidian").is_dir() {
            "orbit"
        } else if path.join(".obsidian").is_dir() {
            "obsidian"
        } else {
            "linked"
        };
        self.switch_vault_with_meta(path, None, kind, save_as_default);
    }

    pub fn switch_vault_with_meta(
        &mut self,
        path: PathBuf,
        display_name: Option<&str>,
        kind: &str,
        save_as_default: bool,
    ) {
        if !path.exists() {
            if let Err(e) = std::fs::create_dir_all(&path) {
                self.status_msg = format!("Could not create vault folder: {}", e);
                return;
            }
        }
        let new_vault = match VaultIndex::scan(&path) {
            Ok(v) => v,
            Err(e) => {
                self.status_msg = format!("Failed to open vault '{}': {}", path.display(), e);
                return;
            }
        };

        let mut new_cfg = AppConfig::load(&new_vault.root);
        // Preserve live remote-server toggle state if user enabled it in session
        if self.transfer_reg.is_running() {
            new_cfg.server.enabled = true;
        }
        if save_as_default {
            let _ = new_cfg.register_vault(display_name, &new_vault.root, kind, true);
        }

        self.transfer_reg.set_vault_root(new_vault.root.clone());
        self.theme = Theme::by_name(&new_cfg.theme);
        self.config = new_cfg;
        self.vault = new_vault;
        self.tree_cursor = 0;
        self.tree_filter.clear();
        self.filtering_tree = false;
        self.editor = None;
        self.active_file = None;
        self.parsed_note = None;
        self.cached_non_md_preview = None;
        self.nav_back_stack.clear();
        self.nav_forward_stack.clear();
        self.mind_collapsed.clear();
        self.mind_focus.clear();
        self.mind_pan = (0, 0);
        self.graph_pan = (0.0, 0.0);
        self.graph_zoom = 1.0;
        self.canvas_pan = (0.0, 0.0);
        self.canvas_zoom = 1.0;

        let initial_note = self
            .vault
            .notes
            .keys()
            .find(|k| {
                let lower = k.to_ascii_lowercase();
                !lower.contains('/') && (lower.contains("home") || lower.contains("welcome"))
            })
            .cloned()
            .or_else(|| self.vault.notes.keys().next().cloned());
        if let Some(rel) = initial_note {
            self.load_file(&rel, false);
        }
        self.selected_todo_list_idx = 0;
        self.todo_item_cursor = 0;
        self.refresh_todos_state();
        self.refresh_bases_state();
        self.refresh_canvas_state();
        self.refresh_mindmap_and_graph();
        self.tab = ActiveTab::Vault;
        self.status_msg = format!("◎ Opened vault: {}", self.vault.root.display());
        self.warn_unsavable_files();
    }

    /// Persist all user settings globally (`~/.config/orbit-kb/config.toml`) and to the active vault.
    pub fn persist_settings(&self) -> Result<PathBuf> {
        self.config.persist_everywhere(&self.vault.root)
    }

    pub fn toggle_remote_server(&mut self) {
        if self.config.server.enabled {
            self.config.server.enabled = false;
            self.transfer_reg.stop_server();
            let _ = self.persist_settings();
            self.status_msg = "SSH & Remote Transfer server disabled (local-only mode).".to_string();
        } else {
            self.config.server.enabled = true;
            spawn_transfer_server(
                self.transfer_reg.clone(),
                self.config.server.bind_addr.clone(),
            );
            let _ = self.persist_settings();
            self.status_msg = format!(
                "Starting optional SSH & Remote Transfer server on {}...",
                self.config.server.bind_addr
            );
        }
    }

    pub fn refresh_todos_state(&mut self) {
        let mut docs = Vec::new();
        let todo_files: Vec<(String, String)> = self
            .vault
            .todo_files()
            .iter()
            .map(|f| (f.rel_path.clone(), f.stem.clone()))
            .collect();
        for (rel, stem) in todo_files {
            let abs = self.vault.root.join(&rel);
            if let Ok(raw) = std::fs::read_to_string(&abs) {
                let mut doc = TodoDoc::parse_json(&raw).unwrap_or_else(|_| TodoDoc::new(&stem));
                if doc.title.trim().is_empty() {
                    doc.title = stem;
                }
                docs.push((rel, doc));
            }
        }
        self.todo_docs = docs;
        if self.selected_todo_list_idx > self.todo_docs.len() {
            self.selected_todo_list_idx = 0;
        }
        let vis_len = self.visible_todo_rows().len();
        if vis_len == 0 {
            self.todo_item_cursor = 0;
        } else if self.todo_item_cursor >= vis_len {
            self.todo_item_cursor = vis_len - 1;
        }
    }

    pub fn todo_doc_for(&self, rel_path: &str) -> Option<&TodoDoc> {
        self.todo_docs
            .iter()
            .find(|(p, _)| p == rel_path)
            .map(|(_, d)| d)
    }

    pub fn visible_todo_rows(&self) -> Vec<VisibleTodoRow> {
        let mut out = Vec::new();
        if self.selected_todo_list_idx == 0 {
            for (rel, doc) in &self.todo_docs {
                for (item_idx, item) in doc.items.iter().enumerate() {
                    if self.todo_filter.matches(item.done) {
                        out.push(VisibleTodoRow {
                            file_rel: rel.clone(),
                            list_title: doc.title.clone(),
                            item_idx,
                            item: item.clone(),
                        });
                    }
                }
            }
        } else if let Some((rel, doc)) = self.todo_docs.get(self.selected_todo_list_idx - 1) {
            for (item_idx, item) in doc.items.iter().enumerate() {
                if self.todo_filter.matches(item.done) {
                    out.push(VisibleTodoRow {
                        file_rel: rel.clone(),
                        list_title: doc.title.clone(),
                        item_idx,
                        item: item.clone(),
                    });
                }
            }
        }
        out
    }

    pub fn active_todo_counts(&self) -> (usize, usize) {
        if self.selected_todo_list_idx == 0 {
            self.todo_docs.iter().fold((0, 0), |(d, t), (_, doc)| {
                let (dd, tt) = doc.counts();
                (d + dd, t + tt)
            })
        } else if let Some((_, doc)) = self.todo_docs.get(self.selected_todo_list_idx - 1) {
            doc.counts()
        } else {
            (0, 0)
        }
    }

    pub fn active_todo_activity(&self) -> Vec<TodoActivityEntry> {
        let mut out = Vec::new();
        if self.selected_todo_list_idx == 0 {
            for (_, doc) in &self.todo_docs {
                out.extend(doc.activity_entries(Some(&doc.title)));
            }
            out.sort_by(|a, b| b.at.cmp(&a.at));
        } else if let Some((_, doc)) = self.todo_docs.get(self.selected_todo_list_idx - 1) {
            out = doc.activity_entries(None);
        }
        out
    }

    fn save_todo_doc(&mut self, file_rel: &str, doc: &TodoDoc) -> Result<()> {
        let json = doc.to_pretty_json()?;
        self.vault.save_text_file(file_rel, &json)?;
        self.refresh_todos_state();
        Ok(())
    }

    pub fn toggle_todo_item(&mut self, file_rel: &str, item_idx: usize) {
        let Some(mut doc) = self.todo_doc_for(file_rel).cloned() else {
            return;
        };
        if let Some(now_done) = doc.toggle_item(item_idx) {
            let text = doc
                .items
                .get(item_idx)
                .map(|i| i.text.clone())
                .unwrap_or_default();
            let completed_ts = doc
                .items
                .get(item_idx)
                .and_then(|i| i.completed_at.as_deref())
                .map(crate::todo::format_todo_timestamp);
            if let Err(e) = self.save_todo_doc(file_rel, &doc) {
                self.status_msg = format!("Failed to save todo: {}", e);
                return;
            }
            if now_done {
                self.status_msg = format!(
                    "☑ Completed '{}' ({})",
                    text,
                    completed_ts.unwrap_or_else(|| "recorded".to_string())
                );
            } else {
                self.status_msg = format!("☐ Reopened '{}' (logged in history)", text);
            }
        }
    }

    pub fn open_new_todo_dialog(&mut self, use_tree_folder: bool) {
        let default_val = if use_tree_folder {
            let prefix = self.selected_tree_folder();
            if prefix.is_empty() {
                "Todos/".to_string()
            } else {
                prefix
            }
        } else {
            "Todos/".to_string()
        };
        self.modal = ModalOverlay::InputDialog {
            title: "New ToDo Checklist (.todo)".to_string(),
            prompt: "Type path (e.g. Launch Checklist — .todo added automatically):".to_string(),
            value: default_val,
            action: InputAction::NewTodo,
        };
    }

    pub fn open_add_todo_item_dialog(&mut self) {
        let target_rel = if self.selected_todo_list_idx > 0 {
            self.todo_docs
                .get(self.selected_todo_list_idx - 1)
                .map(|(p, _)| p.clone())
        } else {
            let rows = self.visible_todo_rows();
            rows.get(self.todo_item_cursor)
                .map(|r| r.file_rel.clone())
                .or_else(|| self.todo_docs.first().map(|(p, _)| p.clone()))
        };

        let Some(file_rel) = target_rel else {
            self.open_new_todo_dialog(false);
            return;
        };

        let list_title = self
            .todo_doc_for(&file_rel)
            .map(|d| d.title.clone())
            .unwrap_or_else(|| file_rel.clone());

        self.modal = ModalOverlay::InputDialog {
            title: format!("Add Task to '{}'", list_title),
            prompt: "Task description:".to_string(),
            value: String::new(),
            action: InputAction::AddTodoItem { file_rel },
        };
    }

    pub fn open_edit_todo_item_dialog(&mut self) {
        let rows = self.visible_todo_rows();
        let Some(row) = rows.get(self.todo_item_cursor) else {
            return;
        };
        self.modal = ModalOverlay::InputDialog {
            title: "Edit ToDo Task".to_string(),
            prompt: "Update task description:".to_string(),
            value: row.item.text.clone(),
            action: InputAction::EditTodoItem {
                file_rel: row.file_rel.clone(),
                item_idx: row.item_idx,
            },
        };
    }

    pub fn refresh_bases_state(&mut self) {
        let base_files: Vec<String> = self
            .vault
            .base_files()
            .iter()
            .map(|f| f.rel_path.clone())
            .collect();
        if base_files.is_empty() {
            self.active_base_spec = None;
            self.evaluated_base = None;
            return;
        }
        if self.selected_base_idx >= base_files.len() {
            self.selected_base_idx = 0;
        }
        let rel = &base_files[self.selected_base_idx];
        let abs = self.vault.root.join(rel);
        if let Ok(raw) = std::fs::read_to_string(&abs) {
            if let Ok(spec) = parse_base_yaml(&raw) {
                if self.base_view_idx >= spec.views.len() {
                    self.base_view_idx = 0;
                }
                let eval = evaluate_base_view(
                    &spec,
                    self.base_view_idx,
                    self.base_kind_override,
                    &self.vault,
                );
                if self.base_row_cursor >= eval.rows.len() {
                    self.base_row_cursor = 0;
                }
                self.active_base_spec = Some((rel.clone(), spec));
                self.evaluated_base = Some(eval);
            }
        }
    }

    pub fn refresh_canvas_state(&mut self) {
        let canvases: Vec<String> = self
            .vault
            .canvas_files()
            .iter()
            .map(|f| f.rel_path.clone())
            .collect();
        if canvases.is_empty() {
            self.active_canvas = None;
            return;
        }
        if self.selected_canvas_idx >= canvases.len() {
            self.selected_canvas_idx = 0;
        }
        let rel = &canvases[self.selected_canvas_idx];
        let abs = self.vault.root.join(rel);
        if let Ok(raw) = std::fs::read_to_string(&abs) {
            if let Ok(doc) = CanvasDoc::parse_json(&raw) {
                if self.canvas_selected_node >= doc.nodes.len() {
                    self.canvas_selected_node = 0;
                }
                self.active_canvas = Some((rel.clone(), doc));
            }
        }
    }

    pub fn start_builtin_editor(&mut self, target_rel: Option<String>) {
        let Some(rel) = target_rel.or_else(|| self.active_file.clone()) else {
            self.status_msg = "No editable file selected.".to_string();
            return;
        };
        let Some(vf) = self.vault.files.iter().find(|f| f.rel_path == rel).cloned() else {
            self.status_msg = format!(
                "Can't edit '{}': it isn't in the vault index (moved, renamed or deleted outside Orbit KB?). Press [R] in 1 Vault to rescan.",
                rel
            );
            return;
        };
        let sniffed_text = vf.kind == FileKind::Binary && looks_like_text_file(&vf.abs_path);
        if !vf.kind.is_editable_text() && !sniffed_text {
            self.status_msg = format!("'{}' is a binary file — press [d] to download.", rel);
            return;
        }
        let (raw, encoding) = match read_text_file(&vf.abs_path) {
            Ok(decoded) => decoded,
            Err(e) => {
                self.status_msg =
                    format!("Can't open '{}' for editing: {}", rel, describe_io_error(&e));
                return;
            }
        };
        // Locked, read-only, permission-blocked… — say so now, not when Ctrl+S fails.
        let access = crate::vault::editability::check_access(&self.vault, &vf);
        let access_problem = access
            .into_iter()
            .find(|i| i.severity >= crate::vault::editability::Severity::Warning);

        self.active_file = Some(rel.clone());
        let mut ed = TextEditor::new(rel.clone(), &raw);
        // When editing from 1 Vault, keep Explorer on the left and open Editor in the right pane!
        if self.tab == ActiveTab::Vault {
            ed.split_preview = false;
        } else {
            self.tab = ActiveTab::Note;
        }
        self.editor = Some(ed);
        let esc_hint = if self.config.vim_mode {
            "Esc → NORMAL (Vim keys)"
        } else {
            "Esc saves & closes"
        };
        self.status_msg = if let Some(issue) = access_problem {
            format!(
                "{} '{}': {} · :doctor lists every file with a problem",
                issue.severity.icon(),
                rel,
                issue.message
            )
        } else if encoding != TextEncoding::Utf8 {
            format!(
                "Editing {} (read as {}; it will be saved as UTF-8) — Ctrl+S save · Esc return to Explorer",
                rel,
                encoding.label()
            )
        } else {
            format!(
                "Editing {} — just type · Ctrl+S save · {} · Ctrl+P split · Ctrl+T format tables",
                rel, esc_hint
            )
        };
    }

    pub fn start_editing_new_note(&mut self, rel: String) {
        self.start_builtin_editor(Some(rel));
        if let Some(ed) = &mut self.editor {
            ed.cursor_row = ed.lines.len().saturating_sub(1);
            ed.cursor_col = ed.line_char_len(ed.cursor_row);
            ed.mode = EditorMode::Insert;
        }
    }

    /// Return the currently selected folder prefix (`"Projects/"` or `""` for vault root).
    pub fn selected_tree_folder(&self) -> String {
        if self.tab == ActiveTab::Vault {
            let rows = self.vault.build_tree_rows(&self.tree_filter);
            if let Some(row) = rows.get(self.tree_cursor) {
                if row.is_dir {
                    return format!("{}/", row.rel_path.trim_matches('/'));
                } else if let Some((folder, _)) = row.rel_path.rsplit_once('/') {
                    return format!("{}/", folder.trim_matches('/'));
                } else {
                    return String::new();
                }
            }
        }
        self.active_file
            .as_ref()
            .and_then(|r| r.rsplit_once('/'))
            .map(|(f, _)| format!("{}/", f.trim_matches('/')))
            .unwrap_or_default()
    }

    pub fn select_tree_path(&mut self, rel_path: &str) {
        let rows = self.vault.build_tree_rows(&self.tree_filter);
        if let Some(pos) = rows.iter().position(|r| r.rel_path == rel_path) {
            self.tree_cursor = pos;
        }
    }

    pub fn save_active_editor(&mut self) -> Result<()> {
        let Some(ed) = &mut self.editor else {
            return Ok(());
        };
        let formatted_count = if self.config.auto_format_tables_on_save && ed.rel_path.ends_with(".md")
        {
            ed.format_tables_in_buffer()
        } else {
            0
        };
        let content = ed.text();
        let rel = ed.rel_path.clone();
        // Only mark the buffer clean once the write really succeeded, and always say why it failed.
        if let Err(e) = self.vault.save_text_file(&rel, &content) {
            self.status_msg = format!("✗ {}", e);
            return Err(e);
        }
        if let Some(ed) = &mut self.editor {
            ed.dirty = false;
        }
        self.load_file(&rel, false);
        self.refresh_todos_state();
        self.refresh_bases_state();
        self.refresh_canvas_state();
        if formatted_count > 0 {
            self.status_msg = format!(
                "✓ Saved {} (auto-formatted {} table{})",
                rel,
                formatted_count,
                if formatted_count == 1 { "" } else { "s" }
            );
        } else {
            self.status_msg = format!("✓ Saved {}", rel);
        }
        Ok(())
    }

    pub fn share_file_or_dir(&mut self, rel_path: &str, is_zip_dir: bool) {
        if !self.config.server.enabled {
            self.status_msg =
                "SSH & Remote server is OFF (optional). Press [6] then [E] to enable file sharing."
                    .to_string();
            return;
        }
        let entry =
            self.transfer_reg
                .create_share(rel_path, is_zip_dir, self.config.server.token_ttl_minutes);
        let actual_addr = self.transfer_reg.actual_addr();
        let base_url = self.config.effective_base_url(actual_addr.as_deref());
        let direct_url = self.transfer_reg.share_url(&base_url, &entry);
        let portal_url = self.transfer_reg.portal_url(&base_url);
        let copied_osc52 =
            copy_to_system_clipboard(&direct_url, self.config.server.osc52_clipboard).is_ok();
        self.status_msg = format!("⇩ Shared '{}' -> {}", entry.download_name, direct_url);
        self.modal = ModalOverlay::SharePopup {
            entry,
            direct_url,
            portal_url,
            copied_osc52,
        };
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        // Global Ctrl+C: if user has a drag-selected text range, copy it instead of quitting!
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            if self.selection.is_some_and(|s| s.is_non_empty()) {
                self.copy_selection_or_visible();
                self.selection = None;
                return;
            }
            self.should_quit = true;
            return;
        }

        // 1. Dispatch Modal Overlays first
        if !matches!(self.modal, ModalOverlay::None) {
            self.handle_modal_key(key);
            return;
        }

        // 2. Dispatch Active Text Editor if open (works in right pane of 1 Vault OR in 2 Note!)
        if matches!(self.tab, ActiveTab::Vault | ActiveTab::Note) && self.editor.is_some() {
            self.handle_editor_key(key);
            return;
        }

        // 3. Tree inline filter input if active
        if self.tab == ActiveTab::Vault && self.filtering_tree {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.filtering_tree = false,
                KeyCode::Backspace => {
                    self.tree_filter.pop();
                    self.tree_cursor = 0;
                }
                KeyCode::Char(c) => {
                    self.tree_filter.push(c);
                    self.tree_cursor = 0;
                }
                _ => {}
            }
            return;
        }

        // 3b. Graph inline filter input if active
        if self.tab == ActiveTab::MindMap
            && self.mind_mode == MindMapSubMode::KnowledgeGraph
            && self.graph_filtering
        {
            match key.code {
                KeyCode::Esc => {
                    self.graph_filtering = false;
                    self.graph_filter.clear();
                    self.reset_link_map();
                    self.refresh_graph();
                }
                KeyCode::Enter => {
                    self.graph_filtering = false;
                }
                KeyCode::Backspace => {
                    self.graph_filter.pop();
                    self.reset_link_map();
                    self.refresh_graph();
                }
                KeyCode::Char(c) => {
                    self.graph_filter.push(c);
                    self.reset_link_map();
                    self.refresh_graph();
                }
                _ => {}
            }
            return;
        }

        // 4. Global Orbit Navigation & Hotkeys
        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('?') => {
                self.modal = ModalOverlay::Help;
                return;
            }
            KeyCode::Char('V') => {
                self.open_vault_picker(false);
                return;
            }
            KeyCode::Char('y') => {
                self.copy_selection_or_visible();
                return;
            }
            KeyCode::Char('Y') => {
                self.copy_all_as_displayed();
                return;
            }
            KeyCode::Esc if self.selection.is_some() => {
                self.selection = None;
                return;
            }
            KeyCode::Char('/') => {
                let results = self.compute_fuzzy_results("");
                self.modal = ModalOverlay::FuzzySearch {
                    query: String::new(),
                    selected: 0,
                    results,
                };
                return;
            }
            KeyCode::Char(':') => {
                self.modal = ModalOverlay::CommandPrompt {
                    input: String::new(),
                };
                return;
            }
            KeyCode::Char('1') => {
                self.tab = ActiveTab::Vault;
                return;
            }
            KeyCode::Char('2') => {
                self.tab = ActiveTab::Note;
                return;
            }
            KeyCode::Char('3') => {
                self.refresh_todos_state();
                self.tab = ActiveTab::Todos;
                return;
            }
            KeyCode::Char('4') => {
                self.refresh_bases_state();
                self.tab = ActiveTab::Bases;
                return;
            }
            KeyCode::Char('5') => {
                self.refresh_mindmap_and_graph();
                self.tab = ActiveTab::MindMap;
                return;
            }
            KeyCode::Char('6') => {
                self.tab = ActiveTab::Settings;
                return;
            }
            KeyCode::Char('7') => {
                self.tab = ActiveTab::Transfers;
                return;
            }
            KeyCode::Char('t') => {
                let next = Theme::next_name(self.theme.name);
                self.config.theme = next.to_string();
                self.theme = Theme::by_name(next);
                let _ = self.persist_settings();
                self.status_msg = format!("Theme → {} (saved)", self.theme.name);
                return;
            }
            KeyCode::Char('T') => {
                let prev = Theme::prev_name(self.theme.name);
                self.config.theme = prev.to_string();
                self.theme = Theme::by_name(prev);
                let _ = self.persist_settings();
                self.status_msg = format!("Theme → {} (saved)", self.theme.name);
                return;
            }
            KeyCode::Char('i') => {
                self.config.icon_set = self.config.icon_set.next();
                let _ = self.persist_settings();
                self.status_msg = format!("Icons → {} (saved)", self.config.icon_set.label());
                return;
            }
            KeyCode::Char('D') if key.modifiers.contains(KeyModifiers::ALT) => {
                if let Ok(rel) = self
                    .vault
                    .open_or_create_daily_note(&self.config.daily_notes_folder)
                {
                    self.open_file_and_switch_tab(&rel, true);
                    self.status_msg = format!("Opened daily note {}", rel);
                }
                return;
            }
            KeyCode::Left if key.modifiers.contains(KeyModifiers::ALT) => {
                if self.tab == ActiveTab::MindMap {
                    self.navigate_back_in_place();
                } else {
                    self.navigate_back();
                }
                return;
            }
            KeyCode::Right if key.modifiers.contains(KeyModifiers::ALT) => {
                self.navigate_forward();
                return;
            }
            _ => {}
        }

        // 5. Tab-specific handlers
        match self.tab {
            ActiveTab::Vault => self.handle_vault_tab_key(key),
            ActiveTab::Note => self.handle_note_tab_key(key),
            ActiveTab::Todos => self.handle_todos_tab_key(key),
            ActiveTab::Bases => self.handle_bases_tab_key(key),
            ActiveTab::MindMap => self.handle_mindmap_tab_key(key),
            ActiveTab::Transfers => self.handle_transfers_tab_key(key),
            ActiveTab::Settings => self.handle_settings_tab_key(key),
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, area_width: u16, _area_height: u16) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.mouse_down_pos = Some((mouse.column, mouse.row));
                self.selection = None;

                if !matches!(self.modal, ModalOverlay::None) {
                    return;
                }

                // Hit-test exact rendered click regions in reverse paint order (topmost wins!)
                let hit = {
                    let regions = self.click_regions.borrow();
                    regions
                        .iter()
                        .rev()
                        .find(|r| {
                            mouse.column >= r.rect.x
                                && mouse.column < r.rect.x.saturating_add(r.rect.width)
                                && mouse.row >= r.rect.y
                                && mouse.row < r.rect.y.saturating_add(r.rect.height)
                        })
                        .map(|r| r.target.clone())
                };

                if let Some(target) = hit {
                    self.activate_click_target(target);
                }
                return;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let anchor = self.mouse_down_pos.unwrap_or((mouse.column, mouse.row));
                let pane = self
                    .selection
                    .and_then(|s| s.pane)
                    .or_else(|| self.pane_at(anchor.0, anchor.1));
                self.selection = Some(TextSelection {
                    anchor,
                    focus: (mouse.column, mouse.row),
                    active_drag: true,
                    pane,
                });
                return;
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.mouse_down_pos = None;
                if let Some(mut sel) = self.selection {
                    sel.active_drag = false;
                    if sel.is_non_empty() {
                        self.selection = Some(sel);
                        let text = self.last_screen.borrow().extract_selection(&sel);
                        self.perform_clipboard_copy(&text, "selection");
                    } else {
                        self.selection = None;
                    }
                }
                return;
            }
            _ => {}
        }

        if !matches!(self.modal, ModalOverlay::None) {
            return;
        }

        match mouse.kind {
            MouseEventKind::ScrollDown => match self.tab {
                ActiveTab::Vault => {
                    if mouse.column < (area_width * 32 / 100) {
                        let max = self
                            .vault
                            .build_tree_rows(&self.tree_filter)
                            .len()
                            .saturating_sub(1);
                        self.tree_cursor = (self.tree_cursor + 1).min(max);
                        self.preview_selected_tree_row();
                    } else if let Some(ed) = &mut self.editor {
                        ed.move_down(3);
                    } else {
                        self.preview_scroll = self.preview_scroll.saturating_add(3);
                    }
                }
                ActiveTab::Note => {
                    if let Some(ed) = &mut self.editor {
                        ed.move_down(3);
                    } else {
                        self.note_scroll = self.note_scroll.saturating_add(3);
                    }
                }
                ActiveTab::Todos => {
                    let max = self.visible_todo_rows().len().saturating_sub(1);
                    self.todo_item_cursor = (self.todo_item_cursor + 1).min(max);
                }
                ActiveTab::MindMap => match self.mind_mode {
                    MindMapSubMode::HeadingTree => self.mind_pan.1 += 2,
                    MindMapSubMode::KnowledgeGraph if self.link_map_active() => self.link_pan.1 += 2,
                    MindMapSubMode::KnowledgeGraph => {
                        self.graph_zoom = (self.graph_zoom * 0.9).max(0.25);
                    }
                    MindMapSubMode::CanvasBoard => {
                        self.canvas_zoom = (self.canvas_zoom * 0.9).max(0.2);
                    }
                },
                _ => {}
            },
            MouseEventKind::ScrollUp => match self.tab {
                ActiveTab::Vault => {
                    if mouse.column < (area_width * 32 / 100) {
                        self.tree_cursor = self.tree_cursor.saturating_sub(1);
                        self.preview_selected_tree_row();
                    } else if let Some(ed) = &mut self.editor {
                        ed.move_up(3);
                    } else {
                        self.preview_scroll = self.preview_scroll.saturating_sub(3);
                    }
                }
                ActiveTab::Note => {
                    if let Some(ed) = &mut self.editor {
                        ed.move_up(3);
                    } else {
                        self.note_scroll = self.note_scroll.saturating_sub(3);
                    }
                }
                ActiveTab::Todos => {
                    self.todo_item_cursor = self.todo_item_cursor.saturating_sub(1);
                }
                ActiveTab::MindMap => match self.mind_mode {
                    MindMapSubMode::HeadingTree => self.mind_pan.1 = (self.mind_pan.1 - 2).max(0),
                    MindMapSubMode::KnowledgeGraph if self.link_map_active() => {
                        self.link_pan.1 = (self.link_pan.1 - 2).max(0)
                    }
                    MindMapSubMode::KnowledgeGraph => {
                        self.graph_zoom = (self.graph_zoom * 1.1).min(4.0);
                    }
                    MindMapSubMode::CanvasBoard => {
                        self.canvas_zoom = (self.canvas_zoom * 1.1).min(4.0);
                    }
                },
                _ => {}
            },
            _ => {}
        }
    }

    fn activate_click_target(&mut self, target: ClickTarget) {
        match target {
            ClickTarget::SwitchTab(t) => {
                self.tab = t;
                if t == ActiveTab::Todos {
                    self.refresh_todos_state();
                } else if t == ActiveTab::Bases {
                    self.refresh_bases_state();
                } else if t == ActiveTab::MindMap {
                    self.refresh_mindmap_and_graph();
                }
            }
            ClickTarget::NavigateBack => self.navigate_back(),
            ClickTarget::NavigateForward => self.navigate_forward(),
            ClickTarget::FollowWikiLink { target, subpath } => {
                self.follow_wikilink_target(&target, subpath.as_deref());
            }
            ClickTarget::ToggleTaskLine(line) => {
                self.toggle_task_at_line(line);
            }
            ClickTarget::JumpToNoteLine(line) => {
                self.note_scroll = line as u16;
                self.tab = ActiveTab::Note;
            }
            ClickTarget::OpenFile(rel) => {
                self.open_file_and_switch_tab(&rel, true);
            }
            ClickTarget::TreeRow(idx) => {
                // If user clicks Explorer on the left while editing on the right, save & return cleanly!
                if self.editor.is_some() {
                    self.close_editor();
                    if self.editor.is_some() {
                        // Save failed: stay in the editor so the unsaved changes aren't lost.
                        return;
                    }
                }
                let rows = self.vault.build_tree_rows(&self.tree_filter);
                if let Some(row) = rows.get(idx) {
                    let already_selected = self.tree_cursor == idx;
                    self.tree_cursor = idx;
                    if row.is_dir {
                        let p = row.rel_path.clone();
                        self.vault.toggle_dir(&p);
                    } else if already_selected {
                        let p = row.rel_path.clone();
                        self.open_file_and_switch_tab(&p, true);
                    } else {
                        let p = row.rel_path.clone();
                        self.load_file(&p, false);
                    }
                }
            }
            ClickTarget::SelectTodoList(idx) => {
                self.selected_todo_list_idx = idx.min(self.todo_docs.len());
                self.todo_item_cursor = 0;
                if idx > 0 {
                    if let Some((rel, _)) = self.todo_docs.get(idx - 1) {
                        self.active_file = Some(rel.clone());
                    }
                }
            }
            ClickTarget::SelectTodoRow(idx) => {
                let rows = self.visible_todo_rows();
                if let Some(row) = rows.get(idx) {
                    let already = self.todo_item_cursor == idx;
                    self.todo_item_cursor = idx;
                    if already {
                        let rel = row.file_rel.clone();
                        let item_idx = row.item_idx;
                        self.toggle_todo_item(&rel, item_idx);
                    }
                }
            }
            ClickTarget::ToggleTodoItem { file_rel, item_idx } => {
                self.toggle_todo_item(&file_rel, item_idx);
            }
            ClickTarget::SetTodoFilter(filter) => {
                self.todo_filter = filter;
                self.todo_item_cursor = 0;
                self.status_msg = format!("ToDo filter → {}", filter.label());
            }
            ClickTarget::ToggleTodoLog => {
                self.todo_show_log = !self.todo_show_log;
                self.status_msg = format!(
                    "Activity Log {}",
                    if self.todo_show_log { "shown" } else { "hidden" }
                );
            }
            ClickTarget::CreateNewTodo => {
                self.open_new_todo_dialog(false);
            }
            ClickTarget::AddTodoItem => {
                self.open_add_todo_item_dialog();
            }
            ClickTarget::SelectBaseFile(idx) => {
                self.selected_base_idx = idx;
                self.base_view_idx = 0;
                self.base_kind_override = None;
                self.base_row_cursor = 0;
                self.refresh_bases_state();
            }
            ClickTarget::SelectBaseView(idx) => {
                self.base_view_idx = idx;
                self.base_kind_override = None;
                self.base_row_cursor = 0;
                self.refresh_bases_state();
            }
            ClickTarget::CycleBaseLayout => {
                let cur = self
                    .evaluated_base
                    .as_ref()
                    .map(|e| e.kind)
                    .unwrap_or(BaseViewKind::Table);
                self.base_kind_override = Some(cur.next());
                self.refresh_bases_state();
            }
            ClickTarget::OpenBaseRow(row_idx) => {
                self.base_row_cursor = row_idx;
                if let Some(rel) = self
                    .evaluated_base
                    .as_ref()
                    .and_then(|e| e.rows.get(row_idx))
                    .map(|r| r.rel_path.clone())
                {
                    self.open_file_and_switch_tab(&rel, true);
                }
            }
            ClickTarget::SwitchMindMode(mode) => {
                self.mind_mode = mode;
                self.status_msg = format!("Mind Map Mode → {}", mode.label());
            }
            ClickTarget::SelectMindNode(idx) => {
                let already = self.mind_selected_idx == idx;
                self.mind_selected_idx = idx;
                if already {
                    if let Some(node) = self.mind_nodes.get(idx) {
                        self.note_scroll = node.source_line as u16;
                        self.tab = ActiveTab::Note;
                    }
                }
            }
            ClickTarget::SelectLinkNode(idx) => {
                let already = self.link_selected == idx;
                self.link_selected = idx;
                if already {
                    self.link_travel(idx);
                }
            }
            ClickTarget::SelectGraphNode(idx) => {
                let already = self.graph_selected_idx == idx;
                self.graph_selected_idx = idx;
                if already {
                    if let Some(node) = self
                        .graph
                        .as_ref()
                        .and_then(|g| g.nodes.get(idx))
                        .cloned()
                    {
                        if !node.is_tag_node {
                            self.open_file_and_switch_tab(&node.rel_path, true);
                        }
                    }
                }
            }
            ClickTarget::SelectCanvasNode(idx) => {
                let already = self.canvas_selected_node == idx;
                self.canvas_selected_node = idx;
                if already {
                    let file_target = self
                        .active_canvas
                        .as_ref()
                        .and_then(|(_, d)| d.nodes.get(idx))
                        .and_then(|n| n.file.clone());
                    if let Some(f) = file_target {
                        if let Some(resolved) = self.vault.resolve_link_target(&f) {
                            self.open_file_and_switch_tab(&resolved, true);
                        }
                    }
                }
            }
            ClickTarget::EditorPosition { row, col } => {
                if let Some(ed) = &mut self.editor {
                    ed.cursor_row = row.min(ed.lines.len().saturating_sub(1));
                    ed.cursor_col = col.min(ed.line_char_len(ed.cursor_row));
                }
            }
            ClickTarget::TransferFileRow(idx) => {
                let already = !self.transfer_focus_shares && self.transfer_file_cursor == idx;
                self.transfer_focus_shares = false;
                self.transfer_file_cursor = idx;
                if already {
                    if let Some(vf) = self.vault.files.get(idx).cloned() {
                        self.share_file_or_dir(&vf.rel_path, false);
                    }
                }
            }
            ClickTarget::ToggleRemoteServer => {
                self.toggle_remote_server();
            }
            ClickTarget::SettingRow(idx) => {
                self.settings_cursor = idx;
                self.adjust_setting(true);
            }
            ClickTarget::SelectTheme(name) => {
                let chosen = Theme::by_name(&name);
                self.config.theme = chosen.name.to_string();
                self.theme = chosen;
                let _ = self.persist_settings();
                self.status_msg = format!("Theme → {} (saved)", self.theme.name);
            }
            ClickTarget::TriggerUpdateAction => {
                self.trigger_update_action();
            }
            ClickTarget::TriggerInstallLauncher => {
                self.trigger_install_launcher();
            }
        }
    }

    pub fn toggle_task_at_line(&mut self, line: usize) {
        let Some(rel) = self.active_file.clone() else {
            return;
        };
        if let Some(note) = self.vault.notes.get(&rel) {
            if let Some(updated) = toggle_task_on_line(&note.raw_content, line) {
                if self.vault.save_text_file(&rel, &updated).is_ok() {
                    self.load_file(&rel, false);
                    self.status_msg = format!("Toggled task on line {}", line + 1);
                }
            }
        }
    }

    pub fn follow_wikilink_target(&mut self, target: &str, subpath: Option<&str>) {
        // Same-note `#Heading` jump!
        if target.is_empty() {
            if let Some(sub) = subpath {
                self.jump_to_heading_in_current_note(sub);
            }
            return;
        }

        if let Some(resolved_rel) = self.vault.resolve_link_target(target) {
            self.open_file_and_switch_tab(&resolved_rel, true);
            if let Some(sub) = subpath {
                self.jump_to_heading_in_current_note(sub);
            }
            self.status_msg = format!("→ Opened {}", resolved_rel);
        } else {
            // Create unresolved note on demand — just like Obsidian!
            let new_rel = if target.ends_with(".md") {
                target.to_string()
            } else {
                format!("{}.md", target)
            };
            let tpl = format!(
                "---\ntitle: \"{}\"\ncreated: {}\n---\n\n# {}\n\n",
                target,
                chrono::Local::now().format("%Y-%m-%d"),
                target
            );
            if let Ok(created_rel) = self.vault.create_file(&new_rel, &tpl) {
                self.open_file_and_switch_tab(&created_rel, true);
                self.status_msg = format!("✦ Created new linked note '{}'", created_rel);
            }
        }
    }

    fn handle_vault_tab_key(&mut self, key: KeyEvent) {
        let rows = self.vault.build_tree_rows(&self.tree_filter);
        let max_idx = rows.len().saturating_sub(1);
        if self.tree_cursor > max_idx {
            self.tree_cursor = max_idx;
        }

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.tree_cursor = (self.tree_cursor + 1).min(max_idx);
                self.preview_selected_tree_row();
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.tree_cursor = self.tree_cursor.saturating_sub(1);
                self.preview_selected_tree_row();
            }
            KeyCode::PageDown => {
                self.preview_scroll = self.preview_scroll.saturating_add(10);
            }
            KeyCode::PageUp => {
                self.preview_scroll = self.preview_scroll.saturating_sub(10);
            }
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                self.activate_selected_tree_row(true);
            }
            KeyCode::Char('h') | KeyCode::Left => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    if row.is_dir && row.is_expanded {
                        self.vault.toggle_dir(&row.rel_path);
                    } else if let Some((parent, _)) = row.rel_path.rsplit_once('/') {
                        self.vault.expanded_dirs.remove(parent);
                        let updated = self.vault.build_tree_rows(&self.tree_filter);
                        if let Some(pidx) = updated.iter().position(|r| r.rel_path == parent) {
                            self.tree_cursor = pidx;
                        }
                    }
                }
            }
            KeyCode::Char('f') => {
                self.filtering_tree = true;
            }
            KeyCode::Esc => {
                self.tree_filter.clear();
                self.tree_cursor = 0;
            }
            KeyCode::Char('n') => {
                self.open_new_note_dialog();
            }
            KeyCode::Char('N') => {
                self.open_new_folder_dialog();
            }
            KeyCode::Char('O') => {
                self.open_new_todo_dialog(true);
            }
            KeyCode::Char('B') => {
                let prefix = self.selected_tree_folder();
                let default_val = if prefix.is_empty() {
                    "Bases/".to_string()
                } else {
                    prefix
                };
                self.modal = ModalOverlay::InputDialog {
                    title: "New Obsidian .base Database".to_string(),
                    prompt: "Type path (e.g. Tasks — .base added automatically):".to_string(),
                    value: default_val,
                    action: InputAction::NewBase,
                };
            }
            KeyCode::Char('C') => {
                let prefix = self.selected_tree_folder();
                let default_val = if prefix.is_empty() {
                    "Canvases/".to_string()
                } else {
                    prefix
                };
                self.modal = ModalOverlay::InputDialog {
                    title: "New Obsidian .canvas Board".to_string(),
                    prompt: "Type path (e.g. Brainstorm — .canvas added automatically):".to_string(),
                    value: default_val,
                    action: InputAction::NewCanvas,
                };
            }
            KeyCode::Char('e') => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    if !row.is_dir {
                        self.start_builtin_editor(Some(row.rel_path.clone()));
                    }
                }
            }
            KeyCode::Char('E') => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    if !row.is_dir {
                        self.pending_external_editor =
                            Some((self.vault.root.join(&row.rel_path), 1));
                    }
                }
            }
            KeyCode::Char('r') => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    if !row.is_dir {
                        self.modal = ModalOverlay::InputDialog {
                            title: "Rename File (Auto-Updates [[Wikilinks]])".to_string(),
                            prompt: format!("Rename '{}' to:", row.rel_path),
                            value: row.name.clone(),
                            action: InputAction::RenameFile(row.rel_path.clone()),
                        };
                    }
                }
            }
            KeyCode::Char('x') => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    if !row.is_dir {
                        let rel = row.rel_path.clone();
                        match self.vault.trash_file(&rel) {
                            Ok(_) => {
                                self.refresh_todos_state();
                                self.refresh_bases_state();
                                self.status_msg =
                                    format!("Moved '{}' safely to .orbit-kb/trash/", rel);
                            }
                            Err(e) => self.status_msg = format!("Trash error: {}", e),
                        }
                    }
                }
            }
            KeyCode::Char('d') => {
                if let Some(row) = rows.get(self.tree_cursor) {
                    self.share_file_or_dir(&row.rel_path, row.is_dir);
                }
            }
            KeyCode::Char('u') => {
                self.open_fetch_url_dialog();
            }
            KeyCode::Char('R') => {
                let _ = self.vault.rescan();
                self.refresh_todos_state();
                self.refresh_bases_state();
                self.refresh_canvas_state();
                self.refresh_mindmap_and_graph();
                self.status_msg = "Vault re-indexed.".to_string();
            }
            _ => {}
        }
    }

    fn preview_selected_tree_row(&mut self) {
        let rows = self.vault.build_tree_rows(&self.tree_filter);
        if let Some(row) = rows.get(self.tree_cursor) {
            if !row.is_dir {
                let rel = row.rel_path.clone();
                self.load_file(&rel, false);
            }
        }
    }

    fn activate_selected_tree_row(&mut self, switch_tab: bool) {
        let rows = self.vault.build_tree_rows(&self.tree_filter);
        if let Some(row) = rows.get(self.tree_cursor) {
            if row.is_dir {
                let path = row.rel_path.clone();
                self.vault.toggle_dir(&path);
            } else if switch_tab {
                let path = row.rel_path.clone();
                self.open_file_and_switch_tab(&path, true);
            } else {
                let path = row.rel_path.clone();
                self.load_file(&path, false);
            }
        }
    }

    fn handle_note_tab_key(&mut self, key: KeyEvent) {
        let link_count = self
            .active_file
            .as_ref()
            .and_then(|r| self.vault.notes.get(r))
            .map(|n| n.wikilinks.len())
            .unwrap_or(0);

        let backlink_count = self
            .active_file
            .as_ref()
            .and_then(|r| self.vault.backlinks.get(r))
            .map(|b| b.len())
            .unwrap_or(0);

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.note_scroll = self.note_scroll.saturating_add(2);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.note_scroll = self.note_scroll.saturating_sub(2);
            }
            KeyCode::PageDown | KeyCode::Char(' ')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.note_scroll = self.note_scroll.saturating_add(15);
            }
            KeyCode::PageDown => {
                self.note_scroll = self.note_scroll.saturating_add(15);
            }
            KeyCode::PageUp => {
                self.note_scroll = self.note_scroll.saturating_sub(15);
            }
            KeyCode::Char('g') => {
                self.note_scroll = 0;
            }
            KeyCode::Char('G') => {
                self.note_scroll = self.note_scroll.saturating_add(500);
            }
            KeyCode::Char('e') => {
                self.start_builtin_editor(None);
            }
            KeyCode::Char('E') => {
                if let Some(rel) = &self.active_file {
                    self.pending_external_editor = Some((self.vault.root.join(rel), 1));
                }
            }
            KeyCode::Char('F') => {
                self.format_tables_in_active_note();
            }
            KeyCode::Char('p') => {
                self.open_property_editor();
            }
            KeyCode::Char('b') => {
                self.config.show_backlinks_panel = !self.config.show_backlinks_panel;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Backlinks drawer → {} (saved)",
                    if self.config.show_backlinks_panel {
                        "Shown"
                    } else {
                        "Hidden"
                    }
                );
            }
            KeyCode::Tab => {
                if link_count > 0 {
                    self.selected_link_idx = (self.selected_link_idx + 1) % link_count;
                }
            }
            KeyCode::BackTab => {
                if link_count > 0 {
                    self.selected_link_idx =
                        (self.selected_link_idx + link_count - 1) % link_count;
                }
            }
            KeyCode::Enter => {
                self.follow_selected_wikilink();
            }
            KeyCode::Backspace => {
                self.navigate_back();
            }
            KeyCode::Char(']') => {
                if backlink_count > 0 {
                    self.selected_backlink_idx = (self.selected_backlink_idx + 1) % backlink_count;
                }
            }
            KeyCode::Char('[') => {
                if backlink_count > 0 {
                    self.selected_backlink_idx =
                        (self.selected_backlink_idx + backlink_count - 1) % backlink_count;
                }
            }
            KeyCode::Char('o') => {
                if let Some(rel) = self.active_file.clone() {
                    if let Some(bl) = self
                        .vault
                        .backlinks
                        .get(&rel)
                        .and_then(|list| list.get(self.selected_backlink_idx))
                        .cloned()
                    {
                        self.open_file_and_switch_tab(&bl.source_rel_path, true);
                    }
                }
            }
            KeyCode::Char(' ') => {
                // Toggle first unchecked or next task in active note!
                self.toggle_first_or_visible_task();
            }
            KeyCode::Char('d') => {
                if let Some(rel) = self.active_file.clone() {
                    self.share_file_or_dir(&rel, false);
                }
            }
            KeyCode::Char('m') => {
                self.mind_mode = MindMapSubMode::HeadingTree;
                self.refresh_mindmap_and_graph();
                self.tab = ActiveTab::MindMap;
            }
            KeyCode::Char('n') => {
                self.open_new_note_dialog();
            }
            KeyCode::Char('I') => {
                self.open_image_picker();
            }
            _ => {}
        }
    }

    fn toggle_first_or_visible_task(&mut self) {
        let Some(rel) = self.active_file.clone() else {
            return;
        };
        let Some(doc) = &self.parsed_note else {
            return;
        };
        let Some(task) = doc
            .tasks
            .iter()
            .find(|t| !t.checked)
            .or_else(|| doc.tasks.first())
            .cloned()
        else {
            self.status_msg = "No task checkboxes (- [ ]) in this note.".to_string();
            return;
        };
        if let Some(note) = self.vault.notes.get(&rel) {
            if let Some(updated) = toggle_task_on_line(&note.raw_content, task.line) {
                if self.vault.save_text_file(&rel, &updated).is_ok() {
                    self.load_file(&rel, false);
                    self.status_msg = format!(
                        "{} {}",
                        if !task.checked { "☑ Completed:" } else { "☐ Reopened:" },
                        task.text
                    );
                }
            }
        }
    }

    pub fn format_tables_in_active_note(&mut self) {
        let Some(rel) = self.active_file.clone() else {
            return;
        };
        let Some(note) = self.vault.notes.get(&rel) else {
            return;
        };
        let (formatted, count) = format_markdown_tables(&note.raw_content);
        if count > 0 {
            if self.vault.save_text_file(&rel, &formatted).is_ok() {
                self.load_file(&rel, false);
                self.status_msg = format!("✦ Formatted {} table(s) in {}", count, rel);
            }
        } else {
            self.status_msg = "No Markdown tables found in current note.".to_string();
        }
    }

    fn follow_selected_wikilink(&mut self) {
        let Some(cur_rel) = self.active_file.clone() else {
            return;
        };
        let Some(wl) = self
            .vault
            .notes
            .get(&cur_rel)
            .and_then(|n| n.wikilinks.get(self.selected_link_idx))
            .cloned()
        else {
            return;
        };
        self.follow_wikilink_target(&wl.target, wl.subpath.as_deref());
    }

    fn jump_to_heading_in_current_note(&mut self, heading_query: &str) {
        if let Some(doc) = &self.parsed_note {
            let q = heading_query.trim_start_matches('^').to_ascii_lowercase();
            if let Some(h) = doc
                .headings
                .iter()
                .find(|h| h.text.to_ascii_lowercase().contains(&q))
            {
                self.note_scroll = h.line as u16;
                self.status_msg = format!("Jumped to § {}", h.text);
            }
        }
    }

    fn navigate_back(&mut self) {
        if let Some(prev) = self.nav_back_stack.pop() {
            if let Some(cur) = &self.active_file {
                self.nav_forward_stack.push(cur.clone());
            }
            self.open_file_and_switch_tab(&prev, false);
        }
    }

    fn navigate_forward(&mut self) {
        if let Some(next) = self.nav_forward_stack.pop() {
            if let Some(cur) = &self.active_file {
                self.nav_back_stack.push(cur.clone());
            }
            self.open_file_and_switch_tab(&next, false);
        }
    }

    fn handle_editor_key(&mut self, key: KeyEvent) {
        // Global editor shortcuts (work in BOTH Normal and Insert modes!)
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('s') => {
                    // save_active_editor reports success or the reason it failed in the status bar.
                    let _ = self.save_active_editor();
                    return;
                }
                KeyCode::Char('t') => {
                    if let Some(ed) = &mut self.editor {
                        let c = ed.format_tables_in_buffer();
                        self.status_msg =
                            format!("✦ Formatted {} Markdown table(s) in buffer", c);
                    }
                    return;
                }
                KeyCode::Char('k') => {
                    if let Some(ed) = &mut self.editor {
                        ed.insert_table_skeleton();
                        self.status_msg = "Inserted 3×2 Markdown table".to_string();
                    }
                    return;
                }
                KeyCode::Char('g') => {
                    self.open_image_picker();
                    return;
                }
                KeyCode::Char('p') => {
                    if let Some(ed) = &mut self.editor {
                        ed.split_preview = !ed.split_preview;
                    }
                    return;
                }
                KeyCode::Char('z') => {
                    if let Some(ed) = &mut self.editor {
                        ed.undo();
                    }
                    return;
                }
                KeyCode::Char('r') => {
                    if let Some(ed) = &mut self.editor {
                        ed.redo();
                    }
                    return;
                }
                KeyCode::Char('y') => {
                    if self.selection.is_some_and(|s| s.is_non_empty()) {
                        self.copy_selection_or_visible();
                    } else if let Some(line) = self
                        .editor
                        .as_ref()
                        .and_then(|e| e.lines.get(e.cursor_row))
                        .cloned()
                    {
                        self.perform_clipboard_copy(&line, "current line");
                    }
                    return;
                }
                KeyCode::Char('a') => {
                    self.copy_all_as_displayed();
                    return;
                }
                KeyCode::Char('q') => {
                    self.close_editor();
                    return;
                }
                _ => {}
            }
        }

        // Check `[[Wikilink]]` autocomplete navigation when active in Insert mode!
        let wl_candidates = self.editor_wikilink_candidates();
        if !wl_candidates.is_empty() {
            match key.code {
                KeyCode::Tab | KeyCode::Enter => {
                    let idx = self
                        .editor
                        .as_ref()
                        .map(|e| e.autocomplete_idx)
                        .unwrap_or(0)
                        .min(wl_candidates.len() - 1);
                    let chosen = wl_candidates[idx].clone();
                    if let Some(ed) = &mut self.editor {
                        ed.complete_wikilink(&chosen);
                    }
                    return;
                }
                KeyCode::Down => {
                    if let Some(ed) = &mut self.editor {
                        ed.autocomplete_idx = (ed.autocomplete_idx + 1) % wl_candidates.len();
                    }
                    return;
                }
                KeyCode::Up => {
                    if let Some(ed) = &mut self.editor {
                        ed.autocomplete_idx =
                            (ed.autocomplete_idx + wl_candidates.len() - 1) % wl_candidates.len();
                    }
                    return;
                }
                _ => {}
            }
        }

        let Some(ed) = &mut self.editor else {
            return;
        };

        // Standard cursor keys work identically in Normal and Insert modes
        match key.code {
            KeyCode::Up => {
                ed.move_up(1);
                return;
            }
            KeyCode::Down => {
                ed.move_down(1);
                return;
            }
            KeyCode::Left => {
                ed.move_left();
                return;
            }
            KeyCode::Right => {
                ed.move_right();
                return;
            }
            KeyCode::Home => {
                ed.cursor_col = 0;
                return;
            }
            KeyCode::End => {
                ed.cursor_col = ed.line_char_len(ed.cursor_row);
                return;
            }
            KeyCode::PageUp => {
                ed.move_up(15);
                return;
            }
            KeyCode::PageDown => {
                ed.move_down(15);
                return;
            }
            _ => {}
        }

        match ed.mode {
            EditorMode::Insert => match key.code {
                KeyCode::Esc => {
                    if self.config.vim_mode {
                        ed.mode = EditorMode::Normal;
                        ed.cursor_col = ed.cursor_col.saturating_sub(1);
                        self.status_msg = format!("NORMAL mode — {NORMAL_MODE_HINT}");
                    } else {
                        self.close_editor();
                    }
                }
                KeyCode::Enter => ed.insert_newline(),
                KeyCode::Backspace => ed.backspace(),
                KeyCode::Delete => ed.delete_char(),
                KeyCode::Tab => ed.insert_str("  "),
                KeyCode::Char(c) => ed.insert_char(c),
                _ => {}
            },
            EditorMode::Normal => {
                if let Some(prev) = ed.pending_key.take() {
                    match (prev, key.code) {
                        ('g', KeyCode::Char('g')) => {
                            ed.cursor_row = 0;
                            ed.clamp_col();
                        }
                        ('d', KeyCode::Char('d')) => {
                            let yanked = ed.delete_current_line();
                            let _ = copy_to_system_clipboard(
                                &yanked,
                                self.config.server.osc52_clipboard,
                            );
                        }
                        ('y', KeyCode::Char('y')) => {
                            let line = ed.lines[ed.cursor_row].clone();
                            ed.yank_buffer = Some(line.clone());
                            let _ = copy_to_system_clipboard(
                                &line,
                                self.config.server.osc52_clipboard,
                            );
                            self.status_msg = "✓ Copied line to clipboard".to_string();
                        }
                        _ => {}
                    }
                    return;
                }

                match key.code {
                    KeyCode::Esc => self.close_editor(),
                    KeyCode::Char('h') => ed.move_left(),
                    KeyCode::Char('j') => ed.move_down(1),
                    KeyCode::Char('k') => ed.move_up(1),
                    KeyCode::Char('l') => ed.move_right(),
                    KeyCode::Char('w') => ed.move_word_forward(),
                    KeyCode::Char('b') => ed.move_word_backward(),
                    KeyCode::Char('0') => ed.cursor_col = 0,
                    KeyCode::Char('$') => ed.cursor_col = ed.line_char_len(ed.cursor_row),
                    KeyCode::Char('G') => {
                        ed.cursor_row = ed.lines.len().saturating_sub(1);
                        ed.clamp_col();
                    }
                    KeyCode::Char('g') | KeyCode::Char('d') | KeyCode::Char('y') => {
                        if let KeyCode::Char(c) = key.code {
                            ed.pending_key = Some(c);
                        }
                    }
                    KeyCode::Char('i') => ed.mode = EditorMode::Insert,
                    KeyCode::Char('I') => {
                        ed.cursor_col = 0;
                        ed.mode = EditorMode::Insert;
                    }
                    KeyCode::Char('a') => {
                        let len = ed.line_char_len(ed.cursor_row);
                        if ed.cursor_col < len {
                            ed.cursor_col += 1;
                        }
                        ed.mode = EditorMode::Insert;
                    }
                    KeyCode::Char('A') => {
                        ed.cursor_col = ed.line_char_len(ed.cursor_row);
                        ed.mode = EditorMode::Insert;
                    }
                    KeyCode::Char('o') => ed.open_line(true),
                    KeyCode::Char('O') => ed.open_line(false),
                    KeyCode::Char('x') => ed.delete_char(),
                    KeyCode::Char('p') => ed.paste_line(true),
                    KeyCode::Char('P') => ed.paste_line(false),
                    KeyCode::Char('u') => {
                        ed.undo();
                    }
                    KeyCode::Char(':') => {
                        self.modal = ModalOverlay::CommandPrompt {
                            input: String::new(),
                        };
                    }
                    KeyCode::Enter => {
                        ed.move_down(1);
                        self.status_msg =
                            format!("You're in NORMAL mode (Vim keys) — {NORMAL_MODE_HINT}");
                    }
                    KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Tab | KeyCode::Delete => {
                        self.status_msg =
                            format!("You're in NORMAL mode (Vim keys) — {NORMAL_MODE_HINT}");
                    }
                    _ => {}
                }
            }
        }
    }

    /// Save (if needed) and close the editor. If the save fails the editor stays open so the
    /// changes aren't lost; `:q!` discards them explicitly.
    fn close_editor(&mut self) {
        if self.editor.as_ref().is_some_and(|e| e.dirty) && self.save_active_editor().is_err() {
            self.status_msg = format!(
                "{} Your changes are still open — fix the problem and press Ctrl+S, or type :q! to discard them.",
                self.status_msg
            );
            return;
        }
        self.editor = None;
    }

    /// The built-in editing test: every text file in the vault is checked for anything that
    /// would stop it from opening or saving, then opened in the real editor with the current
    /// settings and typed into (a character and Enter) to prove keystrokes reach the text.
    /// Nothing is saved; the screen is left exactly as it was.
    pub fn check_editing(&mut self) -> crate::vault::editability::VaultCheck {
        use crate::vault::editability::{self, Issue, Severity};
        let mut report = editability::check_vault(&self.vault);

        let saved_tab = self.tab;
        let saved_file = self.active_file.clone();
        let saved_editor = self.editor.take();
        let saved_status = std::mem::take(&mut self.status_msg);
        let saved_modal = std::mem::replace(&mut self.modal, ModalOverlay::None);
        let saved_selection = self.selection.take();

        let files: Vec<(String, std::path::PathBuf)> = self
            .vault
            .files
            .iter()
            .filter(|f| editability::opens_as_text(f))
            .map(|f| (f.rel_path.clone(), f.abs_path.clone()))
            .collect();
        for (rel, abs) in files {
            // Already known not to open, or a cloud-only file a read would download.
            if report.unopenable.contains(&rel) || editability::is_cloud_only(&abs) {
                continue;
            }
            self.editor = None;
            self.modal = ModalOverlay::None;
            self.tab = ActiveTab::Note;
            self.start_builtin_editor(Some(rel.clone()));
            let problem = match self.editor.as_ref().map(|e| e.lines.len()) {
                None => Some(format!(
                    "The editor won't open it: {}",
                    self.status_msg
                )),
                Some(before) => {
                    self.handle_key(KeyEvent::new(KeyCode::Char('Z'), KeyModifiers::NONE));
                    self.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    match &self.editor {
                        Some(ed)
                            if ed.dirty
                                && ed.lines.len() == before + 1
                                && ed.lines.first().is_some_and(|l| l == "Z") =>
                        {
                            None
                        }
                        Some(ed) => Some(format!(
                            "Typing doesn't reach the text — the editor ignored a letter and Enter in {} mode.",
                            ed.mode.label()
                        )),
                        None => Some("The editor closed while typing.".to_string()),
                    }
                }
            };
            if let Some(message) = problem {
                report.add(&rel, Issue::new(Severity::Error, message));
            }
        }

        self.editor = saved_editor;
        self.tab = saved_tab;
        self.active_file = saved_file;
        self.status_msg = saved_status;
        self.modal = saved_modal;
        self.selection = saved_selection;
        report.sort();
        report
    }

    /// `:doctor` — run the editing test and show the report.
    pub fn open_edit_check(&mut self) {
        let report = self.check_editing();
        let mut lines = report.report_lines();
        lines.push((crate::vault::editability::Severity::Info, String::new()));
        lines.push((
            crate::vault::editability::Severity::Info,
            format!(
                "Editor: opens ready to type · Vim keys {} · vault {}",
                if self.config.vim_mode {
                    "on (Esc → NORMAL, i to type again)"
                } else {
                    "off"
                },
                self.vault.root.display()
            ),
        ));
        self.status_msg = report.summary();
        self.modal = ModalOverlay::Report {
            title: " Editing check — j/k scroll · c copy report · Esc close ".to_string(),
            lines,
            scroll: 0,
        };
    }

    /// Cheap start-up warning: files whose saves would fail (read-only, locked, blocked).
    pub fn warn_unsavable_files(&mut self) {
        use crate::vault::editability::{Severity, check_access, opens_as_text};
        let blocked: Vec<&str> = self
            .vault
            .files
            .iter()
            .filter(|f| opens_as_text(f))
            .filter(|f| {
                check_access(&self.vault, f)
                    .iter()
                    .any(|i| i.severity == Severity::Error)
            })
            .map(|f| f.rel_path.as_str())
            .collect();
        if let Some(first) = blocked.first() {
            self.status_msg = if blocked.len() == 1 {
                format!("⚠ '{first}' can't be saved — type :doctor to see why")
            } else {
                format!(
                    "⚠ {} files can't be saved (e.g. '{first}') — type :doctor to see why",
                    blocked.len()
                )
            };
        }
    }

    pub fn open_image_picker(&mut self) {
        if self.editor.is_none() {
            let active_is_md = self
                .active_file
                .as_deref()
                .map(|p| self.vault.notes.contains_key(p))
                .unwrap_or(false);
            if !active_is_md {
                self.status_msg = "Open a Markdown note first to embed an image inline.".to_string();
                return;
            }
        }
        self.modal = ModalOverlay::ImagePicker {
            query: String::new(),
            selected: 0,
            size: None,
            use_markdown_syntax: false,
        };
    }

    pub fn filtered_vault_images(&self, query: &str) -> Vec<crate::vault::VaultFile> {
        let q = query.trim().to_ascii_lowercase();
        let mut imgs: Vec<crate::vault::VaultFile> = self
            .vault
            .image_files()
            .into_iter()
            .filter(|f| {
                q.is_empty()
                    || f.rel_path.to_ascii_lowercase().contains(&q)
                    || f.name.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        imgs.sort_by(|a, b| a.rel_path.to_ascii_lowercase().cmp(&b.rel_path.to_ascii_lowercase()));
        imgs
    }

    pub fn format_image_embed(
        &self,
        img: &crate::vault::VaultFile,
        size: Option<ImageSizeHint>,
        use_markdown_syntax: bool,
    ) -> String {
        let duplicate_name = self
            .vault
            .image_files()
            .iter()
            .filter(|f| f.name.eq_ignore_ascii_case(&img.name))
            .count()
            > 1;
        if use_markdown_syntax {
            let size_part = size.map(|h| h.suffix()).unwrap_or("");
            let encoded_path = img.rel_path.replace(' ', "%20");
            format!("![{}{}]({})", img.stem, size_part, encoded_path)
        } else {
            let target = if duplicate_name {
                img.rel_path.as_str()
            } else {
                img.name.as_str()
            };
            let size_part = size.map(|h| h.suffix()).unwrap_or("");
            format!("![[{}{}]]", target, size_part)
        }
    }

    pub fn insert_image_embed_into_active_note(&mut self, embed_line: &str, display_name: &str) {
        if let Some(ed) = &mut self.editor {
            ed.insert_image_embed(embed_line);
            self.status_msg = format!(
                "▣ Embedded '{}' at cursor (Ctrl+S to save)",
                display_name
            );
            return;
        }
        let Some(rel) = self.active_file.clone() else {
            return;
        };
        let Some(note) = self.vault.notes.get(&rel) else {
            return;
        };
        let mut updated = note.raw_content.clone();
        if !updated.ends_with('\n') {
            updated.push('\n');
        }
        if !updated.ends_with("\n\n") {
            updated.push('\n');
        }
        updated.push_str(embed_line);
        updated.push('\n');
        match self.vault.save_text_file(&rel, &updated) {
            Ok(_) => {
                self.load_file(&rel, false);
                self.status_msg = format!("▣ Embedded '{}' inline into {}", display_name, rel);
            }
            Err(e) => {
                self.status_msg = format!("Failed to embed image: {}", e);
            }
        }
    }

    pub fn editor_wikilink_candidates(&self) -> Vec<String> {
        let Some(ed) = &self.editor else {
            return Vec::new();
        };
        let Some(q) = ed.active_wikilink_query() else {
            return Vec::new();
        };
        let ql = q.to_ascii_lowercase();
        let prefer_images = ed.is_active_embed_query();
        let mut items: Vec<String> = self
            .vault
            .notes
            .values()
            .map(|n| n.stem.clone())
            .chain(
                self.vault
                    .files
                    .iter()
                    .filter(|f| f.kind != FileKind::Markdown)
                    .map(|f| f.name.clone()),
            )
            .filter(|name| ql.is_empty() || name.to_ascii_lowercase().contains(&ql))
            .collect();
        items.sort_by(|a, b| {
            if prefer_images {
                let a_img = crate::markdown::is_image_path(a);
                let b_img = crate::markdown::is_image_path(b);
                b_img
                    .cmp(&a_img)
                    .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
            } else {
                a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
            }
        });
        items.dedup();
        items.truncate(8);
        items
    }

    fn handle_todos_tab_key(&mut self, key: KeyEvent) {
        let total_lists = self.todo_docs.len() + 1; // 0 = All Vault Todos, 1..=N = individual files
        let rows = self.visible_todo_rows();

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                if !rows.is_empty() {
                    self.todo_item_cursor = (self.todo_item_cursor + 1).min(rows.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.todo_item_cursor = self.todo_item_cursor.saturating_sub(1);
            }
            KeyCode::Char(']') => {
                if total_lists > 1 {
                    self.selected_todo_list_idx = (self.selected_todo_list_idx + 1) % total_lists;
                    self.todo_item_cursor = 0;
                    if self.selected_todo_list_idx > 0 {
                        if let Some((rel, _)) = self.todo_docs.get(self.selected_todo_list_idx - 1) {
                            self.active_file = Some(rel.clone());
                        }
                    }
                }
            }
            KeyCode::Char('[') => {
                if total_lists > 1 {
                    self.selected_todo_list_idx =
                        (self.selected_todo_list_idx + total_lists - 1) % total_lists;
                    self.todo_item_cursor = 0;
                    if self.selected_todo_list_idx > 0 {
                        if let Some((rel, _)) = self.todo_docs.get(self.selected_todo_list_idx - 1) {
                            self.active_file = Some(rel.clone());
                        }
                    }
                }
            }
            KeyCode::Char(' ') | KeyCode::Enter => {
                if let Some(row) = rows.get(self.todo_item_cursor) {
                    let rel = row.file_rel.clone();
                    let idx = row.item_idx;
                    self.toggle_todo_item(&rel, idx);
                }
            }
            KeyCode::Char('a') => {
                self.open_add_todo_item_dialog();
            }
            KeyCode::Char('e') => {
                self.open_edit_todo_item_dialog();
            }
            KeyCode::Char('E') => {
                let rel = if self.selected_todo_list_idx > 0 {
                    self.todo_docs
                        .get(self.selected_todo_list_idx - 1)
                        .map(|(p, _)| p.clone())
                } else {
                    rows.get(self.todo_item_cursor)
                        .map(|r| r.file_rel.clone())
                };
                if let Some(rel) = rel {
                    self.pending_external_editor = Some((self.vault.root.join(&rel), 1));
                }
            }
            KeyCode::Char('J') => {
                if self.selected_todo_list_idx == 0 {
                    self.status_msg =
                        "Select a specific .todo list in the sidebar to reorder tasks.".to_string();
                    return;
                }
                if self.todo_filter != TodoFilter::All {
                    self.status_msg =
                        "Switch filter to [All] to reorder tasks cleanly.".to_string();
                    return;
                }
                if let Some(row) = rows.get(self.todo_item_cursor) {
                    let rel = row.file_rel.clone();
                    let idx = row.item_idx;
                    if let Some(mut doc) = self.todo_doc_for(&rel).cloned() {
                        if let Some(new_idx) = doc.move_item_down(idx) {
                            if self.save_todo_doc(&rel, &doc).is_ok() {
                                self.todo_item_cursor = new_idx;
                                self.status_msg = "Moved task down.".to_string();
                            }
                        }
                    }
                }
            }
            KeyCode::Char('K') => {
                if self.selected_todo_list_idx == 0 {
                    self.status_msg =
                        "Select a specific .todo list in the sidebar to reorder tasks.".to_string();
                    return;
                }
                if self.todo_filter != TodoFilter::All {
                    self.status_msg =
                        "Switch filter to [All] to reorder tasks cleanly.".to_string();
                    return;
                }
                if let Some(row) = rows.get(self.todo_item_cursor) {
                    let rel = row.file_rel.clone();
                    let idx = row.item_idx;
                    if let Some(mut doc) = self.todo_doc_for(&rel).cloned() {
                        if let Some(new_idx) = doc.move_item_up(idx) {
                            if self.save_todo_doc(&rel, &doc).is_ok() {
                                self.todo_item_cursor = new_idx;
                                self.status_msg = "Moved task up.".to_string();
                            }
                        }
                    }
                }
            }
            KeyCode::Char('x') | KeyCode::Delete => {
                if let Some(row) = rows.get(self.todo_item_cursor) {
                    let rel = row.file_rel.clone();
                    let idx = row.item_idx;
                    if let Some(mut doc) = self.todo_doc_for(&rel).cloned() {
                        if let Some(removed) = doc.remove_item(idx) {
                            if self.save_todo_doc(&rel, &doc).is_ok() {
                                self.status_msg = format!("Removed task '{}'", removed.text);
                            }
                        }
                    }
                }
            }
            KeyCode::Char('f') => {
                self.todo_filter = self.todo_filter.next();
                self.todo_item_cursor = 0;
                self.status_msg = format!("ToDo filter → {}", self.todo_filter.label());
            }
            KeyCode::Char('h') => {
                self.todo_show_log = !self.todo_show_log;
                self.status_msg = format!(
                    "Activity Log {}",
                    if self.todo_show_log { "shown" } else { "hidden" }
                );
            }
            KeyCode::Char('n') | KeyCode::Char('O') => {
                self.open_new_todo_dialog(false);
            }
            _ => {}
        }
    }

    fn handle_bases_tab_key(&mut self, key: KeyEvent) {
        let base_count = self.vault.base_files().len();
        let row_count = self
            .evaluated_base
            .as_ref()
            .map(|e| e.rows.len())
            .unwrap_or(0);

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                if row_count > 0 {
                    self.base_row_cursor = (self.base_row_cursor + 1).min(row_count - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.base_row_cursor = self.base_row_cursor.saturating_sub(1);
            }
            KeyCode::Char(']') => {
                if base_count > 0 {
                    self.selected_base_idx = (self.selected_base_idx + 1) % base_count;
                    self.base_view_idx = 0;
                    self.base_kind_override = None;
                    self.base_row_cursor = 0;
                    self.refresh_bases_state();
                }
            }
            KeyCode::Char('[') => {
                if base_count > 0 {
                    self.selected_base_idx =
                        (self.selected_base_idx + base_count - 1) % base_count;
                    self.base_view_idx = 0;
                    self.base_kind_override = None;
                    self.base_row_cursor = 0;
                    self.refresh_bases_state();
                }
            }
            KeyCode::Tab => {
                if let Some((_, spec)) = &self.active_base_spec {
                    if !spec.views.is_empty() {
                        self.base_view_idx = (self.base_view_idx + 1) % spec.views.len();
                        self.base_kind_override = None;
                        self.base_row_cursor = 0;
                        self.refresh_bases_state();
                    }
                }
            }
            KeyCode::Char('v') => {
                let current_kind = self
                    .evaluated_base
                    .as_ref()
                    .map(|e| e.kind)
                    .unwrap_or(BaseViewKind::Table);
                self.base_kind_override = Some(current_kind.next());
                self.refresh_bases_state();
            }
            KeyCode::Enter => {
                if let Some(rel) = self
                    .evaluated_base
                    .as_ref()
                    .and_then(|e| e.rows.get(self.base_row_cursor))
                    .map(|r| r.rel_path.clone())
                {
                    self.open_file_and_switch_tab(&rel, true);
                }
            }
            KeyCode::Char('e') => {
                if let Some((rel, _)) = &self.active_base_spec {
                    self.start_builtin_editor(Some(rel.clone()));
                }
            }
            KeyCode::Char('n') | KeyCode::Char('B') => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Create New Obsidian .base".to_string(),
                    prompt: "Path (e.g. Bases/Projects.base):".to_string(),
                    value: "Bases/New Database.base".to_string(),
                    action: InputAction::NewBase,
                };
            }
            _ => {}
        }
    }

    fn handle_mindmap_tab_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('m') {
            self.mind_mode = self.mind_mode.next();
            self.status_msg = format!("Mind Map Mode → {}", self.mind_mode.label());
            return;
        }

        match self.mind_mode {
            MindMapSubMode::HeadingTree => {
                let len = self.mind_nodes.len();
                match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        if len > 0 {
                            self.mind_selected_idx = (self.mind_selected_idx + 1) % len;
                            self.mind_pan = (0, 0);
                        }
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        if len > 0 {
                            self.mind_selected_idx = (self.mind_selected_idx + len - 1) % len;
                            self.mind_pan = (0, 0);
                        }
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        match map_step(&self.mind_nodes, self.mind_selected_idx, false) {
                            Some(i) => {
                                self.mind_selected_idx = i;
                                self.mind_pan = (0, 0);
                            }
                            None => self.mind_pan.0 -= 6,
                        }
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        match map_step(&self.mind_nodes, self.mind_selected_idx, true) {
                            Some(i) => {
                                self.mind_selected_idx = i;
                                self.mind_pan = (0, 0);
                            }
                            None => self.mind_pan.0 += 6,
                        }
                    }
                    KeyCode::Char('H') => self.mind_pan.0 -= 8,
                    KeyCode::Char('J') => self.mind_pan.1 += 3,
                    KeyCode::Char('K') => self.mind_pan.1 -= 3,
                    KeyCode::Char('0') | KeyCode::Char('f') => self.mind_pan = (0, 0),
                    KeyCode::Char('L') => {
                        self.mind_layout = self.mind_layout.toggle();
                        self.mind_pan = (0, 0);
                        self.refresh_mindmap_and_graph();
                        self.status_msg = format!("Mind Map Layout → {}", self.mind_layout.label());
                    }
                    KeyCode::Char('c') => {
                        self.mind_style = self.mind_style.toggle();
                        self.mind_pan = (0, 0);
                        self.refresh_mindmap_and_graph();
                        self.status_msg = format!("Mind Map Style → {}", self.mind_style.label());
                    }
                    KeyCode::Char('z') => self.mind_focus_selected(),
                    KeyCode::Char('Z') | KeyCode::Backspace => self.mind_unfocus(),
                    KeyCode::Char('a') => self.mind_open_edit_dialog(MindEditKind::AddChild),
                    KeyCode::Char('A') => self.mind_open_edit_dialog(MindEditKind::AddSibling),
                    KeyCode::Char('r') => self.mind_open_edit_dialog(MindEditKind::Rename),
                    KeyCode::Char('x') => self.mind_toggle_selected_task(),
                    KeyCode::Char('o') => self.mind_follow_first_link(),
                    KeyCode::Char('p') => {
                        self.mind_inspector = !self.mind_inspector;
                        self.status_msg = format!(
                            "Mind Map Inspector → {}",
                            if self.mind_inspector { "Shown" } else { "Hidden" }
                        );
                    }
                    KeyCode::Char(' ') => {
                        if let Some(node) = self.mind_nodes.get(self.mind_selected_idx) {
                            if node.has_children {
                                let id = node.id;
                                if !self.mind_collapsed.remove(&id) {
                                    self.mind_collapsed.insert(id);
                                }
                                self.refresh_mindmap();
                            }
                        }
                    }
                    KeyCode::Char('e') => {
                        // Toggle fold-all / expand-all branches!
                        if !self.mind_collapsed.is_empty() {
                            self.mind_collapsed.clear();
                            self.status_msg = "Mind Map: Expanded all branches".to_string();
                        } else if let Some(rel) = &self.active_file {
                            if let Some(note) = self.vault.notes.get(rel) {
                                let tree = build_note_mind_tree(
                                    note.display_title(),
                                    &note.raw_content,
                                    self.mind_include_bullets,
                                );
                                let mut ids = Vec::new();
                                tree.collect_branch_ids(&mut ids);
                                for id in ids {
                                    self.mind_collapsed.insert(id);
                                }
                                self.status_msg = "Mind Map: Folded all branches".to_string();
                            }
                        }
                        self.mind_pan = (0, 0);
                        self.refresh_mindmap_and_graph();
                    }
                    KeyCode::Char('d') => {
                        self.mind_include_bullets = !self.mind_include_bullets;
                        self.mind_pan = (0, 0);
                        self.refresh_mindmap_and_graph();
                        self.status_msg = if self.mind_include_bullets {
                            "Mind Map: Showing Headings + Bullets/Tasks".to_string()
                        } else {
                            "Mind Map: Showing Headings Only".to_string()
                        };
                    }
                    KeyCode::Enter => {
                        if let Some(node) = self.mind_nodes.get(self.mind_selected_idx) {
                            self.note_scroll = node.source_line as u16;
                            self.tab = ActiveTab::Note;
                        }
                    }
                    _ => {}
                }
            }
            MindMapSubMode::KnowledgeGraph => {
                if self.link_map_active() && self.handle_link_map_key(key) {
                    return;
                }
                let len = self.graph.as_ref().map(|g| g.nodes.len()).unwrap_or(0);
                match key.code {
                    KeyCode::Tab | KeyCode::Char('j') | KeyCode::Down => {
                        if len > 0 {
                            self.graph_selected_idx = (self.graph_selected_idx + 1) % len;
                        }
                    }
                    KeyCode::BackTab | KeyCode::Char('k') | KeyCode::Up => {
                        if len > 0 {
                            self.graph_selected_idx =
                                (self.graph_selected_idx + len - 1) % len;
                        }
                    }
                    KeyCode::Char('g') => {
                        self.graph_local_mode = !self.graph_local_mode;
                        self.graph_pan = (0.0, 0.0);
                        self.graph_zoom = 1.0;
                        self.refresh_mindmap_and_graph();
                        self.status_msg = if self.graph_local_mode {
                            format!("Graph Scope → Local ({}-hop)", self.graph_hops)
                        } else {
                            "Graph Scope → Global Vault".to_string()
                        };
                    }
                    KeyCode::Char('L') => {
                        self.graph_layout = self.graph_layout.toggle();
                        self.graph_pan = (0.0, 0.0);
                        self.graph_zoom = 1.0;
                        if self.graph_layout == GraphLayoutMode::LinkMap {
                            self.graph_local_mode = true;
                        }
                        self.reset_link_map();
                        self.refresh_graph();
                        self.status_msg = format!("Graph Layout → {}", self.graph_layout.label());
                    }
                    KeyCode::Char('O') => {
                        self.graph_show_orphans = !self.graph_show_orphans;
                        self.refresh_mindmap_and_graph();
                        self.status_msg = format!(
                            "Graph Orphans → {}",
                            if self.graph_show_orphans { "Shown" } else { "Hidden" }
                        );
                    }
                    KeyCode::Char('#') => {
                        self.graph_show_tags = !self.graph_show_tags;
                        self.refresh_mindmap_and_graph();
                        self.status_msg = format!(
                            "Graph #Tag Nodes → {}",
                            if self.graph_show_tags { "On" } else { "Off" }
                        );
                    }
                    KeyCode::Char(']') => {
                        self.graph_hops = (self.graph_hops + 1).min(4);
                        self.graph_local_mode = true;
                        self.reset_link_map();
                        self.refresh_graph();
                        self.status_msg = format!("Local Graph Depth → {} hops", self.graph_hops);
                    }
                    KeyCode::Char('[') => {
                        self.graph_hops = self.graph_hops.saturating_sub(1).max(1);
                        self.graph_local_mode = true;
                        self.reset_link_map();
                        self.refresh_graph();
                        self.status_msg = format!("Local Graph Depth → {} hop(s)", self.graph_hops);
                    }
                    KeyCode::Char('f') => {
                        self.graph_filtering = true;
                        self.status_msg =
                            "Filter graph (text, #tag, or path:folder) — Enter apply, Esc clear"
                                .to_string();
                    }
                    KeyCode::Esc => {
                        if !self.graph_filter.is_empty() {
                            self.graph_filter.clear();
                            self.reset_link_map();
                            self.refresh_graph();
                            self.status_msg = "Cleared graph filter.".to_string();
                        }
                    }
                    KeyCode::Char('+') | KeyCode::Char('=') => {
                        self.graph_zoom = (self.graph_zoom * 1.2).min(4.0);
                    }
                    KeyCode::Char('-') => {
                        self.graph_zoom = (self.graph_zoom / 1.2).max(0.25);
                    }
                    KeyCode::Left | KeyCode::Char('h') => self.graph_pan.0 -= 15.0 / self.graph_zoom,
                    KeyCode::Right | KeyCode::Char('l') => self.graph_pan.0 += 15.0 / self.graph_zoom,
                    KeyCode::Char('w') => self.graph_pan.1 += 12.0 / self.graph_zoom,
                    KeyCode::Char('s') => self.graph_pan.1 -= 12.0 / self.graph_zoom,
                    KeyCode::Char('0') => {
                        self.graph_pan = (0.0, 0.0);
                        self.graph_zoom = 1.0;
                    }
                    KeyCode::Enter => {
                        if let Some(node) = self
                            .graph
                            .as_ref()
                            .and_then(|g| g.nodes.get(self.graph_selected_idx))
                            .cloned()
                        {
                            if !node.is_tag_node {
                                self.load_file(&node.rel_path, true);
                                self.graph_pan = (0.0, 0.0);
                                self.graph_zoom = 1.0;
                                self.status_msg = format!("Centered graph on '{}'", node.label);
                            }
                        }
                    }
                    KeyCode::Char('o') => {
                        if let Some(node) = self
                            .graph
                            .as_ref()
                            .and_then(|g| g.nodes.get(self.graph_selected_idx))
                            .cloned()
                        {
                            if !node.is_tag_node {
                                self.open_file_and_switch_tab(&node.rel_path, true);
                            }
                        }
                    }
                    _ => {}
                }
            }
            MindMapSubMode::CanvasBoard => {
                let canvas_count = self.vault.canvas_files().len();
                let node_count = self
                    .active_canvas
                    .as_ref()
                    .map(|(_, d)| d.nodes.len())
                    .unwrap_or(0);
                match key.code {
                    KeyCode::Tab | KeyCode::Char('j') | KeyCode::Down => {
                        if node_count > 0 {
                            self.canvas_selected_node =
                                (self.canvas_selected_node + 1) % node_count;
                        }
                    }
                    KeyCode::BackTab | KeyCode::Char('k') | KeyCode::Up => {
                        if node_count > 0 {
                            self.canvas_selected_node =
                                (self.canvas_selected_node + node_count - 1) % node_count;
                        }
                    }
                    KeyCode::Char(']') => {
                        if canvas_count > 0 {
                            self.selected_canvas_idx =
                                (self.selected_canvas_idx + 1) % canvas_count;
                            self.canvas_pan = (0.0, 0.0);
                            self.canvas_zoom = 1.0;
                            self.refresh_canvas_state();
                        }
                    }
                    KeyCode::Char('[') => {
                        if canvas_count > 0 {
                            self.selected_canvas_idx =
                                (self.selected_canvas_idx + canvas_count - 1) % canvas_count;
                            self.canvas_pan = (0.0, 0.0);
                            self.canvas_zoom = 1.0;
                            self.refresh_canvas_state();
                        }
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        self.canvas_pan.0 -= 60.0 / self.canvas_zoom;
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        self.canvas_pan.0 += 60.0 / self.canvas_zoom;
                    }
                    KeyCode::Char('w') => self.canvas_pan.1 -= 45.0 / self.canvas_zoom,
                    KeyCode::Char('s') => self.canvas_pan.1 += 45.0 / self.canvas_zoom,
                    KeyCode::Char('0') | KeyCode::Char('f') => {
                        self.canvas_pan = (0.0, 0.0);
                        self.canvas_zoom = 1.0;
                    }
                    KeyCode::Char('H') => self.nudge_canvas_node(-40, 0),
                    KeyCode::Char('L') => self.nudge_canvas_node(40, 0),
                    KeyCode::Char('K') => self.nudge_canvas_node(0, -30),
                    KeyCode::Char('J') => self.nudge_canvas_node(0, 30),
                    KeyCode::Char('+') | KeyCode::Char('=') => {
                        self.canvas_zoom = (self.canvas_zoom * 1.2).min(3.5);
                    }
                    KeyCode::Char('-') => {
                        self.canvas_zoom = (self.canvas_zoom / 1.2).max(0.2);
                    }
                    KeyCode::Char('a') => {
                        self.modal = ModalOverlay::InputDialog {
                            title: "Add Text Card to .canvas".to_string(),
                            prompt: "Card title / Markdown text:".to_string(),
                            value: String::new(),
                            action: InputAction::AddCanvasNode,
                        };
                    }
                    KeyCode::Char('A') => {
                        let default_file = self.active_file.clone().unwrap_or_default();
                        self.modal = ModalOverlay::InputDialog {
                            title: "Add Vault Note Card to .canvas".to_string(),
                            prompt: "Vault note path (e.g. Welcome to Orbit KB.md):".to_string(),
                            value: default_file,
                            action: InputAction::AddCanvasFileNode,
                        };
                    }
                    KeyCode::Char('e') => {
                        if let Some((_, doc)) = &self.active_canvas {
                            if let Some(node) = doc.nodes.get(self.canvas_selected_node) {
                                let cur_text = node
                                    .text
                                    .clone()
                                    .or_else(|| node.label.clone())
                                    .unwrap_or_default();
                                self.modal = ModalOverlay::InputDialog {
                                    title: "Edit Canvas Card Text".to_string(),
                                    prompt: "Card content (use \\n for new lines):".to_string(),
                                    value: cur_text.replace('\n', "\\n"),
                                    action: InputAction::EditCanvasNode(self.canvas_selected_node),
                                };
                            }
                        }
                    }
                    KeyCode::Char('x') => {
                        if let Some((rel, doc)) = &mut self.active_canvas {
                            if doc.delete_node(self.canvas_selected_node) {
                                if self.canvas_selected_node >= doc.nodes.len()
                                    && !doc.nodes.is_empty()
                                {
                                    self.canvas_selected_node = doc.nodes.len() - 1;
                                }
                                self.canvas_link_source = None;
                                if let Ok(json) = doc.to_pretty_json() {
                                    let _ = self.vault.save_text_file(rel, &json);
                                    self.status_msg = "Deleted card & saved .canvas.".to_string();
                                }
                            }
                        }
                    }
                    KeyCode::Char('c') => {
                        if let Some(src) = self.canvas_link_source.take() {
                            if let Some((rel, doc)) = &mut self.active_canvas {
                                doc.add_edge(src, self.canvas_selected_node, None);
                                if let Ok(json) = doc.to_pretty_json() {
                                    let _ = self.vault.save_text_file(rel, &json);
                                    self.status_msg = "Connected canvas cards & saved.".to_string();
                                }
                            }
                        } else if node_count > 0 {
                            self.canvas_link_source = Some(self.canvas_selected_node);
                            self.status_msg =
                                "Select target card and press [c] again to connect edge."
                                    .to_string();
                        }
                    }
                    KeyCode::Char('N') => {
                        self.modal = ModalOverlay::InputDialog {
                            title: "Create New Obsidian .canvas".to_string(),
                            prompt: "Path (e.g. Canvases/Ideas.canvas):".to_string(),
                            value: "Canvases/New Canvas.canvas".to_string(),
                            action: InputAction::NewCanvas,
                        };
                    }
                    KeyCode::Enter => {
                        let file_target = self
                            .active_canvas
                            .as_ref()
                            .and_then(|(_, d)| d.nodes.get(self.canvas_selected_node))
                            .and_then(|n| n.file.clone());
                        if let Some(f) = file_target {
                            if let Some(resolved) = self.vault.resolve_link_target(&f) {
                                self.open_file_and_switch_tab(&resolved, true);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn nudge_canvas_node(&mut self, dx: i64, dy: i64) {
        if let Some((rel, doc)) = &mut self.active_canvas {
            if let Some(node) = doc.nodes.get_mut(self.canvas_selected_node) {
                node.x += dx;
                node.y += dy;
                if let Ok(json) = doc.to_pretty_json() {
                    let rel_clone = rel.clone();
                    let _ = std::fs::write(self.vault.root.join(rel_clone), json);
                }
            }
        }
    }

    fn handle_transfers_tab_key(&mut self, key: KeyEvent) {
        // Optional SSH & Remote toggles work whether enabled or disabled!
        match key.code {
            KeyCode::Char('E') => {
                self.toggle_remote_server();
                return;
            }
            KeyCode::Char('O') => {
                self.config.server.osc52_clipboard = !self.config.server.osc52_clipboard;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "OSC 52 SSH Clipboard → {}",
                    if self.config.server.osc52_clipboard {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
                return;
            }
            KeyCode::Char('B') => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Set Remote Server Bind Address".to_string(),
                    prompt: "Bind address (default 127.0.0.1:7878):".to_string(),
                    value: self.config.server.bind_addr.clone(),
                    action: InputAction::SetBindAddr,
                };
                return;
            }
            KeyCode::Char('H') => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Set SSH Host Hint (Optional)".to_string(),
                    prompt: "SSH hostname (e.g. ssh-kb.yourdomain.com):".to_string(),
                    value: self.config.server.ssh_host_hint.clone().unwrap_or_default(),
                    action: InputAction::SetSshHost,
                };
                return;
            }
            KeyCode::Char('U') => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Set Cloudflare Tunnel Public Base URL".to_string(),
                    prompt: "Public URL (e.g. https://kb.yourdomain.com):".to_string(),
                    value: self.config.server.public_url.clone().unwrap_or_default(),
                    action: InputAction::SetPublicUrl,
                };
                return;
            }
            KeyCode::Char('u') => {
                self.open_fetch_url_dialog();
                return;
            }
            _ => {}
        }

        if !self.config.server.enabled {
            if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
                self.toggle_remote_server();
            }
            return;
        }

        let files_len = self.vault.files.len();
        let shares = self.transfer_reg.list_active_shares();
        let shares_len = shares.len();

        match key.code {
            KeyCode::Tab | KeyCode::Left | KeyCode::Right | KeyCode::Char('h') | KeyCode::Char('l') => {
                self.transfer_focus_shares = !self.transfer_focus_shares;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if self.transfer_focus_shares {
                    if shares_len > 0 {
                        self.transfer_share_cursor =
                            (self.transfer_share_cursor + 1).min(shares_len - 1);
                    }
                } else if files_len > 0 {
                    self.transfer_file_cursor =
                        (self.transfer_file_cursor + 1).min(files_len - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if self.transfer_focus_shares {
                    self.transfer_share_cursor = self.transfer_share_cursor.saturating_sub(1);
                } else {
                    self.transfer_file_cursor = self.transfer_file_cursor.saturating_sub(1);
                }
            }
            KeyCode::Char('d') | KeyCode::Enter if !self.transfer_focus_shares => {
                if let Some(vf) = self.vault.files.get(self.transfer_file_cursor).cloned() {
                    self.share_file_or_dir(&vf.rel_path, false);
                }
            }
            KeyCode::Char('c') | KeyCode::Enter if self.transfer_focus_shares => {
                if let Some(s) = shares.get(self.transfer_share_cursor) {
                    let addr = self.transfer_reg.actual_addr();
                    let base = self.config.effective_base_url(addr.as_deref());
                    let url = self.transfer_reg.share_url(&base, s);
                    self.perform_clipboard_copy(&url, "download link");
                }
            }
            KeyCode::Char('x') if self.transfer_focus_shares => {
                if let Some(s) = shares.get(self.transfer_share_cursor) {
                    self.transfer_reg.revoke_token(&s.token);
                    self.status_msg = format!("Revoked download token for {}", s.rel_path);
                }
            }
            KeyCode::Char('Z') => {
                self.share_file_or_dir(".", true);
            }
            KeyCode::Char('P') => {
                let addr = self.transfer_reg.actual_addr();
                let base = self.config.effective_base_url(addr.as_deref());
                let portal = self.transfer_reg.portal_url(&base);
                self.perform_clipboard_copy(&portal, "Web Portal URL");
            }
            _ => {}
        }
    }

    fn handle_settings_tab_key(&mut self, key: KeyEvent) {
        const TOTAL_SETTINGS: usize = 11;
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.settings_cursor = (self.settings_cursor + 1) % TOTAL_SETTINGS;
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.settings_cursor =
                    (self.settings_cursor + TOTAL_SETTINGS - 1) % TOTAL_SETTINGS;
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                self.adjust_setting(true);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.adjust_setting(false);
            }
            KeyCode::Char('s') => {
                match self.persist_settings() {
                    Ok(p) => self.status_msg = format!("✓ Saved settings to {}", p.display()),
                    Err(e) => self.status_msg = format!("Config save error: {}", e),
                }
            }
            KeyCode::Char('U') => {
                self.trigger_update_action();
            }
            KeyCode::Char('I') => {
                self.trigger_install_launcher();
            }
            _ => {}
        }
    }

    fn adjust_setting(&mut self, forward: bool) {
        match self.settings_cursor {
            0 => {
                self.open_vault_picker(false);
            }
            1 => {
                let next = if forward {
                    Theme::next_name(self.theme.name)
                } else {
                    Theme::prev_name(self.theme.name)
                };
                self.config.theme = next.to_string();
                self.theme = Theme::by_name(next);
                let _ = self.persist_settings();
                self.status_msg = format!("Theme → {} (saved)", self.theme.name);
            }
            2 => {
                self.config.border_style = if forward {
                    self.config.border_style.next()
                } else {
                    self.config.border_style.prev()
                };
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Border Style → {} (saved)",
                    self.config.border_style.label()
                );
            }
            3 => {
                self.config.icon_set = if forward {
                    self.config.icon_set.next()
                } else {
                    self.config.icon_set.prev()
                };
                let _ = self.persist_settings();
                self.status_msg = format!("Icon Set → {} (saved)", self.config.icon_set.label());
            }
            4 => {
                self.config.compact_mode = !self.config.compact_mode;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Compact Mode → {} (saved)",
                    if self.config.compact_mode {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
            }
            5 => {
                self.config.vim_mode = !self.config.vim_mode;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Editor Vim Keys → {} (saved)",
                    if self.config.vim_mode {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
            }
            6 => {
                self.config.auto_format_tables_on_save = !self.config.auto_format_tables_on_save;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Auto-Format Tables → {} (saved)",
                    if self.config.auto_format_tables_on_save {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
            }
            7 => {
                self.config.show_backlinks_panel = !self.config.show_backlinks_panel;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Backlinks Drawer → {} (saved)",
                    if self.config.show_backlinks_panel {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
            }
            8 => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Daily Notes Folder".to_string(),
                    prompt: "Folder inside vault for daily notes:".to_string(),
                    value: self.config.daily_notes_folder.clone(),
                    action: InputAction::SetDailyFolder,
                };
            }
            9 => {
                self.modal = ModalOverlay::InputDialog {
                    title: "Attachments Folder".to_string(),
                    prompt: "Folder inside vault for fetched/uploaded attachments:".to_string(),
                    value: self.config.attachments_folder.clone(),
                    action: InputAction::SetAttachmentsFolder,
                };
            }
            10 => {
                self.config.auto_check_updates = !self.config.auto_check_updates;
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Auto-Check Updates → {} (saved)",
                    if self.config.auto_check_updates {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                );
            }
            _ => {}
        }
    }

    fn open_new_note_dialog(&mut self) {
        let prefix = self.selected_tree_folder();
        let (title, prompt) = if prefix.is_empty() {
            (
                "Create New Note (Vault Root)".to_string(),
                "Type note name or Folder/Name (.md added automatically):".to_string(),
            )
        } else {
            (
                format!("Create New Note in {}", prefix),
                format!(
                    "Type filename inside {} (.md added automatically):",
                    prefix
                ),
            )
        };
        self.modal = ModalOverlay::InputDialog {
            title,
            prompt,
            value: prefix,
            action: InputAction::NewNote,
        };
    }

    fn open_new_folder_dialog(&mut self) {
        let prefix = self.selected_tree_folder();
        let title = if prefix.is_empty() {
            "Create New Folder".to_string()
        } else {
            format!("Create New Subfolder in {}", prefix)
        };
        self.modal = ModalOverlay::InputDialog {
            title,
            prompt: "Folder path (e.g. Projects/Specs):".to_string(),
            value: prefix,
            action: InputAction::NewFolder,
        };
    }

    fn open_fetch_url_dialog(&mut self) {
        self.modal = ModalOverlay::InputDialog {
            title: "Fetch External URL / Attachment into Vault".to_string(),
            prompt: format!(
                "Enter https:// URL (saves into '{}/' or clips HTML to .md):",
                self.config.attachments_folder
            ),
            value: String::new(),
            action: InputAction::FetchUrl,
        };
    }

    fn open_property_editor(&mut self) {
        let Some(rel) = &self.active_file else {
            return;
        };
        let Some(note) = self.vault.notes.get(rel) else {
            return;
        };
        let mut entries: Vec<(String, String)> = Vec::new();
        if let Some(fm) = &note.frontmatter {
            if let Some(map) = fm.as_mapping() {
                for (k, v) in map {
                    entries.push((k.clone(), v.to_display_string()));
                }
            }
        }
        if entries.is_empty() {
            entries.push(("title".to_string(), note.stem.clone()));
            entries.push(("tags".to_string(), String::new()));
            entries.push(("status".to_string(), "active".to_string()));
        }
        self.modal = ModalOverlay::PropertyEditor {
            entries,
            selected: 0,
            editing_key: false,
            editing_active: false,
        };
    }

    fn handle_modal_key(&mut self, key: KeyEvent) {
        let current_modal = std::mem::replace(&mut self.modal, ModalOverlay::None);
        match current_modal {
            ModalOverlay::None => {}
            ModalOverlay::Help => {
                if !matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter) {
                    self.modal = ModalOverlay::Help;
                }
            }
            ModalOverlay::Report {
                title,
                lines,
                mut scroll,
            } => {
                let last = lines.len().saturating_sub(1);
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => return,
                    KeyCode::Char('j') | KeyCode::Down => scroll = (scroll + 1).min(last),
                    KeyCode::Char('k') | KeyCode::Up => scroll = scroll.saturating_sub(1),
                    KeyCode::PageDown | KeyCode::Char(' ') => scroll = (scroll + 15).min(last),
                    KeyCode::PageUp => scroll = scroll.saturating_sub(15),
                    KeyCode::Char('g') | KeyCode::Home => scroll = 0,
                    KeyCode::Char('G') | KeyCode::End => scroll = last,
                    KeyCode::Char('c') | KeyCode::Char('y') => {
                        let text: String = lines
                            .iter()
                            .map(|(_, l)| format!("{l}\n"))
                            .collect();
                        self.perform_clipboard_copy(&text, "editing check report");
                    }
                    _ => {}
                }
                self.modal = ModalOverlay::Report {
                    title,
                    lines,
                    scroll,
                };
            }
            ModalOverlay::SharePopup {
                entry,
                direct_url,
                portal_url,
                mut copied_osc52,
            } => match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {}
                KeyCode::Char('c') => {
                    copied_osc52 =
                        copy_to_system_clipboard(&direct_url, self.config.server.osc52_clipboard)
                            .is_ok();
                    self.modal = ModalOverlay::SharePopup {
                        entry,
                        direct_url,
                        portal_url,
                        copied_osc52,
                    };
                }
                KeyCode::Char('p') => {
                    let _ = copy_to_system_clipboard(
                        &portal_url,
                        self.config.server.osc52_clipboard,
                    );
                    self.status_msg = format!("✓ Copied Portal URL: {}", portal_url);
                }
                _ => {
                    self.modal = ModalOverlay::SharePopup {
                        entry,
                        direct_url,
                        portal_url,
                        copied_osc52,
                    };
                }
            },
            ModalOverlay::FuzzySearch {
                mut query,
                mut selected,
                mut results,
            } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Down => {
                    if !results.is_empty() {
                        selected = (selected + 1) % results.len();
                    }
                    self.modal = ModalOverlay::FuzzySearch {
                        query,
                        selected,
                        results,
                    };
                }
                KeyCode::Up => {
                    if !results.is_empty() {
                        selected = (selected + results.len() - 1) % results.len();
                    }
                    self.modal = ModalOverlay::FuzzySearch {
                        query,
                        selected,
                        results,
                    };
                }
                KeyCode::Enter => {
                    if let Some(hit) = results.get(selected) {
                        let rel = hit.rel_path.clone();
                        let line = hit.line;
                        self.open_file_and_switch_tab(&rel, true);
                        if let Some(l) = line {
                            self.note_scroll = l as u16;
                        }
                    }
                }
                KeyCode::Backspace => {
                    query.pop();
                    results = self.compute_fuzzy_results(&query);
                    selected = 0;
                    self.modal = ModalOverlay::FuzzySearch {
                        query,
                        selected,
                        results,
                    };
                }
                KeyCode::Char(c) => {
                    query.push(c);
                    results = self.compute_fuzzy_results(&query);
                    selected = 0;
                    self.modal = ModalOverlay::FuzzySearch {
                        query,
                        selected,
                        results,
                    };
                }
                _ => {
                    self.modal = ModalOverlay::FuzzySearch {
                        query,
                        selected,
                        results,
                    };
                }
            },
            ModalOverlay::CommandPrompt { mut input } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    self.execute_colon_command(input.trim());
                }
                KeyCode::Backspace => {
                    input.pop();
                    self.modal = ModalOverlay::CommandPrompt { input };
                }
                KeyCode::Char(c) => {
                    input.push(c);
                    self.modal = ModalOverlay::CommandPrompt { input };
                }
                _ => {
                    self.modal = ModalOverlay::CommandPrompt { input };
                }
            },
            ModalOverlay::InputDialog {
                title,
                prompt,
                mut value,
                action,
            } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    self.complete_input_action(action, value.trim());
                }
                KeyCode::Backspace => {
                    value.pop();
                    self.modal = ModalOverlay::InputDialog {
                        title,
                        prompt,
                        value,
                        action,
                    };
                }
                KeyCode::Char(c) => {
                    value.push(c);
                    self.modal = ModalOverlay::InputDialog {
                        title,
                        prompt,
                        value,
                        action,
                    };
                }
                _ => {
                    self.modal = ModalOverlay::InputDialog {
                        title,
                        prompt,
                        value,
                        action,
                    };
                }
            },
            ModalOverlay::PropertyEditor {
                mut entries,
                mut selected,
                mut editing_key,
                mut editing_active,
            } => {
                if editing_active {
                    match key.code {
                        KeyCode::Esc | KeyCode::Enter => {
                            editing_active = false;
                        }
                        KeyCode::Tab => {
                            editing_key = !editing_key;
                        }
                        KeyCode::Backspace => {
                            if let Some((k, v)) = entries.get_mut(selected) {
                                if editing_key {
                                    k.pop();
                                } else {
                                    v.pop();
                                }
                            }
                        }
                        KeyCode::Char(c) => {
                            if let Some((k, v)) = entries.get_mut(selected) {
                                if editing_key {
                                    k.push(c);
                                } else {
                                    v.push(c);
                                }
                            }
                        }
                        _ => {}
                    }
                    self.modal = ModalOverlay::PropertyEditor {
                        entries,
                        selected,
                        editing_key,
                        editing_active,
                    };
                } else {
                    match key.code {
                        KeyCode::Esc => {
                            self.save_property_editor(&entries);
                        }
                        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            self.save_property_editor(&entries);
                        }
                        KeyCode::Char('j') | KeyCode::Down => {
                            if !entries.is_empty() {
                                selected = (selected + 1) % entries.len();
                            }
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                        KeyCode::Char('k') | KeyCode::Up => {
                            if !entries.is_empty() {
                                selected = (selected + entries.len() - 1) % entries.len();
                            }
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                        KeyCode::Enter | KeyCode::Char('e') => {
                            editing_active = true;
                            editing_key = false;
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                        KeyCode::Char('a') => {
                            entries.push(("property".to_string(), "value".to_string()));
                            selected = entries.len() - 1;
                            editing_active = true;
                            editing_key = true;
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                        KeyCode::Char('x') => {
                            if !entries.is_empty() {
                                entries.remove(selected);
                                if selected >= entries.len() && !entries.is_empty() {
                                    selected = entries.len() - 1;
                                }
                            }
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                        _ => {
                            self.modal = ModalOverlay::PropertyEditor {
                                entries,
                                selected,
                                editing_key,
                                editing_active,
                            };
                        }
                    }
                }
            }
            ModalOverlay::ImagePicker {
                mut query,
                mut selected,
                mut size,
                mut use_markdown_syntax,
            } => {
                let cycle_size = |cur: Option<ImageSizeHint>, forward: bool| -> Option<ImageSizeHint> {
                    let order = [
                        None,
                        Some(ImageSizeHint::Small),
                        Some(ImageSizeHint::Medium),
                        Some(ImageSizeHint::Large),
                        Some(ImageSizeHint::Full),
                    ];
                    let pos = order.iter().position(|x| *x == cur).unwrap_or(0);
                    let next = if forward {
                        (pos + 1) % order.len()
                    } else {
                        (pos + order.len() - 1) % order.len()
                    };
                    order[next]
                };

                match key.code {
                    KeyCode::Esc => {}
                    KeyCode::Down => {
                        let count = self.filtered_vault_images(&query).len();
                        if count > 0 {
                            selected = (selected + 1) % count;
                        }
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Up => {
                        let count = self.filtered_vault_images(&query).len();
                        if count > 0 {
                            selected = (selected + count - 1) % count;
                        }
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let count = self.filtered_vault_images(&query).len();
                        if count > 0 {
                            selected = (selected + 1) % count;
                        }
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let count = self.filtered_vault_images(&query).len();
                        if count > 0 {
                            selected = (selected + count - 1) % count;
                        }
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Right => {
                        size = cycle_size(size, true);
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Left => {
                        size = cycle_size(size, false);
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Tab => {
                        use_markdown_syntax = !use_markdown_syntax;
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Enter => {
                        let imgs = self.filtered_vault_images(&query);
                        if let Some(img) = imgs.get(selected) {
                            let embed = self.format_image_embed(img, size, use_markdown_syntax);
                            self.insert_image_embed_into_active_note(&embed, &img.name);
                        } else {
                            self.status_msg = "No matching image selected.".to_string();
                        }
                    }
                    KeyCode::Backspace => {
                        query.pop();
                        selected = 0;
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        query.push(c);
                        selected = 0;
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                    _ => {
                        self.modal = ModalOverlay::ImagePicker {
                            query,
                            selected,
                            size,
                            use_markdown_syntax,
                        };
                    }
                }
            }
            ModalOverlay::VaultPicker(state) => {
                self.handle_vault_hub_key(state, key);
            }
            ModalOverlay::UpdateDialog {
                current,
                latest,
                release_url,
                release_notes,
            } => match key.code {
                KeyCode::Enter | KeyCode::Char('u') | KeyCode::Char('U') => {
                    self.pending_self_update = true;
                    self.status_msg = format!("Updating Orbit KB v{} → v{}...", current, latest);
                }
                KeyCode::Esc | KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('q') => {
                    self.status_msg = format!(
                        "Skipped v{} for now — press [5] then [U] anytime to update.",
                        latest
                    );
                }
                KeyCode::Char('d') | KeyCode::Char('D') => {
                    self.config.auto_check_updates = false;
                    let _ = self.persist_settings();
                    self.status_msg =
                        "Disabled auto update checks on launch (re-enable anytime in 5 Settings)."
                            .to_string();
                }
                _ => {
                    self.modal = ModalOverlay::UpdateDialog {
                        current,
                        latest,
                        release_url,
                        release_notes,
                    };
                }
            },
        }
    }

    fn handle_vault_hub_key(&mut self, mut state: VaultHubState, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match state.mode {
            VaultHubMode::Library => match key.code {
                KeyCode::Esc => {
                    // Close modal cleanly
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if !state.detected.is_empty() {
                        state.selected = (state.selected + 1) % state.detected.len();
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    if !state.detected.is_empty() {
                        state.selected =
                            (state.selected + state.detected.len() - 1) % state.detected.len();
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    state.mode = VaultHubMode::CreateNew;
                    state.new_field = 0;
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('p') | KeyCode::Tab => {
                    state.mode = VaultHubMode::AddOrImport;
                    state.import_into_orbit = false;
                    state.add_field = 1;
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('i') | KeyCode::Char('I') => {
                    state.mode = VaultHubMode::AddOrImport;
                    state.import_into_orbit = true;
                    if let Some(choice) = state.detected.get(state.selected) {
                        state.source_path = format_path_with_tilde(&choice.path);
                        state.display_name = choice.name.clone();
                        state.add_field = 2;
                    } else {
                        state.add_field = 1;
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('b') | KeyCode::Char('B') => {
                    let start = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
                    state.enter_browser(start, BrowsePurpose::AddOrImportSource);
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('s') => {
                    state.mode = VaultHubMode::CreateNew;
                    if state.new_name.trim().is_empty() {
                        state.new_name = "My Orbit Vault".to_string();
                    }
                    state.new_template = VaultTemplate::Clean;
                    state.new_field = 0;
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('x') | KeyCode::Delete => {
                    if let Some(choice) = state.detected.get(state.selected).cloned() {
                        if choice.is_registered {
                            match self.config.remove_vault(&choice.path) {
                                Ok(true) => {
                                    state.refresh_detected();
                                    state.feedback = Some((
                                        format!(
                                            "Removed '{}' from Orbit Library (files on disk untouched)",
                                            choice.name
                                        ),
                                        false,
                                    ));
                                }
                                Ok(false) => {
                                    state.feedback = Some((
                                        "Vault is auto-detected from disk (not in saved library)"
                                            .to_string(),
                                        false,
                                    ));
                                }
                                Err(e) => {
                                    state.feedback =
                                        Some((format!("Could not remove vault: {}", e), true));
                                }
                            }
                        } else {
                            state.feedback = Some((
                                format!(
                                    "'{}' is auto-detected on disk (not saved in Orbit Library)",
                                    choice.name
                                ),
                                false,
                            ));
                        }
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    state.refresh_detected();
                    state.feedback = Some((
                        format!("Refreshed — {} vault(s) found", state.detected.len()),
                        false,
                    ));
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Enter | KeyCode::Char('o') => {
                    if let Some(choice) = state.detected.get(state.selected) {
                        let kind = if choice.source.to_lowercase().contains("obsidian") {
                            "obsidian"
                        } else if choice.source.to_lowercase().contains("import") {
                            "imported"
                        } else if choice.source.to_lowercase().contains("orbit") {
                            "orbit"
                        } else {
                            "linked"
                        };
                        self.switch_vault_with_meta(
                            choice.path.clone(),
                            Some(&choice.name),
                            kind,
                            true,
                        );
                    } else {
                        state.mode = VaultHubMode::CreateNew;
                        state.new_field = 0;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                }
                _ => {
                    self.modal = ModalOverlay::VaultPicker(state);
                }
            },
            VaultHubMode::CreateNew => match key.code {
                KeyCode::Esc => {
                    state.mode = VaultHubMode::Library;
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Tab | KeyCode::Down => {
                    state.new_field = (state.new_field + 1) % 3;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::BackTab | KeyCode::Up => {
                    state.new_field = (state.new_field + 2) % 3;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('b') if ctrl => {
                    let start = expand_tilde(&state.new_parent);
                    let start = if start.is_dir() {
                        start
                    } else {
                        dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
                    };
                    state.enter_browser(start, BrowsePurpose::CreateNewParent);
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('u') if ctrl => {
                    match state.new_field {
                        0 => state.new_name.clear(),
                        1 => state.new_parent.clear(),
                        _ => {}
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Left => {
                    if state.new_field == 2 {
                        state.new_template = state.new_template.prev();
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Right => {
                    if state.new_field == 2 {
                        state.new_template = state.new_template.next();
                    } else if state.new_field == 1 {
                        if let Some(done) = complete_directory_path(&state.new_parent) {
                            state.new_parent = done;
                        }
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char(' ') if state.new_field == 2 => {
                    state.new_template = state.new_template.next();
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('h') if state.new_field == 2 => {
                    state.new_template = state.new_template.prev();
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('l') if state.new_field == 2 => {
                    state.new_template = state.new_template.next();
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Backspace => {
                    match state.new_field {
                        0 => {
                            state.new_name.pop();
                        }
                        1 => {
                            state.new_parent.pop();
                        }
                        _ => {}
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Enter => {
                    let display_name = if state.new_name.trim().is_empty() {
                        "My Orbit Vault".to_string()
                    } else {
                        state.new_name.trim().to_string()
                    };
                    if state.new_parent.trim().is_empty() {
                        state.new_parent =
                            format_path_with_tilde(&self.config.effective_vaults_home());
                    }
                    let dest = expand_tilde(&state.new_parent)
                        .join(sanitize_vault_folder_name(&display_name));
                    match create_orbit_vault(&dest, &display_name, state.new_template) {
                        Ok(()) => {
                            self.switch_vault_with_meta(
                                dest.clone(),
                                Some(&display_name),
                                "orbit",
                                true,
                            );
                            self.status_msg = format!(
                                "Created standalone {} vault '{}' at {}",
                                state.new_template.label(),
                                display_name,
                                dest.display()
                            );
                        }
                        Err(e) => {
                            state.feedback = Some((format!("Could not create vault: {}", e), true));
                            self.modal = ModalOverlay::VaultPicker(state);
                        }
                    }
                }
                KeyCode::Char(c) if !ctrl => {
                    match state.new_field {
                        0 => state.new_name.push(c),
                        1 => state.new_parent.push(c),
                        _ => {}
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                _ => {
                    self.modal = ModalOverlay::VaultPicker(state);
                }
            },
            VaultHubMode::AddOrImport => {
                let field_count = if state.import_into_orbit { 4 } else { 3 };
                match key.code {
                    KeyCode::Esc => {
                        state.mode = VaultHubMode::Library;
                        state.feedback = None;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Tab | KeyCode::Down => {
                        state.add_field = (state.add_field + 1) % field_count;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::BackTab | KeyCode::Up => {
                        state.add_field = (state.add_field + field_count - 1) % field_count;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Char('b') if ctrl => {
                        let start = if !state.source_path.trim().is_empty() {
                            let p = expand_tilde(&state.source_path);
                            if p.is_dir() {
                                p
                            } else {
                                p.parent()
                                    .filter(|pp| pp.is_dir())
                                    .map(|pp| pp.to_path_buf())
                                    .unwrap_or_else(|| {
                                        dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
                                    })
                            }
                        } else {
                            dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
                        };
                        state.enter_browser(start, BrowsePurpose::AddOrImportSource);
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Char('u') if ctrl => {
                        match state.add_field {
                            1 => state.source_path.clear(),
                            2 => state.display_name.clear(),
                            _ => {}
                        }
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Left => {
                        if state.add_field == 0 {
                            state.import_into_orbit = !state.import_into_orbit;
                            state.feedback = None;
                        } else if state.add_field == 3 {
                            state.keep_obsidian_meta = !state.keep_obsidian_meta;
                        }
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Right => {
                        if state.add_field == 0 {
                            state.import_into_orbit = !state.import_into_orbit;
                            state.feedback = None;
                        } else if state.add_field == 1 {
                            if let Some(done) = complete_directory_path(&state.source_path) {
                                state.source_path = done;
                            }
                        } else if state.add_field == 3 {
                            state.keep_obsidian_meta = !state.keep_obsidian_meta;
                        }
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Char(' ') if state.add_field == 0 || state.add_field == 3 => {
                        if state.add_field == 0 {
                            state.import_into_orbit = !state.import_into_orbit;
                            state.feedback = None;
                        } else {
                            state.keep_obsidian_meta = !state.keep_obsidian_meta;
                        }
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Backspace => {
                        match state.add_field {
                            1 => {
                                state.source_path.pop();
                            }
                            2 => {
                                state.display_name.pop();
                            }
                            _ => {}
                        }
                        state.feedback = None;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    KeyCode::Enter => {
                        let raw = state.source_path.trim();
                        if raw.is_empty() {
                            state.feedback = Some((
                                "Enter a folder path or press Ctrl+B to browse folders".to_string(),
                                true,
                            ));
                            state.add_field = 1;
                            self.modal = ModalOverlay::VaultPicker(state);
                            return;
                        }
                        let src = expand_tilde(raw);
                        if !src.is_dir() {
                            state.feedback = Some((
                                format!("Folder not found: {}", src.display()),
                                true,
                            ));
                            state.add_field = 1;
                            self.modal = ModalOverlay::VaultPicker(state);
                            return;
                        }
                        let name = if state.display_name.trim().is_empty() {
                            src.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Orbit Vault")
                                .to_string()
                        } else {
                            state.display_name.trim().to_string()
                        };

                        if state.import_into_orbit {
                            let home = self.config.effective_vaults_home();
                            let dest = home.join(sanitize_vault_folder_name(&name));
                            match import_vault_into_orbit(&src, &dest, state.keep_obsidian_meta) {
                                Ok(stats) => {
                                    self.switch_vault_with_meta(
                                        dest.clone(),
                                        Some(&name),
                                        "imported",
                                        true,
                                    );
                                    self.status_msg = format!(
                                        "Brought '{}' into Orbit ({} notes, {} files → {})",
                                        name,
                                        stats.notes_copied,
                                        stats.files_copied,
                                        dest.display()
                                    );
                                }
                                Err(e) => {
                                    state.feedback = Some((format!("{}", e), true));
                                    state.add_field = 2;
                                    self.modal = ModalOverlay::VaultPicker(state);
                                }
                            }
                        } else {
                            let kind = if src.join(".obsidian").is_dir() {
                                "obsidian"
                            } else {
                                "linked"
                            };
                            self.switch_vault_with_meta(src.clone(), Some(&name), kind, true);
                            self.status_msg = format!(
                                "Added vault '{}' (linked in-place: {})",
                                name,
                                src.display()
                            );
                        }
                    }
                    KeyCode::Char(c) if !ctrl => {
                        match state.add_field {
                            1 => state.source_path.push(c),
                            2 => state.display_name.push(c),
                            _ => {}
                        }
                        state.feedback = None;
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                    _ => {
                        self.modal = ModalOverlay::VaultPicker(state);
                    }
                }
            }
            VaultHubMode::BrowseDir => match key.code {
                KeyCode::Esc => {
                    state.mode = match state.browse_purpose {
                        BrowsePurpose::AddOrImportSource => VaultHubMode::AddOrImport,
                        BrowsePurpose::CreateNewParent => VaultHubMode::CreateNew,
                    };
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if !state.browse_entries.is_empty() {
                        state.browse_selected =
                            (state.browse_selected + 1) % state.browse_entries.len();
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    if !state.browse_entries.is_empty() {
                        state.browse_selected =
                            (state.browse_selected + state.browse_entries.len() - 1)
                                % state.browse_entries.len();
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    if let Some(ent) = state.browse_entries.get(state.browse_selected).cloned() {
                        state.navigate_browser(ent.path);
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                    if let Some(parent) = state.browse_dir.parent().map(|p| p.to_path_buf()) {
                        state.navigate_browser(parent);
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('1') => {
                    if let Some(home) = dirs::home_dir() {
                        state.navigate_browser(home);
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('2') => {
                    if let Some(docs) = dirs::document_dir()
                        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
                    {
                        state.navigate_browser(docs);
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('3') => {
                    if let Some(desk) = dirs::desktop_dir()
                        .or_else(|| dirs::home_dir().map(|h| h.join("Desktop")))
                    {
                        state.navigate_browser(desk);
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('4') => {
                    let home = self.config.effective_vaults_home();
                    let _ = std::fs::create_dir_all(&home);
                    state.navigate_browser(home);
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char('5') => {
                    if let Some(home) = dirs::home_dir() {
                        let icloud = home
                            .join("Library")
                            .join("Mobile Documents")
                            .join("iCloud~md~obsidian")
                            .join("Documents");
                        if icloud.is_dir() {
                            state.navigate_browser(icloud);
                        } else if let Some(dl) = dirs::download_dir() {
                            state.navigate_browser(dl);
                        }
                    }
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                KeyCode::Char(' ') | KeyCode::Char('s') | KeyCode::Char('S') => {
                    let chosen = if matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S')) {
                        state
                            .browse_entries
                            .get(state.browse_selected)
                            .map(|e| e.path.clone())
                            .unwrap_or_else(|| state.browse_dir.clone())
                    } else {
                        state.browse_dir.clone()
                    };
                    let formatted = format_path_with_tilde(&chosen);
                    match state.browse_purpose {
                        BrowsePurpose::AddOrImportSource => {
                            state.source_path = formatted;
                            if state.display_name.trim().is_empty() {
                                if let Some(name) = chosen.file_name().and_then(|n| n.to_str()) {
                                    state.display_name = name.to_string();
                                }
                            }
                            state.mode = VaultHubMode::AddOrImport;
                            state.add_field = 2;
                        }
                        BrowsePurpose::CreateNewParent => {
                            state.new_parent = formatted;
                            state.mode = VaultHubMode::CreateNew;
                            state.new_field = 0;
                        }
                    }
                    state.feedback = None;
                    self.modal = ModalOverlay::VaultPicker(state);
                }
                _ => {
                    self.modal = ModalOverlay::VaultPicker(state);
                }
            },
        }
    }

    fn save_property_editor(&mut self, entries: &[(String, String)]) {
        let Some(rel) = self.active_file.clone() else {
            return;
        };
        let Some(note) = self.vault.notes.get(&rel) else {
            return;
        };
        let mut yaml_entries = Vec::new();
        for (k, v) in entries {
            let kt = k.trim();
            if kt.is_empty() {
                continue;
            }
            let vt = v.trim();
            let parsed_val = if kt == "tags" || kt == "aliases" || vt.contains(',') {
                let list: Vec<YamlValue> = vt
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|s| YamlValue::String(s.to_string()))
                    .collect();
                YamlValue::Sequence(list)
            } else if vt == "true" {
                YamlValue::Bool(true)
            } else if vt == "false" {
                YamlValue::Bool(false)
            } else if let Ok(n) = vt.parse::<f64>() {
                YamlValue::Number(n)
            } else {
                YamlValue::String(vt.to_string())
            };
            yaml_entries.push((kt.to_string(), parsed_val));
        }

        let fm = YamlValue::Mapping(yaml_entries);
        let updated_md = replace_frontmatter(&note.raw_content, &fm);
        if self.vault.save_text_file(&rel, &updated_md).is_ok() {
            self.load_file(&rel, false);
            self.refresh_bases_state();
            self.status_msg = format!("✓ Updated YAML frontmatter on {}", rel);
        }
    }

    fn complete_input_action(&mut self, action: InputAction, val: &str) {
        if val.is_empty()
            && !matches!(action, InputAction::SetPublicUrl | InputAction::SetSshHost)
        {
            return;
        }
        match action {
            InputAction::MindAddChild(target) => {
                self.mind_apply_insert(|md| mind_edit::insert_child(md, &target, val));
            }
            InputAction::MindAddSibling(target) => {
                self.mind_apply_insert(|md| mind_edit::insert_sibling(md, &target, val));
            }
            InputAction::MindRename(target) => {
                let line = target.source_line;
                self.mind_apply_edit(|md| mind_edit::rename(md, &target, val), Some(line), None);
            }
            InputAction::NewNote => {
                let cleaned = val.trim_end_matches('/');
                if cleaned.is_empty() {
                    self.status_msg = "Please enter a note filename.".to_string();
                    return;
                }
                let path = if cleaned.ends_with(".md") {
                    cleaned.to_string()
                } else {
                    format!("{}.md", cleaned)
                };
                let stem = std::path::Path::new(&path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Note");
                let today = chrono::Local::now().format("%Y-%m-%d");
                let tpl = format!(
                    "---\ntitle: \"{}\"\ncreated: {}\ntags: []\nstatus: active\n---\n\n# {}\n\n",
                    stem, today, stem
                );
                match self.vault.create_file(&path, &tpl) {
                    Ok(rel) => {
                        self.load_file(&rel, true);
                        self.select_tree_path(&rel);
                        // Stay on 1 Vault so the editor opens in the right-hand pane next to your folders!
                        self.start_editing_new_note(rel.clone());
                        self.status_msg = format!(
                            "✦ Created '{}' — editing in right pane (Ctrl+S save · Esc return to Explorer)",
                            rel
                        );
                    }
                    Err(e) => self.status_msg = format!("Create error: {}", e),
                }
            }
            InputAction::NewFolder => {
                match self.vault.create_dir(val) {
                    Ok(rel_dir) => {
                        self.select_tree_path(&rel_dir);
                        self.status_msg = format!(
                            "✦ Created folder '{}' — press [n] to create a note inside!",
                            rel_dir
                        );
                    }
                    Err(e) => self.status_msg = format!("Folder create error: {}", e),
                }
            }
            InputAction::NewTodo => {
                let cleaned = val.trim().trim_end_matches('/');
                if cleaned.is_empty() {
                    self.status_msg = "Please enter a todo checklist filename.".to_string();
                    return;
                }
                let path = if cleaned.ends_with(".todo") {
                    cleaned.to_string()
                } else {
                    format!("{}.todo", cleaned)
                };
                let stem = std::path::Path::new(&path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("ToDo List");
                let doc = TodoDoc::new(stem);
                let json = doc.to_pretty_json().unwrap_or_default();
                match self.vault.create_file(&path, &json) {
                    Ok(rel) => {
                        self.refresh_todos_state();
                        self.select_tree_path(&rel);
                        self.open_file_and_switch_tab(&rel, true);
                        self.status_msg = format!(
                            "☑ Created '{}' — press [a] to add your first task!",
                            rel
                        );
                    }
                    Err(e) => self.status_msg = format!("Create error: {}", e),
                }
            }
            InputAction::AddTodoItem { file_rel } => {
                let cleaned = val.trim();
                if cleaned.is_empty() {
                    return;
                }
                if let Some(mut doc) = self.todo_doc_for(&file_rel).cloned() {
                    let new_idx = doc.add_item(cleaned);
                    match self.save_todo_doc(&file_rel, &doc) {
                        Ok(_) => {
                            let vis = self.visible_todo_rows();
                            if let Some(pos) = vis
                                .iter()
                                .position(|r| r.file_rel == file_rel && r.item_idx == new_idx)
                            {
                                self.todo_item_cursor = pos;
                            }
                            self.status_msg = format!("+ Added task '{}'", cleaned);
                        }
                        Err(e) => self.status_msg = format!("Save error: {}", e),
                    }
                }
            }
            InputAction::EditTodoItem { file_rel, item_idx } => {
                let cleaned = val.trim();
                if cleaned.is_empty() {
                    return;
                }
                if let Some(mut doc) = self.todo_doc_for(&file_rel).cloned() {
                    if doc.edit_item(item_idx, cleaned) {
                        match self.save_todo_doc(&file_rel, &doc) {
                            Ok(_) => {
                                self.status_msg = format!("✎ Updated task '{}'", cleaned);
                            }
                            Err(e) => self.status_msg = format!("Save error: {}", e),
                        }
                    }
                }
            }
            InputAction::NewBase => {
                let path = if val.ends_with(".base") {
                    val.to_string()
                } else {
                    format!("{}.base", val)
                };
                let tpl = r#"filters:
  and:
    - 'file.ext == "md"'

views:
  - type: table
    name: "All Notes"
    order:
      - file.name
      - status
      - tags
      - file.mtime
  - type: kanban
    name: "Status Board"
    groupBy:
      property: status
      direction: ASC
    order:
      - file.name
      - tags
"#;
                match self.vault.create_file(&path, tpl) {
                    Ok(rel) => {
                        self.refresh_bases_state();
                        self.open_file_and_switch_tab(&rel, true);
                        self.status_msg = format!("Created Base '{}'", rel);
                    }
                    Err(e) => self.status_msg = format!("Error: {}", e),
                }
            }
            InputAction::NewCanvas => {
                let path = if val.ends_with(".canvas") {
                    val.to_string()
                } else {
                    format!("{}.canvas", val)
                };
                let mut doc = CanvasDoc::default();
                doc.add_text_node("# Central Idea\nAdd cards with [a] & link with [c]".to_string(), 0, 0);
                let json = doc.to_pretty_json().unwrap_or_default();
                match self.vault.create_file(&path, &json) {
                    Ok(rel) => {
                        self.refresh_canvas_state();
                        self.open_file_and_switch_tab(&rel, true);
                        self.status_msg = format!("Created Canvas '{}'", rel);
                    }
                    Err(e) => self.status_msg = format!("Error: {}", e),
                }
            }
            InputAction::RenameFile(old_rel) => match self.vault.rename_file(&old_rel, val) {
                Ok((new_rel, updated_links)) => {
                    self.refresh_todos_state();
                    self.refresh_bases_state();
                    self.load_file(&new_rel, false);
                    self.status_msg = format!(
                        "✓ Renamed to '{}' (updated {} [[wikilink{}]] across vault)",
                        new_rel,
                        updated_links,
                        if updated_links == 1 { "" } else { "s" }
                    );
                }
                Err(e) => self.status_msg = format!("Rename failed: {}", e),
            },
            InputAction::FetchUrl => {
                self.status_msg = format!("⇩ Fetching {} into vault...", val);
                spawn_url_fetch(
                    val.to_string(),
                    self.vault.root.clone(),
                    self.config.attachments_folder.clone(),
                    self.transfer_reg.event_tx.clone(),
                );
            }
            InputAction::SetPublicUrl => {
                if val.is_empty() {
                    self.config.server.public_url = None;
                    self.status_msg = "Cleared public URL; using local bind address.".to_string();
                } else {
                    let clean = val.trim_end_matches('/').to_string();
                    self.config.server.public_url = Some(clean.clone());
                    self.status_msg = format!("Cloudflare Tunnel public URL → {}", clean);
                }
                let _ = self.persist_settings();
            }
            InputAction::SetBindAddr => {
                self.config.server.bind_addr = val.to_string();
                let _ = self.persist_settings();
                if self.config.server.enabled {
                    spawn_transfer_server(
                        self.transfer_reg.clone(),
                        self.config.server.bind_addr.clone(),
                    );
                }
                self.status_msg = format!("Remote bind address → {} (saved)", val);
            }
            InputAction::SetSshHost => {
                if val.is_empty() {
                    self.config.server.ssh_host_hint = None;
                    self.status_msg = "Cleared SSH host hint (saved).".to_string();
                } else {
                    self.config.server.ssh_host_hint = Some(val.to_string());
                    self.status_msg = format!("SSH host hint → {} (saved)", val);
                }
                let _ = self.persist_settings();
            }
            InputAction::SetDailyFolder => {
                self.config.daily_notes_folder = val.trim_matches('/').to_string();
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Daily notes folder → {} (saved)",
                    self.config.daily_notes_folder
                );
            }
            InputAction::SetAttachmentsFolder => {
                self.config.attachments_folder = val.trim_matches('/').to_string();
                let _ = self.persist_settings();
                self.status_msg = format!(
                    "Attachments folder → {} (saved)",
                    self.config.attachments_folder
                );
            }
            InputAction::AddCanvasNode => {
                if let Some((rel, doc)) = &mut self.active_canvas {
                    let (base_x, base_y) = doc
                        .nodes
                        .get(self.canvas_selected_node)
                        .map(|n| (n.x + n.width + 60, n.y))
                        .unwrap_or((0, 0));
                    let text = val.replace("\\n", "\n");
                    let idx = doc.add_text_node(text, base_x, base_y);
                    self.canvas_selected_node = idx;
                    if let Ok(json) = doc.to_pretty_json() {
                        let _ = self.vault.save_text_file(rel, &json);
                        self.status_msg = "Added text card to .canvas".to_string();
                    }
                }
            }
            InputAction::AddCanvasFileNode => {
                if let Some((rel, doc)) = &mut self.active_canvas {
                    let resolved = self
                        .vault
                        .resolve_link_target(val)
                        .unwrap_or_else(|| val.to_string());
                    let (base_x, base_y) = doc
                        .nodes
                        .get(self.canvas_selected_node)
                        .map(|n| (n.x + n.width + 60, n.y))
                        .unwrap_or((0, 0));
                    let idx = doc.add_file_node(resolved, base_x, base_y);
                    self.canvas_selected_node = idx;
                    if let Ok(json) = doc.to_pretty_json() {
                        let _ = self.vault.save_text_file(rel, &json);
                        self.status_msg = "Added file card to .canvas".to_string();
                    }
                }
            }
            InputAction::EditCanvasNode(idx) => {
                if let Some((rel, doc)) = &mut self.active_canvas {
                    if let Some(node) = doc.nodes.get_mut(idx) {
                        let updated = val.replace("\\n", "\n");
                        if node.node_type == "group" {
                            node.label = Some(updated);
                        } else {
                            node.text = Some(updated);
                        }
                        if let Ok(json) = doc.to_pretty_json() {
                            let _ = self.vault.save_text_file(rel, &json);
                            self.status_msg = "Updated card text & saved .canvas".to_string();
                        }
                    }
                }
            }
        }
    }

    pub fn execute_colon_command(&mut self, raw_cmd: &str) {
        let cmd = raw_cmd.trim_start_matches(':').trim();
        if cmd.is_empty() {
            return;
        }
        let (verb, arg) = cmd
            .split_once(' ')
            .map(|(v, a)| (v.trim(), a.trim()))
            .unwrap_or((cmd, ""));

        match verb {
            "doctor" | "editcheck" | "checkedit" => {
                self.open_edit_check();
                return;
            }
            "q" | "quit" => self.should_quit = true,
            "q!" => {
                // Close the editor without saving (or quit when no editor is open).
                if let Some(ed) = self.editor.take() {
                    self.status_msg = format!("Discarded unsaved changes to {}", ed.rel_path);
                } else {
                    self.should_quit = true;
                }
            }
            "w" | "write" => {
                // Success or the failure reason is shown in the status bar.
                let _ = self.save_active_editor();
            }
            "wq" | "x" => {
                // Never quit when the save failed — the changes would be lost.
                if self.save_active_editor().is_ok() {
                    self.should_quit = true;
                }
            }
            "e!" | "ext" => {
                if let Some(rel) = self.active_file.clone() {
                    let row = self.editor.as_ref().map(|e| e.cursor_row + 1).unwrap_or(1);
                    if self.editor.is_some() {
                        // Don't hand off to $EDITOR if unsaved changes couldn't be written.
                        if self.editor.as_ref().is_some_and(|e| e.dirty)
                            && self.save_active_editor().is_err()
                        {
                            return;
                        }
                        self.editor = None;
                    }
                    self.pending_external_editor = Some((self.vault.root.join(rel), row));
                }
            }
            "e" | "edit" => {
                if arg.is_empty() {
                    self.start_builtin_editor(None);
                } else {
                    self.complete_input_action(InputAction::NewNote, arg);
                }
            }
            "new" => {
                if arg.is_empty() {
                    self.open_new_note_dialog();
                } else {
                    self.complete_input_action(InputAction::NewNote, arg);
                }
            }
            "todo" | "todos" | "new-todo" => {
                if arg.is_empty() {
                    self.open_new_todo_dialog(false);
                } else {
                    let target = if arg.contains('/') {
                        arg.to_string()
                    } else {
                        format!("Todos/{}", arg)
                    };
                    self.complete_input_action(InputAction::NewTodo, &target);
                }
            }
            "image" | "img" | "embed" => {
                if arg.is_empty() {
                    self.open_image_picker();
                } else if let Some(resolved) = self.vault.resolve_image_target(arg, None) {
                    let name = resolved
                        .rsplit_once('/')
                        .map(|(_, n)| n)
                        .unwrap_or(&resolved)
                        .to_string();
                    let embed = format!("![[{}]]", name);
                    self.insert_image_embed_into_active_note(&embed, &name);
                } else {
                    self.modal = ModalOverlay::ImagePicker {
                        query: arg.to_string(),
                        selected: 0,
                        size: None,
                        use_markdown_syntax: false,
                    };
                }
            }
            "mkdir" | "folder" | "new-folder" => {
                if arg.is_empty() {
                    self.open_new_folder_dialog();
                } else {
                    self.complete_input_action(InputAction::NewFolder, arg);
                }
            }
            "daily" => {
                if let Ok(rel) = self
                    .vault
                    .open_or_create_daily_note(&self.config.daily_notes_folder)
                {
                    self.open_file_and_switch_tab(&rel, true);
                }
            }
            "fmt" | "format-tables" => {
                if self.editor.is_some() {
                    if let Some(ed) = &mut self.editor {
                        let c = ed.format_tables_in_buffer();
                        self.status_msg = format!("✦ Formatted {} table(s) in editor", c);
                    }
                } else {
                    self.format_tables_in_active_note();
                }
            }
            "fmt-all" | "format-all-tables" => {
                let mut files_touched = 0usize;
                let mut tables_total = 0usize;
                let all_notes: Vec<(String, String)> = self
                    .vault
                    .notes
                    .iter()
                    .map(|(k, n)| (k.clone(), n.raw_content.clone()))
                    .collect();
                for (rel, content) in all_notes {
                    let (formatted, c) = format_markdown_tables(&content);
                    if c > 0 && formatted != content {
                        let _ = std::fs::write(self.vault.root.join(&rel), formatted);
                        files_touched += 1;
                        tables_total += c;
                    }
                }
                let _ = self.vault.rescan();
                if let Some(cur) = self.active_file.clone() {
                    self.load_file(&cur, false);
                }
                self.status_msg = format!(
                    "✦ Formatted {} table(s) across {} note(s) in vault!",
                    tables_total, files_touched
                );
            }
            "theme" => {
                if arg.is_empty() {
                    let next = Theme::next_name(self.theme.name);
                    self.config.theme = next.to_string();
                    self.theme = Theme::by_name(next);
                } else {
                    let chosen = Theme::by_name(arg);
                    self.config.theme = chosen.name.to_string();
                    self.theme = chosen;
                }
                let _ = self.persist_settings();
                self.status_msg = format!("Theme → {} (saved)", self.theme.name);
            }
            "fetch" | "dl-url" => {
                if arg.is_empty() {
                    self.open_fetch_url_dialog();
                } else {
                    self.complete_input_action(InputAction::FetchUrl, arg);
                }
            }
            "share" | "dl" => {
                if let Some(rel) = self.active_file.clone() {
                    self.share_file_or_dir(&rel, false);
                }
            }
            "zip" | "export-zip" => {
                self.share_file_or_dir(".", true);
            }
            "vault" | "vaults" | "open-vault" | "onboarding" => {
                if arg.is_empty() {
                    self.open_vault_picker(cmd == "onboarding");
                } else {
                    let p = expand_tilde(arg);
                    self.switch_vault(p, true);
                }
            }
            "new-vault" | "create-vault" => {
                if arg.is_empty() {
                    self.open_create_vault_modal();
                } else {
                    let home = self.config.effective_vaults_home();
                    let folder = sanitize_vault_folder_name(arg);
                    let dest = home.join(&folder);
                    match create_orbit_vault(&dest, arg, VaultTemplate::Clean) {
                        Ok(()) => {
                            self.switch_vault_with_meta(dest, Some(arg), "orbit", true);
                            self.status_msg = format!("Created standalone Orbit vault '{}'", arg);
                        }
                        Err(e) => {
                            self.status_msg = format!("Failed to create vault: {}", e);
                        }
                    }
                }
            }
            "add-vault" | "link-vault" => {
                if arg.is_empty() {
                    self.open_add_vault_modal(false);
                } else {
                    let p = expand_tilde(arg);
                    if p.is_dir() {
                        self.switch_vault(p, true);
                    } else {
                        self.status_msg = format!("Folder not found: {}", p.display());
                    }
                }
            }
            "import-vault" => {
                if arg.is_empty() {
                    self.open_add_vault_modal(true);
                } else {
                    let src = expand_tilde(arg);
                    let home = self.config.effective_vaults_home();
                    let name = src
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Imported Vault")
                        .to_string();
                    let dest = home.join(sanitize_vault_folder_name(&name));
                    match import_vault_into_orbit(&src, &dest, false) {
                        Ok(stats) => {
                            self.switch_vault_with_meta(dest, Some(&name), "imported", true);
                            self.status_msg = format!(
                                "Brought '{}' into Orbit ({} notes, {} files copied)",
                                name, stats.notes_copied, stats.files_copied
                            );
                        }
                        Err(e) => {
                            self.status_msg = format!("Import failed: {}", e);
                        }
                    }
                }
            }
            "remote" | "ssh" => {
                if arg.eq_ignore_ascii_case("on") || arg.eq_ignore_ascii_case("enable") {
                    if !self.config.server.enabled {
                        self.toggle_remote_server();
                    }
                    self.tab = ActiveTab::Transfers;
                } else if arg.eq_ignore_ascii_case("off") || arg.eq_ignore_ascii_case("disable") {
                    if self.config.server.enabled {
                        self.toggle_remote_server();
                    }
                } else {
                    self.tab = ActiveTab::Transfers;
                }
            }
            "update" | "up" => {
                self.pending_self_update = true;
            }
            "update-check" | "check" => {
                self.update_status = UpdateStatus::Idle;
                self.trigger_update_action();
            }
            "install" | "install-launcher" => {
                self.trigger_install_launcher();
            }
            "copy" | "yank" => {
                self.copy_selection_or_visible();
            }
            "copy-all" | "yank-all" | "cp-all" => {
                self.copy_all_as_displayed();
            }
            "tunnel" | "tunnel-url" => {
                self.complete_input_action(InputAction::SetPublicUrl, arg);
            }
            _ => {
                self.status_msg = format!("Unknown command ':{}' — press ? for help", cmd);
            }
        }
    }

    pub fn compute_fuzzy_results(&self, query: &str) -> Vec<SearchHit> {
        let matcher = SkimMatcherV2::default();
        let q = query.trim();

        if q.is_empty() {
            return self
                .vault
                .files
                .iter()
                .take(40)
                .map(|f| {
                    let subtitle = if let Some(n) = self.vault.notes.get(&f.rel_path) {
                        if n.tags.is_empty() {
                            f.rel_path.clone()
                        } else {
                            format!("{}  ♯ {}", f.rel_path, n.tags.join(" #"))
                        }
                    } else {
                        f.rel_path.clone()
                    };
                    SearchHit {
                        rel_path: f.rel_path.clone(),
                        title: f.stem.clone(),
                        subtitle,
                        score: 0,
                        line: None,
                    }
                })
                .collect();
        }

        let mut hits: Vec<SearchHit> = Vec::new();
        for f in &self.vault.files {
            if let Some(note) = self.vault.notes.get(&f.rel_path) {
                let mut best_score = matcher
                    .fuzzy_match(note.display_title(), q)
                    .map(|s| s + 50);
                if let Some(s) = matcher.fuzzy_match(&f.rel_path, q) {
                    best_score = Some(best_score.map_or(s + 30, |b| b.max(s + 30)));
                }
                for alias in &note.aliases {
                    if let Some(s) = matcher.fuzzy_match(alias, q) {
                        best_score = Some(best_score.map_or(s + 40, |b| b.max(s + 40)));
                    }
                }
                for tag in &note.tags {
                    if let Some(s) = matcher.fuzzy_match(&format!("#{}", tag), q) {
                        best_score = Some(best_score.map_or(s + 35, |b| b.max(s + 35)));
                    }
                }

                let mut matched_line: Option<(usize, String)> = None;
                let (_, body, offset) = extract_frontmatter(&note.raw_content);
                let q_lower = q.to_ascii_lowercase();
                for (idx, line) in body.lines().enumerate() {
                    if line.to_ascii_lowercase().contains(&q_lower) {
                        matched_line = Some((offset + idx, line.trim().to_string()));
                        best_score = Some(best_score.unwrap_or(20) + 15);
                        break;
                    }
                }

                if let Some(score) = best_score {
                    let subtitle = matched_line
                        .as_ref()
                        .map(|(l, s)| format!("L{}: {}", l + 1, s))
                        .unwrap_or_else(|| f.rel_path.clone());
                    hits.push(SearchHit {
                        rel_path: f.rel_path.clone(),
                        title: note.display_title().to_string(),
                        subtitle,
                        score,
                        line: matched_line.map(|(l, _)| l),
                    });
                }
            } else if f.kind == FileKind::Todo {
                if let Some(doc) = self.todo_doc_for(&f.rel_path) {
                    let mut best_score = matcher.fuzzy_match(&doc.title, q).map(|s| s + 50);
                    if let Some(s) = matcher.fuzzy_match(&f.rel_path, q) {
                        best_score = Some(best_score.map_or(s + 30, |b| b.max(s + 30)));
                    }
                    let q_lower = q.to_ascii_lowercase();
                    let mut matched_item: Option<String> = None;
                    for it in &doc.items {
                        if it.text.to_ascii_lowercase().contains(&q_lower) {
                            let mark = if it.done { "☑" } else { "☐" };
                            matched_item = Some(format!("{} {}", mark, it.text));
                            best_score = Some(best_score.unwrap_or(20) + 15);
                            break;
                        }
                    }
                    if let Some(score) = best_score {
                        let (done, total) = doc.counts();
                        let subtitle = matched_item
                            .unwrap_or_else(|| format!("{}  ({}/{} done)", f.rel_path, done, total));
                        hits.push(SearchHit {
                            rel_path: f.rel_path.clone(),
                            title: format!("☑ {}", doc.title),
                            subtitle,
                            score,
                            line: None,
                        });
                    }
                } else if let Some(score) = matcher.fuzzy_match(&f.rel_path, q) {
                    hits.push(SearchHit {
                        rel_path: f.rel_path.clone(),
                        title: f.name.clone(),
                        subtitle: f.rel_path.clone(),
                        score,
                        line: None,
                    });
                }
            } else if let Some(score) = matcher.fuzzy_match(&f.rel_path, q) {
                hits.push(SearchHit {
                    rel_path: f.rel_path.clone(),
                    title: f.name.clone(),
                    subtitle: f.rel_path.clone(),
                    score,
                    line: None,
                });
            }
        }

        hits.sort_by(|a, b| b.score.cmp(&a.score));
        hits.truncate(40);
        hits
    }
}

/// Spatial step through a laid-out map: right/left moves toward or away from the center
/// depending on the node's side (into children on its own side, back to the parent otherwise).
pub fn map_step(nodes: &[PositionedMindNode], sel: usize, rightward: bool) -> Option<usize> {
    let node = nodes.get(sel)?;
    let pos_of = |id: usize| nodes.iter().position(|n| n.id == id);
    let outward = match node.side {
        MindSide::Center => {
            let want_left = !rightward;
            return nodes.iter().position(|n| {
                n.parent_id == Some(node.id) && (n.side == MindSide::Left) == want_left
            });
        }
        MindSide::Left => !rightward,
        MindSide::Right => rightward,
    };
    if outward {
        node.children_ids.first().and_then(|&c| pos_of(c))
    } else {
        node.parent_id.and_then(pos_of)
    }
}

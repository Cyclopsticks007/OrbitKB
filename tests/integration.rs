use orbit_kb::app::{ActiveTab, App};
use orbit_kb::base::{BaseViewKind, evaluate_base_view, parse_base_yaml};
use orbit_kb::config::AppConfig;
use orbit_kb::mindmap::MindMapSubMode;
use orbit_kb::seed::seed_sample_vault;
use orbit_kb::transfer::TransferRegistry;
use orbit_kb::ui;
use orbit_kb::vault::VaultIndex;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::fs;
use tokio::sync::mpsc;

#[test]
fn end_to_end_vault_bases_mindmap_rename_and_tui_rendering() {
    let tmp = std::env::temp_dir().join(format!("orbit_e2e_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Seed rich sample Second Brain
    seed_sample_vault(&tmp).expect("seed sample vault");

    // 2. Scan vault & verify notes, aliases, backlinks, bases, canvases, CSV, PNG
    let mut vault = VaultIndex::scan(&tmp).expect("scan vault");
    assert_eq!(vault.notes.len(), 6);
    assert_eq!(vault.todo_files().len(), 1);
    assert_eq!(vault.base_files().len(), 2);
    assert_eq!(vault.canvas_files().len(), 1);

    // Resolve alias ("Home" -> "Welcome to Orbit KB.md")
    assert_eq!(
        vault.resolve_link_target("Home").as_deref(),
        Some("Welcome to Orbit KB.md")
    );

    // Verify incoming backlinks on Cloudflare Tunnel Setup
    let cf_backlinks = vault
        .backlinks
        .get("Projects/Cloudflare Tunnel Setup.md")
        .expect("has backlinks");
    assert!(cf_backlinks.len() >= 2);

    // 3. Evaluate Projects Tracker.base across Table, Kanban, and Cards
    let base_raw = fs::read_to_string(tmp.join("Bases/Projects Tracker.base")).unwrap();
    let spec = parse_base_yaml(&base_raw).unwrap();
    let table_eval = evaluate_base_view(&spec, 0, None, &vault);
    assert_eq!(table_eval.rows.len(), 3);
    assert!(
        table_eval
            .summary_row
            .as_ref()
            .unwrap()
            .iter()
            .any(|s| s.contains("2340"))
    );

    let kanban_eval = evaluate_base_view(&spec, 1, Some(BaseViewKind::Kanban), &vault);
    assert!(kanban_eval.groups.len() >= 2);

    // 4. Test vault-wide [[Wikilink]] refactoring on note rename!
    let (new_rel, refactored_count) = vault
        .rename_file("Projects/Orbit Migration.md", "Orbit Rollout.md")
        .expect("rename note");
    assert_eq!(new_rel, "Projects/Orbit Rollout.md");
    assert!(refactored_count >= 3);
    let updated_welcome = fs::read_to_string(tmp.join("Welcome to Orbit KB.md")).unwrap();
    assert!(updated_welcome.contains("[[Orbit Rollout"));

    // 5. Render every single Ratatui Tab & MindMap SubMode headlessly to ensure zero panics!
    let config = AppConfig::load(&tmp);
    // Clean install default: optional SSH/Remote transfer server must be OFF by default
    assert!(!config.server.enabled);
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    let mut app = App::new(vault, config, reg, rx);

    let backend = TestBackend::new(128, 40);
    let mut terminal = Terminal::new(backend).unwrap();

    for tab in ActiveTab::ALL {
        app.tab = tab;
        terminal.draw(|f| ui::draw(f, &app)).unwrap();
    }

    app.tab = ActiveTab::MindMap;
    for sub in [
        MindMapSubMode::HeadingTree,
        MindMapSubMode::KnowledgeGraph,
        MindMapSubMode::CanvasBoard,
    ] {
        app.mind_mode = sub;
        terminal.draw(|f| ui::draw(f, &app)).unwrap();
    }

    // Exercise Radial/Tree + Compact Mind Map and Radial-Rings + #Tag Graph modes
    app.mind_mode = MindMapSubMode::HeadingTree;
    app.mind_style = orbit_kb::mindmap::MindStyle::Cards;
    app.mind_layout = orbit_kb::mindmap::MindMapLayout::LeftToRight;
    app.refresh_mindmap_and_graph();
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    app.mind_mode = MindMapSubMode::KnowledgeGraph;
    app.graph_layout = orbit_kb::mindmap::GraphLayoutMode::RadialRings;
    app.graph_show_tags = true;
    app.refresh_mindmap_and_graph();
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // Exercise first-run Vault Picker & Startup Update Dialog modal rendering
    app.open_vault_picker(true);
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    app.modal = orbit_kb::app::ModalOverlay::UpdateDialog {
        current: "0.4.0".to_string(),
        latest: "0.5.0".to_string(),
        release_url: "https://github.com/Cyclopsticks007/OrbitKB/releases/tag/v0.5.0".to_string(),
        release_notes: "- Cross-platform Windows & Linux support\n- Startup update dialog".to_string(),
    };
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    app.modal = orbit_kb::app::ModalOverlay::None;

    // Also test right-pane inline Editor in 1 Vault AND creating a folder + new note inside it!
    app.tab = ActiveTab::Vault;
    let created_dir = app.vault.create_dir("Projects/Specs").expect("create dir");
    assert_eq!(created_dir, "Projects/Specs");
    app.select_tree_path("Projects/Specs");
    assert_eq!(app.selected_tree_folder(), "Projects/Specs/");
    app.execute_colon_command(":new Projects/Specs/API Design");
    assert_eq!(app.tab, ActiveTab::Vault);
    assert!(app.editor.is_some());
    assert_eq!(
        app.editor.as_ref().unwrap().rel_path,
        "Projects/Specs/API Design.md"
    );
    assert_eq!(
        app.editor.as_ref().unwrap().mode,
        orbit_kb::editor::EditorMode::Insert
    );
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // Also test built-in Split Editor rendering in 2 Note
    app.tab = ActiveTab::Note;
    app.start_builtin_editor(Some("Welcome to Orbit KB.md".to_string()));
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // 6. Test direct mouse-clicking on a [[Wikilink]] inside a rendered Markdown table & YAML!
    app.editor = None;
    app.tab = ActiveTab::Note;
    app.load_file("Welcome to Orbit KB.md", false);
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    let link_rect = app
        .click_regions
        .borrow()
        .iter()
        .find_map(|r| match &r.target {
            orbit_kb::app::ClickTarget::FollowWikiLink { target, .. }
                if target == "Second Brain Workflow" =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("should record exact click region for [[Second Brain Workflow]] in table");

    let click_ev = crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: link_rect.x + 1,
        row: link_rect.y,
        modifiers: crossterm::event::KeyModifiers::NONE,
    };
    app.handle_mouse(click_ev, 128, 40);
    assert_eq!(
        app.active_file.as_deref(),
        Some("Notes/Second Brain Workflow.md")
    );

    // Clicking the Back (`◀`) button in top bar should return to Welcome to Orbit KB.md!
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    let back_rect = app
        .click_regions
        .borrow()
        .iter()
        .find_map(|r| match &r.target {
            orbit_kb::app::ClickTarget::NavigateBack => Some(r.rect),
            _ => None,
        })
        .expect("back history pill should be clickable");
    app.handle_mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: back_rect.x,
            row: back_rect.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        },
        128,
        40,
    );
    assert_eq!(app.active_file.as_deref(), Some("Welcome to Orbit KB.md"));

    // 7. Test mouse drag-to-select & pane-aware on-screen text extraction + Copy (y) / Copy All (Y)!
    app.tab = ActiveTab::Vault;
    app.editor = None;
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // Drag across rows inside the right-hand Preview pane (x=46..95, y=5..9)
    app.handle_mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 46,
            row: 5,
            modifiers: crossterm::event::KeyModifiers::NONE,
        },
        128,
        40,
    );
    app.handle_mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Drag(crossterm::event::MouseButton::Left),
            column: 95,
            row: 8,
            modifiers: crossterm::event::KeyModifiers::NONE,
        },
        128,
        40,
    );
    let sel = app.selection.expect("drag should create active selection");
    assert!(sel.is_non_empty());
    let extracted = app.last_screen.borrow().extract_selection(&sel);
    assert!(!extracted.trim().is_empty());
    // Must stay inside the right Preview pane (must NOT pull left Explorer folder names!)
    assert!(!extracted.contains("Attachments"));
    // Rendering with selection highlight overlay must succeed cleanly
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // Test Copy All (`Y`) extracts full rendered document exactly as displayed on screen (including box tables!)
    let (label, full_rendered) = app.render_all_as_displayed();
    assert_eq!(label, "all rendered note content");
    assert!(full_rendered.contains("Welcome to Orbit Knowledge Base"));
    assert!(full_rendered.contains('╭'));

    // 8. Test `.todo` file type: `:todo` creation, adding tasks, clickable checkbox toggle,
    //    recorded completion timestamps & check/uncheck history persisted on disk, and Vault preview!
    app.selection = None;
    app.execute_colon_command(":todo Release Checklist");
    assert_eq!(app.tab, ActiveTab::Todos);
    assert_eq!(app.vault.todo_files().len(), 2);
    assert_eq!(
        app.active_file.as_deref(),
        Some("Todos/Release Checklist.todo")
    );

    // Add a task via the dialog and verify it is saved with a Created event
    app.open_add_todo_item_dialog();
    if let orbit_kb::app::ModalOverlay::InputDialog { action, .. } = app.modal.clone() {
        app.modal = orbit_kb::app::ModalOverlay::None;
        // Simulate typing and confirming by using key events through handle_key
        app.modal = orbit_kb::app::ModalOverlay::InputDialog {
            title: "Add".to_string(),
            prompt: "Task:".to_string(),
            value: "Ship .todo feature".to_string(),
            action,
        };
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
    }
    let rows = app.visible_todo_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item.text, "Ship .todo feature");
    assert!(!rows[0].item.done);

    // Render Todos tab & click directly on the rendered checkbox region!
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    let cb_rect = app
        .click_regions
        .borrow()
        .iter()
        .find_map(|r| match &r.target {
            orbit_kb::app::ClickTarget::ToggleTodoItem { file_rel, item_idx }
                if file_rel == "Todos/Release Checklist.todo" && *item_idx == 0 =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("should record click region for .todo checkbox");
    app.handle_mouse(
        crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: cb_rect.x + 1,
            row: cb_rect.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        },
        128,
        40,
    );

    // Verify persisted JSON on disk recorded `done: true`, `completed_at`, and `checked` history!
    let saved_raw = fs::read_to_string(tmp.join("Todos/Release Checklist.todo")).unwrap();
    let parsed_todo = orbit_kb::todo::TodoDoc::parse_json(&saved_raw).unwrap();
    assert!(parsed_todo.items[0].done);
    assert!(parsed_todo.items[0].completed_at.is_some());
    assert_eq!(parsed_todo.items[0].history.len(), 2);
    assert_eq!(
        parsed_todo.items[0].history[1].action,
        orbit_kb::todo::TodoAction::Checked
    );

    // Toggle back via Space key -> unchecked recorded in history!
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char(' '),
        crossterm::event::KeyModifiers::NONE,
    ));
    let saved_raw2 = fs::read_to_string(tmp.join("Todos/Release Checklist.todo")).unwrap();
    let parsed_todo2 = orbit_kb::todo::TodoDoc::parse_json(&saved_raw2).unwrap();
    assert!(!parsed_todo2.items[0].done);
    assert!(parsed_todo2.items[0].completed_at.is_none());
    assert_eq!(parsed_todo2.items[0].history.len(), 3);
    assert_eq!(
        parsed_todo2.items[0].history[2].action,
        orbit_kb::todo::TodoAction::Unchecked
    );

    // Render All Vault Todos view & Vault right-pane `.todo` preview cleanly
    app.selected_todo_list_idx = 0;
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    app.tab = ActiveTab::Vault;
    app.load_file("Todos/Release Checklist.todo", false);
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    // 9. Test inline image embedding: Image Picker modal (size cycling + syntax toggle + live preview),
    //    inserting into active note, and rendering both Obsidian `![[img|size]]` & Markdown `![cap](path)` inline!
    app.tab = ActiveTab::Note;
    app.load_file("Notes/Second Brain Workflow.md", false);
    app.open_image_picker();
    assert!(matches!(
        app.modal,
        orbit_kb::app::ModalOverlay::ImagePicker { .. }
    ));
    // Cycle size to Small (`Right`) and switch to Markdown syntax (`Tab`), then render modal!
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Right,
        crossterm::event::KeyModifiers::NONE,
    ));
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Tab,
        crossterm::event::KeyModifiers::NONE,
    ));
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    // Press Enter to embed `![orbit-badge|small](Attachments/orbit-badge.png)` inline into note!
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(matches!(app.modal, orbit_kb::app::ModalOverlay::None));
    let updated_note = fs::read_to_string(tmp.join("Notes/Second Brain Workflow.md")).unwrap();
    assert!(updated_note.contains("![orbit-badge|small](Attachments/orbit-badge.png)"));

    // Verify rendered note produces clickable OpenFile region on the inline image & caption!
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
    let img_click = app.click_regions.borrow().iter().any(|r| {
        matches!(
            &r.target,
            orbit_kb::app::ClickTarget::OpenFile(p) if p == "Attachments/orbit-badge.png"
        )
    });
    assert!(img_click, "inline Markdown image should register clickable OpenFile region");

    // Also test inserting via editor `Ctrl+G` (Obsidian `![[orbit-badge.png]]` syntax)
    app.start_builtin_editor(Some("Notes/Second Brain Workflow.md".to_string()));
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('g'),
        crossterm::event::KeyModifiers::CONTROL,
    ));
    assert!(matches!(
        app.modal,
        orbit_kb::app::ModalOverlay::ImagePicker { .. }
    ));
    app.handle_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(
        app.editor
            .as_ref()
            .unwrap()
            .text()
            .contains("![[orbit-badge.png]]")
    );
    terminal.draw(|f| ui::draw(f, &app)).unwrap();

    let _ = fs::remove_dir_all(&tmp);
}

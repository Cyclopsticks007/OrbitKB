//! End-to-end tests for the heading mind map: auto layout & fit, write-back editing from the
//! map, focus mode and diving into linked notes — driven through real key presses.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use orbit_kb::app::{ActiveTab, App, ModalOverlay};
use orbit_kb::config::AppConfig;
use orbit_kb::mindmap::{MindMapLayout, MindMapSubMode};
use orbit_kb::transfer::TransferRegistry;
use orbit_kb::ui;
use orbit_kb::vault::VaultIndex;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

const PLAN: &str = "# Plan\n\nShip it, see [[Design Notes]].\n\n## Goals\n- Ship v1\n  - Write docs\n- [ ] Launch\n\n## Risks\nToo tight.\n";
const DESIGN: &str = "# Design Notes\n\n## Layout\n- Radial\n- Tree\n";

fn vault(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("orbit_mindmap_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Plan.md"), PLAN).unwrap();
    fs::write(root.join("Design Notes.md"), DESIGN).unwrap();
    root
}

fn open_map(root: &Path, note: &str) -> App {
    let vault = VaultIndex::scan(root).expect("scan");
    let config = AppConfig::default();
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    let mut app = App::new(vault, config, reg, rx);
    app.load_file(note, false);
    app.tab = ActiveTab::MindMap;
    app.mind_mode = MindMapSubMode::HeadingTree;
    app
}

fn draw(app: &mut App, w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| ui::draw(f, app)).unwrap();
    app.after_draw();
    terminal.draw(|f| ui::draw(f, app)).unwrap();
    let buf = terminal.backend().buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf.cell((x, y)).unwrap().symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_and_enter(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
    press(app, KeyCode::Enter);
}

fn select(app: &mut App, label: &str) {
    app.mind_selected_idx = app
        .mind_nodes
        .iter()
        .position(|n| n.label == label)
        .unwrap_or_else(|| panic!("no node '{label}'"));
}

fn selected_label(app: &App) -> String {
    app.mind_nodes[app.mind_selected_idx].label.clone()
}

#[test]
fn renders_and_fits_the_panel() {
    let root = vault("fit");
    let mut app = open_map(&root, "Plan.md");
    let screen = draw(&mut app, 140, 36);
    for label in [
        "Plan",
        "Goals",
        "Ship v1",
        "Write docs",
        "☐ Launch",
        "Risks",
        "NOTES",
        "↗ Design Notes",
    ] {
        assert!(screen.contains(label), "missing '{label}' in:\n{screen}");
    }
    // A small note fits as a Radial map without folding anything.
    assert_eq!(app.mind_layout, MindMapLayout::Auto);
    assert_eq!(app.mind_effective_layout, MindMapLayout::Radial);
    assert!(app.mind_collapsed.is_empty());

    // In a narrow terminal Auto falls back to the narrower layout / folds until it fits.
    let mut narrow = open_map(&root, "Plan.md");
    draw(&mut narrow, 60, 24);
    let view = narrow.mind_viewport.get();
    let max_x = narrow
        .mind_nodes
        .iter()
        .map(|n| n.x + n.width as i32)
        .max()
        .unwrap();
    assert!(max_x <= view.width as i32 || !narrow.mind_collapsed.is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_rename_and_tick_write_back_to_the_note() {
    let root = vault("edit");
    let mut app = open_map(&root, "Plan.md");
    draw(&mut app, 140, 36);

    // `a` on a heading adds a bullet to that section and selects it.
    select(&mut app, "Goals");
    press(&mut app, KeyCode::Char('a'));
    assert!(matches!(app.modal, ModalOverlay::InputDialog { .. }));
    type_and_enter(&mut app, "Hire a designer");
    let note = fs::read_to_string(root.join("Plan.md")).unwrap();
    assert!(
        note.contains("- [ ] Launch\n- Hire a designer\n\n## Risks"),
        "{note}"
    );
    assert_eq!(selected_label(&app), "Hire a designer");

    // `A` adds a sibling heading after the whole section.
    select(&mut app, "Goals");
    press(&mut app, KeyCode::Char('A'));
    type_and_enter(&mut app, "Budget");
    let note = fs::read_to_string(root.join("Plan.md")).unwrap();
    assert!(
        note.contains("- Hire a designer\n\n## Budget\n\n## Risks"),
        "{note}"
    );

    // `r` pre-fills the raw text (links intact) and keeps the checkbox.
    select(&mut app, "Launch");
    press(&mut app, KeyCode::Char('r'));
    match &app.modal {
        ModalOverlay::InputDialog { value, .. } => assert_eq!(value, "Launch"),
        _ => panic!("rename dialog expected"),
    }
    type_and_enter(&mut app, " [[Design Notes]]");
    let note = fs::read_to_string(root.join("Plan.md")).unwrap();
    assert!(note.contains("- [ ] Launch [[Design Notes]]\n"), "{note}");

    // `x` ticks the task in the file.
    select(&mut app, "Launch Design Notes");
    press(&mut app, KeyCode::Char('x'));
    let note = fs::read_to_string(root.join("Plan.md")).unwrap();
    assert!(note.contains("- [x] Launch [[Design Notes]]\n"), "{note}");
    assert_eq!(
        selected_label(&app),
        "Launch Design Notes",
        "selection stays on the task"
    );

    // Folds survive edits that insert lines above them.
    select(&mut app, "Risks");
    let risks_id = app.mind_nodes[app.mind_selected_idx].id;
    app.mind_collapsed.insert(risks_id);
    select(&mut app, "Ship v1");
    press(&mut app, KeyCode::Char('a'));
    type_and_enter(&mut app, "Changelog");
    let risks = app.mind_nodes.iter().find(|n| n.label == "Risks").unwrap();
    assert!(
        risks.is_collapsed,
        "Risks should still be folded after the insert"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn focus_and_dive_into_linked_notes() {
    let root = vault("focus");
    let mut app = open_map(&root, "Plan.md");
    draw(&mut app, 140, 36);

    select(&mut app, "Goals");
    press(&mut app, KeyCode::Char('z'));
    assert_eq!(
        app.mind_nodes.iter().find(|n| n.depth == 0).unwrap().label,
        "Goals"
    );
    assert!(!app.mind_nodes.iter().any(|n| n.label == "Risks"));
    assert_eq!(app.mind_focus_trail, vec!["Plan".to_string()]);
    press(&mut app, KeyCode::Backspace);
    assert!(app.mind_nodes.iter().any(|n| n.label == "Risks"));
    assert_eq!(selected_label(&app), "Goals");

    // `o` on the center dives into the linked note's map and stays in the Mind Map tab.
    select(&mut app, "Plan");
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(app.active_file.as_deref(), Some("Design Notes.md"));
    assert_eq!(app.tab, ActiveTab::MindMap);
    assert!(app.mind_nodes.iter().any(|n| n.label == "Layout"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mindmap_code_blocks_are_read_only() {
    let root = vault("block");
    fs::write(
        root.join("Block.md"),
        "# Block\n\n```mindmap\nroot((Idea))\n  Child\n```\n",
    )
    .unwrap();
    let mut app = open_map(&root, "Block.md");
    draw(&mut app, 120, 30);
    select(&mut app, "Child");
    press(&mut app, KeyCode::Char('a'));
    assert!(matches!(app.modal, ModalOverlay::None));
    assert!(
        app.status_msg.contains("mindmap block"),
        "{}",
        app.status_msg
    );
    let _ = fs::remove_dir_all(&root);
}

//! Regression tests for vault-dependent problems that used to block editing silently:
//! non-UTF-8 notes, read-only files, paths with leading spaces, symlinks and unknown text types.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use orbit_kb::app::App;
use orbit_kb::config::AppConfig;
use orbit_kb::transfer::TransferRegistry;
use orbit_kb::vault::{TextEncoding, VaultIndex, decode_text};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

fn temp_vault(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("orbit_editing_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn make_app(root: &Path) -> App {
    let vault = VaultIndex::scan(root).expect("scan vault");
    let config = AppConfig::default();
    let (tx, rx) = mpsc::unbounded_channel();
    let reg = TransferRegistry::new(vault.root.clone(), config.attachments_folder.clone(), tx);
    App::new(vault, config, reg, rx)
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn set_readonly(path: &Path, readonly: bool) {
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_readonly(readonly);
    fs::set_permissions(path, perms).unwrap();
}

#[test]
fn decodes_utf16_and_windows_1252_text() {
    let (text, enc) = decode_text(b"# Caf\xe9 \x93quoted\x94\n".to_vec());
    assert_eq!(enc, TextEncoding::Windows1252);
    assert_eq!(text, "# Café “quoted”\n");

    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "# Hello ✓\n".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let (text, enc) = decode_text(utf16);
    assert_eq!(enc, TextEncoding::Utf16Le);
    assert_eq!(text, "# Hello ✓\n");

    let (text, enc) = decode_text("plain ✓".as_bytes().to_vec());
    assert_eq!(enc, TextEncoding::Utf8);
    assert_eq!(text, "plain ✓");
}

#[test]
fn non_utf8_notes_open_render_and_save_as_utf8() {
    let root = temp_vault("encodings");
    fs::create_dir_all(root.join("Notes")).unwrap();
    fs::write(root.join("Notes/Latin1.md"), b"# Caf\xe9\nnotes\n").unwrap();
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "# Hello\n".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(root.join("Notes/Utf16.md"), &utf16).unwrap();

    let mut app = make_app(&root);
    // Both notes are indexed as notes, so they render in the preview too.
    assert!(app.vault.notes.contains_key("Notes/Latin1.md"));
    assert!(app.vault.notes.contains_key("Notes/Utf16.md"));

    app.start_builtin_editor(Some("Notes/Latin1.md".into()));
    let ed = app.editor.as_ref().expect("Windows-1252 note must open for editing");
    assert_eq!(ed.lines[0], "# Café");
    assert!(app.status_msg.contains("Windows-1252"), "{}", app.status_msg);

    app.save_active_editor().expect("save");
    assert_eq!(fs::read_to_string(root.join("Notes/Latin1.md")).unwrap(), "# Café\nnotes\n");

    app.editor = None;
    app.start_builtin_editor(Some("Notes/Utf16.md".into()));
    assert_eq!(app.editor.as_ref().expect("UTF-16 note must open").lines[0], "# Hello");
    assert!(app.status_msg.contains("UTF-16"), "{}", app.status_msg);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn failed_save_keeps_changes_and_explains_why() {
    let root = temp_vault("readonly");
    let file = root.join("Locked.md");
    fs::write(&file, "# Locked\n").unwrap();
    set_readonly(&file, true);
    // Some CI containers run as root, where read-only files are still writable: nothing to test.
    if fs::OpenOptions::new().write(true).open(&file).is_ok() {
        set_readonly(&file, false);
        let _ = fs::remove_dir_all(&root);
        return;
    }

    let mut app = make_app(&root);
    app.start_builtin_editor(Some("Locked.md".into()));
    assert!(app.editor.is_some(), "read-only files still open");
    assert!(app.status_msg.contains("read-only"), "{}", app.status_msg);

    press(&mut app, KeyCode::Char('i'));
    type_text(&mut app, "EDIT ");
    assert!(app.editor.as_ref().unwrap().dirty);

    // :w reports the failure and leaves the buffer dirty.
    app.execute_colon_command("w");
    assert!(app.editor.as_ref().unwrap().dirty, "failed save must not mark the buffer clean");
    assert!(app.status_msg.contains("Couldn't save"), "{}", app.status_msg);

    // :wq must not quit when the save failed.
    app.execute_colon_command("wq");
    assert!(!app.should_quit);

    // Esc (Insert -> Normal -> close) keeps the editor open instead of dropping the edits.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.editor.is_some(), "editor must stay open after a failed save");
    assert!(app.status_msg.contains(":q!"), "{}", app.status_msg);
    assert_eq!(fs::read_to_string(&file).unwrap(), "# Locked\n");

    // :q! discards explicitly.
    app.execute_colon_command("q!");
    assert!(app.editor.is_none());
    assert!(!app.should_quit);

    set_readonly(&file, false);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn saves_back_to_paths_with_leading_spaces() {
    let root = temp_vault("spaces");
    fs::create_dir_all(root.join(" Inbox")).unwrap();
    fs::write(root.join(" Inbox/Idea.md"), "# Idea\n").unwrap();

    let mut app = make_app(&root);
    app.start_builtin_editor(Some(" Inbox/Idea.md".into()));
    app.editor.as_mut().unwrap().lines[0] = "# Idea (edited)".into();
    app.save_active_editor().expect("save");

    assert_eq!(fs::read_to_string(root.join(" Inbox/Idea.md")).unwrap(), "# Idea (edited)\n");
    assert!(!root.join("Inbox").exists(), "save must not create a second copy");

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn symlinked_notes_are_indexed_and_save_through_the_link() {
    let root = temp_vault("symlink");
    let outside = temp_vault("symlink_target");
    fs::write(outside.join("Shared.md"), "# Shared\n").unwrap();
    std::os::unix::fs::symlink(outside.join("Shared.md"), root.join("Shared.md")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("Linked Folder")).unwrap();

    let mut app = make_app(&root);
    assert!(app.vault.files.iter().any(|f| f.rel_path == "Shared.md"));
    assert!(app.vault.files.iter().any(|f| f.rel_path == "Linked Folder/Shared.md"));

    app.start_builtin_editor(Some("Shared.md".into()));
    app.editor.as_mut().unwrap().lines[0] = "# Shared (edited)".into();
    app.save_active_editor().expect("save");

    assert!(fs::symlink_metadata(root.join("Shared.md")).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(outside.join("Shared.md")).unwrap(), "# Shared (edited)\n");

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn plain_text_types_open_but_real_binaries_do_not() {
    let root = temp_vault("types");
    fs::write(root.join("plan.org"), "* plan\n").unwrap();
    fs::write(root.join("README"), "no extension\n").unwrap();
    fs::write(root.join("blob.dat"), [0u8, 159, 146, 150, 0, 1]).unwrap();

    let mut app = make_app(&root);
    for rel in ["plan.org", "README"] {
        app.editor = None;
        app.start_builtin_editor(Some(rel.into()));
        assert!(app.editor.is_some(), "{rel} should open: {}", app.status_msg);
    }

    app.editor = None;
    app.start_builtin_editor(Some("blob.dat".into()));
    assert!(app.editor.is_none());
    assert!(app.status_msg.contains("binary"), "{}", app.status_msg);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_files_explain_instead_of_doing_nothing() {
    let root = temp_vault("missing");
    fs::write(root.join("Gone.md"), "# Gone\n").unwrap();
    let mut app = make_app(&root);
    fs::remove_file(root.join("Gone.md")).unwrap();

    // Still indexed but deleted on disk.
    app.start_builtin_editor(Some("Gone.md".into()));
    assert!(app.editor.is_none());
    assert!(app.status_msg.contains("Can't open"), "{}", app.status_msg);

    // Not indexed at all.
    app.start_builtin_editor(Some("Never existed.md".into()));
    assert!(app.status_msg.contains("isn't in the vault index"), "{}", app.status_msg);

    let _ = fs::remove_dir_all(&root);
}

/// A fresh install has Vim keys on. Pressing [e] and typing straight away must edit the note,
/// and Enter must start a new line — in 2 Note and in the 1 Vault side pane.
#[test]
fn e_then_typing_edits_straight_away_with_default_settings() {
    use orbit_kb::app::ActiveTab;
    let root = temp_vault("type_after_e");
    fs::write(root.join("Note.md"), "# Note\n").unwrap();
    let mut app = make_app(&root);
    assert!(app.config.vim_mode, "default config should keep Vim keys on");

    for tab in [ActiveTab::Note, ActiveTab::Vault] {
        app.editor = None;
        app.active_file = Some("Note.md".into());
        app.tab = tab;
        press(&mut app, KeyCode::Char('e'));
        assert!(app.editor.is_some(), "[e] should open the editor: {}", app.status_msg);
        // End of the heading, Enter for a new line, then type.
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Enter);
        type_text(&mut app, "Hello");
        press(&mut app, KeyCode::Enter);
        type_text(&mut app, "World");
        let ed = app.editor.as_ref().unwrap();
        assert_eq!(ed.lines, vec!["# Note", "Hello", "World"], "typing in {tab:?} didn't edit");
        assert!(ed.dirty);
    }
    let _ = fs::remove_dir_all(&root);
}

/// With Vim keys on, Esc switches to NORMAL. Keys that do nothing there say how to get back
/// to typing instead of being silently swallowed.
#[test]
fn normal_mode_explains_instead_of_swallowing_keys() {
    use orbit_kb::editor::EditorMode;
    let root = temp_vault("normal_hint");
    fs::write(root.join("Note.md"), "# Note\n").unwrap();
    let mut app = make_app(&root);
    app.start_builtin_editor(Some("Note.md".into()));
    assert_eq!(app.editor.as_ref().unwrap().mode, EditorMode::Insert);
    assert!(app.status_msg.contains("just type"), "{}", app.status_msg);

    press(&mut app, KeyCode::Esc);
    assert_eq!(app.editor.as_ref().unwrap().mode, EditorMode::Normal);
    press(&mut app, KeyCode::Char('Q'));
    assert!(app.status_msg.contains("press i to type"), "{}", app.status_msg);
    app.status_msg.clear();
    press(&mut app, KeyCode::Enter);
    assert!(app.status_msg.contains("NORMAL mode"), "{}", app.status_msg);
    assert_eq!(app.editor.as_ref().unwrap().lines, vec!["# Note"]);

    press(&mut app, KeyCode::Char('i'));
    type_text(&mut app, "Z");
    assert!(app.editor.as_ref().unwrap().lines[0].contains('Z'));
    let _ = fs::remove_dir_all(&root);
}

/// The built-in editing check (`:doctor` / `orbit-kb doctor`): opens and types into every text
/// file with the real editor, reports what can't be saved and why, and changes nothing.
#[test]
fn doctor_reports_unsavable_files_and_proves_typing_works() {
    use orbit_kb::app::{ActiveTab, ModalOverlay};
    use orbit_kb::vault::editability::Severity;
    let root = temp_vault("doctor");
    fs::write(root.join("Fine.md"), "# Fine\n").unwrap();
    fs::create_dir_all(root.join("Inbox")).unwrap();
    fs::write(root.join("Inbox/Windows.md"), "# Win\r\nline\r\n").unwrap();
    let ro = root.join("ReadOnly.md");
    fs::write(&ro, "# RO\n").unwrap();
    set_readonly(&ro, true);
    // As root (some CI containers) read-only files are still writable.
    let can_block_writes = fs::OpenOptions::new().write(true).open(&ro).is_err();

    let mut app = make_app(&root);
    if can_block_writes {
        assert!(
            app.status_msg.contains("ReadOnly.md") && app.status_msg.contains(":doctor"),
            "start-up should warn: {}",
            app.status_msg
        );
    }
    app.load_file("Fine.md", false);
    app.tab = ActiveTab::Note;

    let report = app.check_editing();
    assert_eq!(report.checked, 3);
    // Every file took typing in the real editor.
    for (rel, issues) in &report.files {
        assert!(
            issues.iter().all(|i| !i.message.contains("Typing") && !i.message.contains("won't open")),
            "{rel}: {issues:?}"
        );
    }
    assert!(!report.files.iter().any(|(r, _)| r == "Fine.md"), "{:?}", report.files);
    let windows = report.files.iter().find(|(r, _)| r == "Inbox/Windows.md").expect("CRLF note");
    assert!(windows.1.iter().any(|i| i.severity == Severity::Info && i.message.contains("CRLF")));
    if can_block_writes {
        let (_, issues) = report.files.iter().find(|(r, _)| r == "ReadOnly.md").expect("read-only");
        assert!(issues.iter().any(|i| i.severity == Severity::Error && i.message.contains("read-only")));
        assert_eq!(report.count(Severity::Error), 1);
        assert_eq!(report.files[0].0, "ReadOnly.md", "worst first");
    }

    // The screen and the files are exactly as before.
    assert_eq!(app.active_file.as_deref(), Some("Fine.md"));
    assert_eq!(app.tab, ActiveTab::Note);
    assert!(app.editor.is_none());
    assert_eq!(fs::read_to_string(root.join("Fine.md")).unwrap(), "# Fine\n");
    assert_eq!(fs::read(root.join("Inbox/Windows.md")).unwrap(), b"# Win\r\nline\r\n");

    // `:doctor` shows the report; Esc closes it.
    app.execute_colon_command("doctor");
    assert!(matches!(app.modal, ModalOverlay::Report { .. }));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.modal, ModalOverlay::None));

    set_readonly(&ro, false);
    let _ = fs::remove_dir_all(&root);
}

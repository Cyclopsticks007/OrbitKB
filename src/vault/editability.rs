//! "Can I edit this?" checks for vault files: everything that could stop the built-in editor
//! from opening a file, or stop a save from landing, reported in plain words with a fix.
//!
//! The checks never change a file: write access is probed by opening the file for writing
//! without truncating or writing to it.

use std::fs;
use std::path::Path;

use super::{
    FileKind, TextEncoding, VaultFile, VaultIndex, describe_io_error, looks_like_text_file,
    read_text_file,
};

/// Files bigger than this still open, but editing gets sluggish.
const LARGE_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Editable; something worth knowing (e.g. line endings change on save).
    Info,
    /// Editable, but something may go wrong (e.g. cloud-only file).
    Warning,
    /// Can't be opened or saved.
    Error,
}

impl Severity {
    pub fn icon(self) -> &'static str {
        match self {
            Severity::Info => "ℹ",
            Severity::Warning => "⚠",
            Severity::Error => "✗",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
}

impl Issue {
    pub fn new(severity: Severity, message: impl Into<String>) -> Self {
        Self {
            severity,
            message: message.into(),
        }
    }
}

/// Result of checking every text file in a vault.
#[derive(Debug, Clone, Default)]
pub struct VaultCheck {
    /// Text files checked.
    pub checked: usize,
    /// Non-text files (images, spreadsheets, …) that aren't meant to be edited.
    pub skipped_binary: usize,
    /// Files with at least one issue, worst first.
    pub files: Vec<(String, Vec<Issue>)>,
    /// Files the editor can't read (or that are cloud-only placeholders a read would download).
    pub unopenable: Vec<String>,
}

impl VaultCheck {
    /// Add an issue found by another check (e.g. the editor self-test).
    pub fn add(&mut self, rel: &str, issue: Issue) {
        match self.files.iter_mut().find(|(r, _)| r == rel) {
            Some((_, issues)) => issues.push(issue),
            None => self.files.push((rel.to_string(), vec![issue])),
        }
    }

    /// Worst files first, then by path.
    pub fn sort(&mut self) {
        for (_, issues) in &mut self.files {
            issues.sort_by_key(|i| std::cmp::Reverse(i.severity));
            issues.dedup();
        }
        self.files.sort_by(|a, b| {
            let worst = |v: &Vec<Issue>| v.iter().map(|i| i.severity).max();
            worst(&b.1).cmp(&worst(&a.1)).then_with(|| a.0.cmp(&b.0))
        });
    }

    /// One-line verdict.
    pub fn summary(&self) -> String {
        let errors = self.count(Severity::Error);
        let warnings = self.count(Severity::Warning);
        if errors == 0 && warnings == 0 {
            format!(
                "✓ All {} text files open, take typing and can be saved",
                self.checked
            )
        } else {
            let mut parts = Vec::new();
            if errors > 0 {
                parts.push(format!("✗ {errors} can't be edited or saved"));
            }
            if warnings > 0 {
                parts.push(format!("⚠ {warnings} with warnings"));
            }
            format!("{} (of {} text files)", parts.join(" · "), self.checked)
        }
    }

    /// The full report as plain lines: summary, then each file and its issues.
    pub fn report_lines(&self) -> Vec<(Severity, String)> {
        let mut out = Vec::new();
        let worst = self
            .files
            .iter()
            .flat_map(|(_, v)| v.iter().map(|i| i.severity))
            .max()
            .unwrap_or(Severity::Info);
        out.push((worst, self.summary()));
        if self.skipped_binary > 0 {
            out.push((
                Severity::Info,
                format!(
                    "  ({} images, spreadsheets and other non-text files aren't editable here and were skipped)",
                    self.skipped_binary
                ),
            ));
        }
        for (rel, issues) in &self.files {
            let worst = issues
                .iter()
                .map(|i| i.severity)
                .max()
                .unwrap_or(Severity::Info);
            out.push((worst, String::new()));
            out.push((worst, format!("{} {}", worst.icon(), rel)));
            for issue in issues {
                out.push((
                    issue.severity,
                    format!("    {} {}", issue.severity.icon(), issue.message),
                ));
            }
        }
        out
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.files
            .iter()
            .filter(|(_, issues)| issues.iter().map(|i| i.severity).max() == Some(severity))
            .count()
    }
}

/// Whether the built-in editor treats `vf` as text (known text type, or sniffed as text).
pub fn opens_as_text(vf: &VaultFile) -> bool {
    vf.kind.is_editable_text()
        || (vf.kind == FileKind::Binary && looks_like_text_file(&vf.abs_path))
}

/// macOS file flags that block or delay editing. Returns (locked, cloud_only).
#[cfg(target_os = "macos")]
fn mac_flag_issues(path: &Path, issues: &mut Vec<Issue>) -> (bool, bool) {
    use std::os::macos::fs::MetadataExt;
    const UF_IMMUTABLE: u32 = 0x0000_0002;
    const SF_IMMUTABLE: u32 = 0x0002_0000;
    const SF_DATALESS: u32 = 0x4000_0000;
    let Ok(meta) = fs::metadata(path) else {
        return (false, false);
    };
    let flags = meta.st_flags();
    let locked = flags & (UF_IMMUTABLE | SF_IMMUTABLE) != 0;
    if locked {
        issues.push(Issue::new(
            Severity::Error,
            "Locked in Finder — it opens, but saving fails. Unlock it: Finder › Get Info › untick \"Locked\" (or run: chflags nouchg <file>).",
        ));
    }
    if flags & SF_DATALESS != 0 {
        issues.push(Issue::new(
            Severity::Warning,
            "Only stored in the cloud (iCloud/OneDrive \"online-only\") — it downloads when opened and can't be opened offline. Choose \"Keep Downloaded\"/\"Always keep on this device\" for the vault.",
        ));
        return (locked, true);
    }
    (locked, false)
}

#[cfg(not(target_os = "macos"))]
fn mac_flag_issues(_path: &Path, _issues: &mut Vec<Issue>) -> (bool, bool) {
    (false, false)
}

/// macOS "online-only" placeholder (iCloud Drive / OneDrive Files On-Demand): reading it
/// downloads it, so vault-wide checks leave its content alone.
pub fn is_cloud_only(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        fs::metadata(path).is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// Everything that decides whether a save can land, without reading the file's content:
/// broken links, missing files, Finder locks, cloud-only placeholders, permissions.
pub fn check_access(vault: &VaultIndex, vf: &VaultFile) -> Vec<Issue> {
    let (mut issues, _) = access_issues(vault, vf);
    issues.sort_by_key(|i| std::cmp::Reverse(i.severity));
    issues
}

/// Check one file: can the editor open it, will saving work, will saving change anything
/// besides the edit? Returns an empty list when everything is fine.
pub fn check_file(vault: &VaultIndex, vf: &VaultFile) -> Vec<Issue> {
    check_file_openable(vault, vf).0
}

/// [`check_file`], plus whether the editor can read the file at all.
fn check_file_openable(vault: &VaultIndex, vf: &VaultFile) -> (Vec<Issue>, bool) {
    let (mut issues, readable) = access_issues(vault, vf);
    let openable = readable && content_issues(vault, vf, &mut issues);
    issues.sort_by_key(|i| std::cmp::Reverse(i.severity));
    issues.dedup();
    (issues, openable)
}

/// Access issues, and whether the content can be read without side effects.
fn access_issues(vault: &VaultIndex, vf: &VaultFile) -> (Vec<Issue>, bool) {
    let mut issues = Vec::new();
    let path = &vf.abs_path;

    // Symlinks: broken links can't open; links out of the vault edit the real file elsewhere.
    if let Ok(link_meta) = fs::symlink_metadata(path)
        && link_meta.file_type().is_symlink()
    {
        match fs::canonicalize(path) {
            Err(_) => {
                issues.push(Issue::new(
                    Severity::Error,
                    "Broken shortcut (symlink) — the file it points to is gone.",
                ));
                return (issues, false);
            }
            Ok(target) => {
                let root = fs::canonicalize(&vault.root).unwrap_or_else(|_| vault.root.clone());
                if !target.starts_with(&root) {
                    issues.push(Issue::new(
                        Severity::Info,
                        format!(
                            "Symlink to a file outside the vault ({}) — edits change that file.",
                            target.display()
                        ),
                    ));
                }
            }
        }
    }

    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            issues.push(Issue::new(
                Severity::Error,
                format!("Can't be found or read: {}", describe_io_error(&e)),
            ));
            return (issues, false);
        }
    };

    // Reading a cloud-only placeholder downloads it; the warning says enough.
    let (locked, cloud_only) = mac_flag_issues(path, &mut issues);

    if locked {
        // Already explained; the write probe would only repeat it.
    } else if meta.permissions().readonly() {
        issues.push(Issue::new(
            Severity::Error,
            "The file is read-only — it opens, but saving fails. Make it writable: Finder › Get Info › Sharing & Permissions, or chmod u+w <file>.",
        ));
    } else if !cloud_only && let Err(e) = fs::OpenOptions::new().write(true).open(path) {
        // Opening for writing without truncating or writing leaves the file untouched.
        issues.push(Issue::new(
            Severity::Error,
            format!("Can't be saved: {}", describe_io_error(&e)),
        ));
    }
    (issues, !cloud_only)
}

/// Returns whether the content could be read.
fn content_issues(vault: &VaultIndex, vf: &VaultFile, issues: &mut Vec<Issue>) -> bool {
    let path = &vf.abs_path;
    if vf.size_bytes > LARGE_FILE_BYTES {
        issues.push(Issue::new(
            Severity::Warning,
            format!(
                "Large file ({:.1} MB) — editing may be slow.",
                vf.size_bytes as f64 / 1_048_576.0
            ),
        ));
    }

    match read_text_file(path) {
        Err(e) => {
            // The real problem: list it before anything the access checks found.
            issues.insert(
                0,
                Issue::new(
                    Severity::Error,
                    format!("Can't be opened: {}", describe_io_error(&e)),
                ),
            );
            false
        }
        Ok((text, encoding)) => {
            if encoding != TextEncoding::Utf8 {
                issues.push(Issue::new(
                    Severity::Info,
                    format!(
                        "Stored as {} — it opens fine and is saved back as UTF-8.",
                        encoding.label()
                    ),
                ));
            }
            if text.contains("\r\n") {
                issues.push(Issue::new(
                    Severity::Info,
                    "Windows line endings (CRLF) — saving from the editor converts them to LF.",
                ));
            }
            if vf.kind == FileKind::Markdown && !vault.notes.contains_key(&vf.rel_path) {
                issues.push(Issue::new(
                    Severity::Warning,
                    "Not indexed as a note — press [R] in 1 Vault to rescan.",
                ));
            }
            true
        }
    }
}

/// Check every file the editor would open as text.
pub fn check_vault(vault: &VaultIndex) -> VaultCheck {
    let mut report = VaultCheck::default();
    for vf in &vault.files {
        if !opens_as_text(vf) {
            report.skipped_binary += 1;
            continue;
        }
        report.checked += 1;
        let (issues, openable) = check_file_openable(vault, vf);
        if !openable {
            report.unopenable.push(vf.rel_path.clone());
        }
        if !issues.is_empty() {
            report.files.push((vf.rel_path.clone(), issues));
        }
    }
    report.sort();
    report
}

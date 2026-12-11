//! Write-back editing for the heading mind map: every change is applied to the note's
//! Markdown so the map and the note never disagree.

use crate::mindmap::tree::{MindNodeKind, PositionedMindNode};

/// Everything needed to edit the note at a mind map node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditTarget {
    pub kind: MindNodeKind,
    pub source_line: usize,
    pub last_line: usize,
    pub end_line: usize,
    pub first_child_heading: Option<u8>,
}

impl From<&PositionedMindNode> for EditTarget {
    fn from(n: &PositionedMindNode) -> Self {
        Self {
            kind: n.kind,
            source_line: n.source_line,
            last_line: n.last_line,
            end_line: n.end_line,
            first_child_heading: n.first_child_heading,
        }
    }
}

/// Result of an insertion: the new note text and the 0-based line of the inserted node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inserted {
    pub content: String,
    pub line: usize,
}

struct Lines {
    lines: Vec<String>,
    crlf: bool,
}

impl Lines {
    fn parse(markdown: &str) -> Self {
        let crlf = markdown.contains("\r\n");
        let lines = markdown
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        Self { lines, crlf }
    }

    /// Number of real lines (a trailing newline leaves one empty element at the end).
    fn real_len(&self) -> usize {
        if self.lines.last().is_some_and(|l| l.is_empty()) {
            self.lines.len() - 1
        } else {
            self.lines.len()
        }
    }

    fn get(&self, idx: usize) -> Option<&str> {
        if idx < self.real_len() {
            Some(self.lines[idx].as_str())
        } else {
            None
        }
    }

    fn join(self) -> String {
        self.lines.join(if self.crlf { "\r\n" } else { "\n" })
    }

    /// Insert `block` at `at`, adding blank lines around headings so the Markdown stays tidy.
    /// Returns the index of the first non-blank inserted line.
    fn insert(&mut self, at: usize, text: String, pad_heading: bool) -> usize {
        let at = at.min(self.real_len());
        let mut block = Vec::new();
        let mut offset = 0;
        if pad_heading && at > 0 && self.get(at - 1).is_some_and(|l| !l.trim().is_empty()) {
            block.push(String::new());
            offset = 1;
        }
        block.push(text);
        if pad_heading && self.get(at).is_some_and(|l| !l.trim().is_empty()) {
            block.push(String::new());
        }
        self.lines.splice(at..at, block);
        at + offset
    }
}

fn heading_line(level: u8, text: &str) -> String {
    format!("{} {}", "#".repeat(level.clamp(1, 6) as usize), text.trim())
}

/// Leading whitespace, list marker (with trailing space) and optional checkbox of a list line.
fn list_prefix(line: &str) -> Option<(String, String, Option<bool>)> {
    let ws_len = line.len() - line.trim_start().len();
    let ws = line[..ws_len].to_string();
    let rest = &line[ws_len..];
    let marker_len = if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        2
    } else {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
            digits + 2
        } else {
            return None;
        }
    };
    let marker = rest[..marker_len].to_string();
    let after = &rest[marker_len..];
    let checkbox = if after.starts_with("[ ] ") || after.starts_with("[] ") {
        Some(false)
    } else if after.starts_with("[x] ") || after.starts_with("[X] ") {
        Some(true)
    } else {
        None
    };
    Some((ws, marker, checkbox))
}

fn sibling_marker(marker: &str) -> String {
    let digits: String = marker.chars().take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<usize>() {
        Ok(n) => format!("{}{}", n + 1, &marker[digits.len()..]),
        Err(_) => marker.to_string(),
    }
}

fn bullet_text(ws: &str, marker: &str, task: bool, text: &str) -> String {
    format!(
        "{}{}{}{}",
        ws,
        marker,
        if task { "[ ] " } else { "" },
        text.trim()
    )
}

/// Add a child idea under `t`:
/// - root / headings with sub-headings → a new sub-heading at the end of the section
/// - headings without sub-headings → a bullet at the end of the heading's own text
/// - bullets / tasks → a nested bullet (task under a task) after the item's last child
pub fn insert_child(markdown: &str, t: &EditTarget, text: &str) -> Option<Inserted> {
    let mut doc = Lines::parse(markdown);
    let line = match t.kind {
        MindNodeKind::Root | MindNodeKind::Heading(_) => {
            if let Some(level) = t.first_child_heading {
                doc.insert(t.end_line, heading_line(level, text), true)
            } else {
                let start = match t.kind {
                    MindNodeKind::Root => 0,
                    _ => t.source_line + 1,
                };
                let end = t.end_line.min(doc.real_len());
                let after = (start..end)
                    .rev()
                    .find(|&i| doc.get(i).is_some_and(|l| !l.trim().is_empty()))
                    .map(|i| i + 1)
                    .unwrap_or(start);
                doc.insert(after, bullet_text("", "- ", false, text), false)
            }
        }
        MindNodeKind::Row => return None,
        MindNodeKind::Bullet | MindNodeKind::Task(_) | MindNodeKind::Link => {
            let src = doc.get(t.source_line)?.to_string();
            let (ws, _, checkbox) = list_prefix(&src)?;
            let child_ws = if ws.contains('\t') {
                format!("{}\t", ws)
            } else {
                format!("{}  ", ws)
            };
            doc.insert(
                t.last_line + 1,
                bullet_text(&child_ws, "- ", checkbox.is_some(), text),
                false,
            )
        }
    };
    Some(Inserted {
        content: doc.join(),
        line,
    })
}

/// Add a sibling idea after `t` (same heading level / list indentation).
pub fn insert_sibling(markdown: &str, t: &EditTarget, text: &str) -> Option<Inserted> {
    match t.kind {
        MindNodeKind::Root => insert_child(markdown, t, text),
        MindNodeKind::Heading(level) => {
            let mut doc = Lines::parse(markdown);
            let line = doc.insert(t.end_line, heading_line(level, text), true);
            Some(Inserted {
                content: doc.join(),
                line,
            })
        }
        MindNodeKind::Row => None,
        MindNodeKind::Bullet | MindNodeKind::Task(_) | MindNodeKind::Link => {
            let mut doc = Lines::parse(markdown);
            let src = doc.get(t.source_line)?.to_string();
            let (ws, marker, checkbox) = list_prefix(&src)?;
            let line = doc.insert(
                t.last_line + 1,
                bullet_text(&ws, &sibling_marker(&marker), checkbox.is_some(), text),
                false,
            );
            Some(Inserted {
                content: doc.join(),
                line,
            })
        }
    }
}

/// The node's text exactly as written in the note (keeps `[[links]]` and formatting), used to
/// pre-fill the rename dialog.
pub fn raw_text(markdown: &str, t: &EditTarget) -> Option<String> {
    let doc = Lines::parse(markdown);
    let src = doc.get(t.source_line)?;
    match t.kind {
        MindNodeKind::Root => None,
        MindNodeKind::Heading(_) => {
            let body = src.trim_start().trim_start_matches('#').trim();
            Some(body.trim_end_matches('#').trim_end().to_string())
        }
        _ => {
            let (ws, marker, checkbox) = list_prefix(src)?;
            let skip = ws.len() + marker.len() + if checkbox.is_some() { 4 } else { 0 };
            Some(src.get(skip..).unwrap_or("").trim().to_string())
        }
    }
}

/// Replace the node's text, keeping its heading level or list marker / checkbox.
pub fn rename(markdown: &str, t: &EditTarget, text: &str) -> Option<String> {
    let mut doc = Lines::parse(markdown);
    let src = doc.get(t.source_line)?.to_string();
    let new_line = match t.kind {
        MindNodeKind::Root => return None,
        MindNodeKind::Heading(level) => heading_line(level, text),
        _ => {
            let (ws, marker, checkbox) = list_prefix(&src)?;
            let cb = match checkbox {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            };
            format!("{}{}{}{}", ws, marker, cb, text.trim())
        }
    };
    doc.lines[t.source_line] = new_line;
    Some(doc.join())
}

/// Toggle `- [ ]` ↔ `- [x]` on a task line.
pub fn toggle_task(markdown: &str, line: usize) -> Option<String> {
    let mut doc = Lines::parse(markdown);
    let src = doc.get(line)?.to_string();
    let (ws, marker, checkbox) = list_prefix(&src)?;
    let checked = checkbox?;
    let start = ws.len() + marker.len();
    let rest = &src[start..];
    let rest = rest.split_once("] ").map(|(_, r)| r).unwrap_or("");
    doc.lines[line] = format!(
        "{}{}[{}] {}",
        ws,
        marker,
        if checked { " " } else { "x" },
        rest
    );
    Some(doc.join())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mindmap::MindMapLayout;
    use crate::mindmap::MindStyle;
    use crate::mindmap::tree::{build_note_mind_tree, layout_mind_tree};
    use std::collections::HashSet;

    const NOTE: &str = "# Plan\n\nIntro.\n\n## Goals\n- Ship v1\n  - Write docs\n- [ ] Launch\n\n## Risks\nToo tight.\n";

    fn target(md: &str, label: &str) -> EditTarget {
        let root = build_note_mind_tree("Plan", md, true);
        let nodes = layout_mind_tree(
            &root,
            &HashSet::new(),
            MindMapLayout::Radial,
            MindStyle::Organic,
        );
        let n = nodes
            .iter()
            .find(|n| n.label == label)
            .unwrap_or_else(|| panic!("no node {label}"));
        EditTarget::from(n)
    }

    #[test]
    fn add_child_to_heading_appends_a_bullet() {
        let r = insert_child(NOTE, &target(NOTE, "Goals"), "Hire").unwrap();
        assert!(
            r.content.contains("- [ ] Launch\n- Hire\n\n## Risks"),
            "{}",
            r.content
        );
        assert_eq!(r.content.lines().nth(r.line), Some("- Hire"));

        let r = insert_child(NOTE, &target(NOTE, "Risks"), "Budget").unwrap();
        assert!(
            r.content.ends_with("Too tight.\n- Budget\n"),
            "{}",
            r.content
        );
    }

    #[test]
    fn add_child_to_root_adds_a_heading_at_the_same_level() {
        let r = insert_child(NOTE, &target(NOTE, "Plan"), "Timeline").unwrap();
        assert!(
            r.content.ends_with("Too tight.\n\n## Timeline\n"),
            "{}",
            r.content
        );
        assert_eq!(r.content.lines().nth(r.line), Some("## Timeline"));
    }

    #[test]
    fn add_sibling_heading_lands_after_the_whole_section() {
        let r = insert_sibling(NOTE, &target(NOTE, "Goals"), "Budget").unwrap();
        assert!(
            r.content.contains("- [ ] Launch\n\n## Budget\n\n## Risks"),
            "{}",
            r.content
        );
        assert_eq!(r.content.lines().nth(r.line), Some("## Budget"));
    }

    #[test]
    fn nested_bullet_edits_keep_indentation_and_checkboxes() {
        let r = insert_child(NOTE, &target(NOTE, "Ship v1"), "Changelog").unwrap();
        assert!(
            r.content
                .contains("  - Write docs\n  - Changelog\n- [ ] Launch"),
            "{}",
            r.content
        );

        let r = insert_sibling(NOTE, &target(NOTE, "Launch"), "Announce").unwrap();
        assert!(
            r.content.contains("- [ ] Launch\n- [ ] Announce\n"),
            "{}",
            r.content
        );

        let r = insert_sibling(NOTE, &target(NOTE, "Write docs"), "Record demo").unwrap();
        assert!(
            r.content.contains("  - Write docs\n  - Record demo\n"),
            "{}",
            r.content
        );
    }

    #[test]
    fn rename_and_toggle_preserve_structure() {
        let t = target(NOTE, "Launch");
        assert_eq!(raw_text(NOTE, &t).as_deref(), Some("Launch"));
        let renamed = rename(NOTE, &t, "Launch [[Beta]]").unwrap();
        assert!(renamed.contains("- [ ] Launch [[Beta]]\n"));

        let toggled = toggle_task(NOTE, t.source_line).unwrap();
        assert!(toggled.contains("- [x] Launch\n"));
        assert_eq!(toggle_task(&toggled, t.source_line).unwrap(), NOTE);

        let h = target(NOTE, "Risks");
        assert!(
            rename(NOTE, &h, "Open risks")
                .unwrap()
                .contains("\n## Open risks\n")
        );
        assert!(
            rename(NOTE, &target(NOTE, "Plan"), "x").is_none(),
            "root is the note itself"
        );
    }

    #[test]
    fn crlf_notes_stay_crlf() {
        let crlf = NOTE.replace('\n', "\r\n");
        let r = insert_child(&crlf, &target(&crlf, "Goals"), "Hire").unwrap();
        assert!(r.content.contains("- [ ] Launch\r\n- Hire\r\n"));
        assert!(!r.content.replace("\r\n", "").contains('\n'));
    }
}

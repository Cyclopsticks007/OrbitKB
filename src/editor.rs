use crate::markdown::tables::format_markdown_tables;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Normal,
    Insert,
}

impl EditorMode {
    pub fn label(self) -> &'static str {
        match self {
            EditorMode::Normal => "NORMAL",
            EditorMode::Insert => "INSERT",
        }
    }
}

#[derive(Debug, Clone)]
struct Snapshot {
    lines: Vec<String>,
    cursor_row: usize,
    cursor_col: usize,
}

#[derive(Debug, Clone)]
pub struct TextEditor {
    pub rel_path: String,
    pub lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub scroll_row: usize,
    pub mode: EditorMode,
    pub dirty: bool,
    pub split_preview: bool,
    pub yank_buffer: Option<String>,
    pub pending_key: Option<char>,
    pub autocomplete_idx: usize,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
}

impl TextEditor {
    /// Opens ready to type (INSERT), whatever the Vim-keys setting: with Vim keys on, Esc
    /// switches to NORMAL for commands. Opening in NORMAL made [e] look broken — letters ran
    /// as commands (`x`, `dd` even deleted text) and Enter did nothing.
    pub fn new(rel_path: String, content: &str) -> Self {
        let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        Self {
            rel_path,
            lines,
            cursor_row: 0,
            cursor_col: 0,
            scroll_row: 0,
            mode: EditorMode::Insert,
            dirty: false,
            split_preview: true,
            yank_buffer: None,
            pending_key: None,
            autocomplete_idx: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        if !s.ends_with('\n') {
            s.push('\n');
        }
        s
    }

    fn save_undo(&mut self) {
        if self.undo_stack.len() >= 100 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(Snapshot {
            lines: self.lines.clone(),
            cursor_row: self.cursor_row,
            cursor_col: self.cursor_col,
        });
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(snap) = self.undo_stack.pop() {
            self.redo_stack.push(Snapshot {
                lines: self.lines.clone(),
                cursor_row: self.cursor_row,
                cursor_col: self.cursor_col,
            });
            self.lines = snap.lines;
            self.cursor_row = snap.cursor_row.min(self.lines.len().saturating_sub(1));
            self.cursor_col = snap.cursor_col;
            self.clamp_col();
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn redo(&mut self) -> bool {
        if let Some(snap) = self.redo_stack.pop() {
            self.undo_stack.push(Snapshot {
                lines: self.lines.clone(),
                cursor_row: self.cursor_row,
                cursor_col: self.cursor_col,
            });
            self.lines = snap.lines;
            self.cursor_row = snap.cursor_row.min(self.lines.len().saturating_sub(1));
            self.cursor_col = snap.cursor_col;
            self.clamp_col();
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn line_char_len(&self, row: usize) -> usize {
        self.lines
            .get(row)
            .map(|l| l.chars().count())
            .unwrap_or(0)
    }

    pub fn clamp_col(&mut self) {
        let len = self.line_char_len(self.cursor_row);
        self.cursor_col = self.cursor_col.min(len);
    }

    pub fn ensure_visible(&mut self, viewport_height: usize) {
        let vh = viewport_height.max(1);
        if self.cursor_row < self.scroll_row {
            self.scroll_row = self.cursor_row;
        } else if self.cursor_row >= self.scroll_row + vh {
            self.scroll_row = self.cursor_row + 1 - vh;
        }
    }

    pub fn move_up(&mut self, steps: usize) {
        self.cursor_row = self.cursor_row.saturating_sub(steps);
        self.clamp_col();
    }

    pub fn move_down(&mut self, steps: usize) {
        let max_row = self.lines.len().saturating_sub(1);
        self.cursor_row = (self.cursor_row + steps).min(max_row);
        self.clamp_col();
    }

    pub fn move_left(&mut self) {
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
        } else if self.cursor_row > 0 && self.mode == EditorMode::Insert {
            self.cursor_row -= 1;
            self.cursor_col = self.line_char_len(self.cursor_row);
        }
    }

    pub fn move_right(&mut self) {
        let len = self.line_char_len(self.cursor_row);
        if self.cursor_col < len {
            self.cursor_col += 1;
        } else if self.mode == EditorMode::Insert && self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = 0;
        }
    }

    pub fn move_word_forward(&mut self) {
        let chars: Vec<char> = self.lines[self.cursor_row].chars().collect();
        let mut c = self.cursor_col;
        while c < chars.len() && !chars[c].is_whitespace() {
            c += 1;
        }
        while c < chars.len() && chars[c].is_whitespace() {
            c += 1;
        }
        if c >= chars.len() && self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = 0;
        } else {
            self.cursor_col = c.min(chars.len());
        }
    }

    pub fn move_word_backward(&mut self) {
        if self.cursor_col == 0 {
            if self.cursor_row > 0 {
                self.cursor_row -= 1;
                self.cursor_col = self.line_char_len(self.cursor_row);
            }
            return;
        }
        let chars: Vec<char> = self.lines[self.cursor_row].chars().collect();
        let mut c = self.cursor_col.min(chars.len()).saturating_sub(1);
        while c > 0 && chars[c].is_whitespace() {
            c -= 1;
        }
        while c > 0 && !chars[c - 1].is_whitespace() {
            c -= 1;
        }
        self.cursor_col = c;
    }

    pub fn insert_char(&mut self, ch: char) {
        self.save_undo();
        let line = &mut self.lines[self.cursor_row];
        let byte_idx = char_to_byte_idx(line, self.cursor_col);
        line.insert(byte_idx, ch);
        self.cursor_col += 1;
        self.dirty = true;
        self.autocomplete_idx = 0;
    }

    pub fn insert_str(&mut self, s: &str) {
        self.save_undo();
        for ch in s.chars() {
            if ch == '\n' {
                self.insert_newline_no_undo();
            } else {
                let line = &mut self.lines[self.cursor_row];
                let byte_idx = char_to_byte_idx(line, self.cursor_col);
                line.insert(byte_idx, ch);
                self.cursor_col += 1;
            }
        }
        self.dirty = true;
    }

    pub fn insert_newline(&mut self) {
        self.save_undo();
        self.insert_newline_no_undo();
        self.dirty = true;
    }

    fn insert_newline_no_undo(&mut self) {
        let cur = &self.lines[self.cursor_row];
        let byte_idx = char_to_byte_idx(cur, self.cursor_col);
        let tail = cur[byte_idx..].to_string();

        // Smart Markdown list continuation!
        let prefix = smart_list_continuation(&cur[..byte_idx]);
        self.lines[self.cursor_row].truncate(byte_idx);
        let new_line = format!("{}{}", prefix, tail);
        let prefix_chars = prefix.chars().count();
        self.cursor_row += 1;
        self.lines.insert(self.cursor_row, new_line);
        self.cursor_col = prefix_chars;
    }

    pub fn backspace(&mut self) {
        if self.cursor_col > 0 {
            self.save_undo();
            let line = &mut self.lines[self.cursor_row];
            let end_b = char_to_byte_idx(line, self.cursor_col);
            let start_b = char_to_byte_idx(line, self.cursor_col - 1);
            line.replace_range(start_b..end_b, "");
            self.cursor_col -= 1;
            self.dirty = true;
            self.autocomplete_idx = 0;
        } else if self.cursor_row > 0 {
            self.save_undo();
            let tail = self.lines.remove(self.cursor_row);
            self.cursor_row -= 1;
            let prev_len = self.line_char_len(self.cursor_row);
            self.lines[self.cursor_row].push_str(&tail);
            self.cursor_col = prev_len;
            self.dirty = true;
        }
    }

    pub fn delete_char(&mut self) {
        let len = self.line_char_len(self.cursor_row);
        if self.cursor_col < len {
            self.save_undo();
            let line = &mut self.lines[self.cursor_row];
            let start_b = char_to_byte_idx(line, self.cursor_col);
            let end_b = char_to_byte_idx(line, self.cursor_col + 1);
            line.replace_range(start_b..end_b, "");
            self.dirty = true;
        } else if self.cursor_row + 1 < self.lines.len() {
            self.save_undo();
            let next = self.lines.remove(self.cursor_row + 1);
            self.lines[self.cursor_row].push_str(&next);
            self.dirty = true;
        }
    }

    pub fn delete_current_line(&mut self) -> String {
        self.save_undo();
        let removed = if self.lines.len() == 1 {
            std::mem::take(&mut self.lines[0])
        } else {
            let r = self.lines.remove(self.cursor_row);
            if self.cursor_row >= self.lines.len() {
                self.cursor_row = self.lines.len() - 1;
            }
            r
        };
        self.clamp_col();
        self.yank_buffer = Some(removed.clone());
        self.dirty = true;
        removed
    }

    pub fn paste_line(&mut self, below: bool) {
        let Some(yanked) = self.yank_buffer.clone() else {
            return;
        };
        self.save_undo();
        let idx = if below {
            (self.cursor_row + 1).min(self.lines.len())
        } else {
            self.cursor_row
        };
        self.lines.insert(idx, yanked);
        self.cursor_row = idx;
        self.cursor_col = 0;
        self.dirty = true;
    }

    pub fn open_line(&mut self, below: bool) {
        self.save_undo();
        let idx = if below {
            self.cursor_row + 1
        } else {
            self.cursor_row
        };
        self.lines.insert(idx, String::new());
        self.cursor_row = idx;
        self.cursor_col = 0;
        self.mode = EditorMode::Insert;
        self.dirty = true;
    }

    /// Format all Markdown tables in the buffer in-place!
    pub fn format_tables_in_buffer(&mut self) -> usize {
        let raw = self.text();
        let (formatted, count) = format_markdown_tables(&raw);
        if count > 0 && formatted != raw {
            self.save_undo();
            self.lines = formatted.lines().map(|s| s.to_string()).collect();
            if self.lines.is_empty() {
                self.lines.push(String::new());
            }
            self.cursor_row = self.cursor_row.min(self.lines.len() - 1);
            self.clamp_col();
            self.dirty = true;
        }
        count
    }

    pub fn insert_table_skeleton(&mut self) {
        self.save_undo();
        let tpl = [
            "| Column 1 | Column 2 | Column 3 |",
            "| :--- | :--- | ---: |",
            "| Item A | Details | 100 |",
            "| Item B | Details | 200 |",
        ];
        let insert_at = (self.cursor_row + 1).min(self.lines.len());
        for (offset, row) in tpl.iter().enumerate() {
            self.lines.insert(insert_at + offset, (*row).to_string());
        }
        self.cursor_row = insert_at + 2;
        self.cursor_col = 2;
        self.dirty = true;
    }

    /// Insert an inline image embed (`![[image.png]]` or `![caption](path)`) cleanly on its own line.
    pub fn insert_image_embed(&mut self, embed_line: &str) {
        self.save_undo();
        let cur_empty = self
            .lines
            .get(self.cursor_row)
            .map(|l| l.trim().is_empty())
            .unwrap_or(false);
        if cur_empty {
            self.lines[self.cursor_row] = embed_line.to_string();
            let next = self.cursor_row + 1;
            self.lines.insert(next, String::new());
            self.cursor_row = next;
            self.cursor_col = 0;
        } else {
            let insert_at = (self.cursor_row + 1).min(self.lines.len());
            self.lines.insert(insert_at, embed_line.to_string());
            self.lines.insert(insert_at + 1, String::new());
            self.cursor_row = insert_at + 1;
            self.cursor_col = 0;
        }
        self.dirty = true;
        self.autocomplete_idx = 0;
    }

    /// Returns `true` if the active unclosed `[[` is an embed (`![[`).
    pub fn is_active_embed_query(&self) -> bool {
        if self.mode != EditorMode::Insert {
            return false;
        }
        let Some(line) = self.lines.get(self.cursor_row) else {
            return false;
        };
        let byte_idx = char_to_byte_idx(line, self.cursor_col);
        let prefix = &line[..byte_idx];
        let Some(open_pos) = prefix.rfind("[[") else {
            return false;
        };
        let after_open = &prefix[open_pos + 2..];
        if after_open.contains("]]") || after_open.contains('\n') {
            return false;
        }
        open_pos > 0 && prefix.as_bytes()[open_pos - 1] == b'!'
    }

    /// If in `Insert` mode and typing inside an unclosed `[[query`, return `Some(query)`.
    pub fn active_wikilink_query(&self) -> Option<String> {
        if self.mode != EditorMode::Insert {
            return None;
        }
        let line = self.lines.get(self.cursor_row)?;
        let byte_idx = char_to_byte_idx(line, self.cursor_col);
        let prefix = &line[..byte_idx];
        let open_pos = prefix.rfind("[[")?;
        let after_open = &prefix[open_pos + 2..];
        if after_open.contains("]]") || after_open.contains('\n') {
            return None;
        }
        Some(after_open.to_string())
    }

    /// Complete the active `[[query` with `[[target]]`.
    pub fn complete_wikilink(&mut self, target: &str) {
        let Some(line) = self.lines.get(self.cursor_row).cloned() else {
            return;
        };
        let byte_idx = char_to_byte_idx(&line, self.cursor_col);
        let prefix = &line[..byte_idx];
        let Some(open_pos) = prefix.rfind("[[") else {
            return;
        };
        self.save_undo();
        let suffix = &line[byte_idx..];
        let close_already = suffix.starts_with("]]");
        let replacement = if close_already {
            format!("[[{}", target)
        } else {
            format!("[[{}]]", target)
        };
        let new_prefix = format!("{}{}", &line[..open_pos], replacement);
        let new_col = new_prefix.chars().count();
        self.lines[self.cursor_row] = format!("{}{}", new_prefix, suffix);
        self.cursor_col = new_col;
        self.dirty = true;
        self.autocomplete_idx = 0;
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

fn smart_list_continuation(prefix_line: &str) -> String {
    let indent: String = prefix_line.chars().take_while(|c| *c == ' ').collect();
    let trimmed = &prefix_line[indent.len()..];
    if trimmed.starts_with("- [ ] ") || trimmed.starts_with("- [x] ") || trimmed.starts_with("- [X] ") {
        if trimmed.len() > 6 {
            return format!("{}- [ ] ", indent);
        }
    } else if trimmed.starts_with("- ") && trimmed.len() > 2 {
        return format!("{}- ", indent);
    } else if trimmed.starts_with("* ") && trimmed.len() > 2 {
        return format!("{}* ", indent);
    }
    indent
}

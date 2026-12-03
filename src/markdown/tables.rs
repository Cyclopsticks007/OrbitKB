use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTable {
    pub headers: Vec<String>,
    pub alignments: Vec<ColumnAlign>,
    pub rows: Vec<Vec<String>>,
    pub start_line: usize,
    pub end_line: usize,
}

impl ParsedTable {
    pub fn col_count(&self) -> usize {
        self.headers.len()
    }

    /// Format this `ParsedTable` into clean, aligned GFM Markdown lines.
    pub fn to_formatted_markdown_lines(&self) -> Vec<String> {
        let cols = self.col_count();
        if cols == 0 {
            return Vec::new();
        }

        let mut widths = vec![3usize; cols];
        for (c, h) in self.headers.iter().enumerate() {
            widths[c] = widths[c].max(UnicodeWidthStr::width(escape_pipes_outside_links(h).as_str()));
        }
        for row in &self.rows {
            for c in 0..cols {
                let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
                let escaped = escape_pipes_outside_links(cell);
                widths[c] = widths[c].max(UnicodeWidthStr::width(escaped.as_str()));
            }
        }

        let mut out = Vec::with_capacity(self.rows.len() + 2);

        // Header row
        let mut header_line = String::from("|");
        for c in 0..cols {
            let cell = escape_pipes_outside_links(&self.headers[c]);
            let padded = pad_str(&cell, widths[c], self.alignments[c]);
            header_line.push(' ');
            header_line.push_str(&padded);
            header_line.push_str(" |");
        }
        out.push(header_line);

        // Separator row
        let mut sep_line = String::from("|");
        for c in 0..cols {
            let w = widths[c];
            sep_line.push(' ');
            match self.alignments[c] {
                ColumnAlign::Left => {
                    sep_line.push(':');
                    sep_line.push_str(&"-".repeat(w.saturating_sub(1).max(2)));
                }
                ColumnAlign::Center => {
                    sep_line.push(':');
                    sep_line.push_str(&"-".repeat(w.saturating_sub(2).max(1)));
                    sep_line.push(':');
                }
                ColumnAlign::Right => {
                    sep_line.push_str(&"-".repeat(w.saturating_sub(1).max(2)));
                    sep_line.push(':');
                }
            }
            sep_line.push_str(" |");
        }
        out.push(sep_line);

        // Data rows
        for row in &self.rows {
            let mut row_line = String::from("|");
            for c in 0..cols {
                let raw = row.get(c).map(|s| s.as_str()).unwrap_or("");
                let cell = escape_pipes_outside_links(raw);
                let padded = pad_str(&cell, widths[c], self.alignments[c]);
                row_line.push(' ');
                row_line.push_str(&padded);
                row_line.push_str(" |");
            }
            out.push(row_line);
        }

        out
    }

    /// Compute responsive column widths for terminal rendering within `available_width`.
    pub fn compute_render_widths<F>(&self, available_width: usize, measure_cell: F) -> Vec<usize>
    where
        F: Fn(&str) -> usize,
    {
        let cols = self.col_count();
        if cols == 0 {
            return Vec::new();
        }

        let mut natural = vec![3usize; cols];
        for (c, h) in self.headers.iter().enumerate() {
            natural[c] = natural[c].max(measure_cell(h));
        }
        for row in &self.rows {
            for c in 0..cols {
                let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
                natural[c] = natural[c].max(measure_cell(cell));
            }
        }

        // Border overhead: `│ ` + cell + ` │` -> 3 * cols + 1
        let overhead = 3 * cols + 1;
        if available_width <= overhead + cols * 3 {
            return vec![4usize; cols];
        }
        let budget = available_width - overhead;
        let total_natural: usize = natural.iter().sum();
        if total_natural <= budget {
            return natural;
        }

        // Proportionally shrink wide columns while keeping narrow columns readable
        let mut widths = natural.clone();
        let min_col = 4usize;
        while widths.iter().sum::<usize>() > budget {
            if let Some((max_idx, &max_w)) = widths
                .iter()
                .enumerate()
                .filter(|(_, w)| **w > min_col)
                .max_by_key(|(_, w)| *w)
            {
                let excess = widths.iter().sum::<usize>() - budget;
                let step = (excess / 2).clamp(1, max_w.saturating_sub(min_col));
                widths[max_idx] = max_w - step;
            } else {
                break;
            }
        }
        widths
    }
}

pub fn pad_str(s: &str, width: usize, align: ColumnAlign) -> String {
    let cur = UnicodeWidthStr::width(s);
    if cur >= width {
        return s.to_string();
    }
    let diff = width - cur;
    match align {
        ColumnAlign::Left => format!("{}{}", s, " ".repeat(diff)),
        ColumnAlign::Right => format!("{}{}", " ".repeat(diff), s),
        ColumnAlign::Center => {
            let left = diff / 2;
            let right = diff - left;
            format!("{}{}{}", " ".repeat(left), s, " ".repeat(right))
        }
    }
}

fn escape_pipes_outside_links(cell: &str) -> String {
    // Normalize `[[Target|Alias]]` inside Markdown tables to `[[Target\|Alias]]` when serializing
    // if unescaped, while preserving already-escaped `\|`.
    let mut out = String::with_capacity(cell.len());
    let chars: Vec<char> = cell.chars().collect();
    let mut i = 0;
    let mut in_wikilink = 0usize;
    let mut in_code = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
            out.push(c);
            i += 1;
            continue;
        }
        if !in_code && c == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
            in_wikilink += 1;
            out.push_str("[[");
            i += 2;
            continue;
        }
        if !in_code && c == ']' && i + 1 < chars.len() && chars[i + 1] == ']' && in_wikilink > 0 {
            in_wikilink -= 1;
            out.push_str("]]");
            i += 2;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '|' {
            out.push_str("\\|");
            i += 2;
            continue;
        }
        if c == '|' && in_wikilink > 0 {
            out.push_str("\\|");
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Split a Markdown table row into trimmed cells, respecting `\|`, `` `code` ``, and `[[Target|Alias]]`!
pub fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    // Strip optional outer pipes
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed);
    let inner = if inner.ends_with('|') && !inner.ends_with("\\|") {
        &inner[..inner.len() - 1]
    } else {
        inner
    };

    let mut cells = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = inner.chars().collect();
    let mut i = 0;
    let mut wikilink_depth = 0usize;
    let mut in_code = false;

    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
            current.push(c);
            i += 1;
            continue;
        }
        if !in_code && c == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
            wikilink_depth += 1;
            current.push_str("[[");
            i += 2;
            continue;
        }
        if !in_code && c == ']' && i + 1 < chars.len() && chars[i + 1] == ']' && wikilink_depth > 0 {
            wikilink_depth -= 1;
            current.push_str("]]");
            i += 2;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '|' {
            if wikilink_depth > 0 {
                // Inside `[[Target\|Alias]]`, unescape to `|` for clean AST usage
                current.push('|');
            } else {
                current.push('|');
            }
            i += 2;
            continue;
        }
        if c == '|' && !in_code && wikilink_depth == 0 {
            cells.push(current.trim().to_string());
            current.clear();
            i += 1;
            continue;
        }
        current.push(c);
        i += 1;
    }
    cells.push(current.trim().to_string());
    cells
}

/// Check if a line is a Markdown table separator line (e.g. `| --- | :---: | ---: |` or `---|---`)
/// and return column alignments if valid.
pub fn parse_separator_row(line: &str) -> Option<Vec<ColumnAlign>> {
    let trimmed = line.trim();
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return None;
    }
    let cells = split_table_row(trimmed);
    if cells.is_empty() {
        return None;
    }

    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let c = cell.trim();
        if c.is_empty() {
            return None;
        }
        let left_colon = c.starts_with(':');
        let right_colon = c.ends_with(':');
        let core = c.trim_start_matches(':').trim_end_matches(':');
        if core.is_empty() || !core.chars().all(|ch| ch == '-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => ColumnAlign::Center,
            (false, true) => ColumnAlign::Right,
            _ => ColumnAlign::Left,
        };
        aligns.push(align);
    }
    Some(aligns)
}

pub fn looks_like_table_row(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.contains('|') && !t.starts_with("```") && !t.starts_with("~~~")
}

/// Try to parse a Markdown table starting at `lines[start]`.
/// Also detects multi-line tab-separated (TSV) tables if at least 2 consecutive lines share >= 2 tabs!
pub fn try_parse_table_at(lines: &[&str], start: usize) -> Option<ParsedTable> {
    if start + 1 >= lines.len() {
        return None;
    }

    let header_line = lines[start];
    let sep_line = lines[start + 1];

    // Case 1: Standard or loose pipe table (`Header | Header` + `--- | ---`)
    if looks_like_table_row(header_line) {
        if let Some(mut alignments) = parse_separator_row(sep_line) {
            let mut headers = split_table_row(header_line);
            let mut rows = Vec::new();
            let mut end = start + 1;

            while end + 1 < lines.len() && looks_like_table_row(lines[end + 1]) {
                // Stop if another separator appears unexpectedly? No, data rows won't match separator usually
                if parse_separator_row(lines[end + 1]).is_some() {
                    break;
                }
                rows.push(split_table_row(lines[end + 1]));
                end += 1;
            }

            let max_cols = headers
                .len()
                .max(alignments.len())
                .max(rows.iter().map(|r| r.len()).max().unwrap_or(0));

            headers.resize(max_cols, String::new());
            alignments.resize(max_cols, ColumnAlign::Left);
            for r in &mut rows {
                r.resize(max_cols, String::new());
            }

            return Some(ParsedTable {
                headers,
                alignments,
                rows,
                start_line: start,
                end_line: end,
            });
        }
    }

    // Case 2: Unformatted pipe block (>= 3 consecutive lines with identical pipe counts >= 2, missing separator row!)
    if header_line.trim().starts_with('|') && header_line.trim().ends_with('|') {
        let h_cells = split_table_row(header_line);
        if h_cells.len() >= 2 && looks_like_table_row(sep_line) && sep_line.trim().starts_with('|') {
            let s_cells = split_table_row(sep_line);
            if s_cells.len() == h_cells.len() {
                let mut rows = vec![s_cells];
                let mut end = start + 1;
                while end + 1 < lines.len()
                    && lines[end + 1].trim().starts_with('|')
                    && lines[end + 1].trim().ends_with('|')
                {
                    let mut r = split_table_row(lines[end + 1]);
                    r.resize(h_cells.len(), String::new());
                    rows.push(r);
                    end += 1;
                }
                let cols = h_cells.len();
                return Some(ParsedTable {
                    headers: h_cells,
                    alignments: vec![ColumnAlign::Left; cols],
                    rows,
                    start_line: start,
                    end_line: end,
                });
            }
        }
    }

    // Case 3: Tab-separated table block (>= 2 consecutive lines with identical tab count >= 1, outside code blocks)
    if header_line.contains('\t') && sep_line.contains('\t') && !header_line.starts_with('\t') {
        let h_tabs = header_line.matches('\t').count();
        let s_tabs = sep_line.matches('\t').count();
        if h_tabs >= 1 && h_tabs == s_tabs {
            let headers: Vec<String> = header_line.split('\t').map(|s| s.trim().to_string()).collect();
            let cols = headers.len();
            let mut rows = Vec::new();
            let second: Vec<String> = sep_line.split('\t').map(|s| s.trim().to_string()).collect();
            let second_is_sep = second
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':'));
            if !second_is_sep {
                rows.push(second);
            }
            let mut end = start + 1;
            while end + 1 < lines.len() && lines[end + 1].matches('\t').count() == h_tabs {
                let mut r: Vec<String> = lines[end + 1]
                    .split('\t')
                    .map(|s| s.trim().to_string())
                    .collect();
                r.resize(cols, String::new());
                rows.push(r);
                end += 1;
            }
            if !rows.is_empty() {
                return Some(ParsedTable {
                    headers,
                    alignments: vec![ColumnAlign::Left; cols],
                    rows,
                    start_line: start,
                    end_line: end,
                });
            }
        }
    }

    None
}

/// Scan an entire Markdown document (skipping frontmatter and fenced code blocks),
/// detect every table (standard, messy/jagged pipe tables, pipe blocks missing separators,
/// and tab-separated blocks), and format them into aligned Markdown tables!
/// Returns `(formatted_document, tables_formatted_count)`.
pub fn format_markdown_tables(markdown: &str) -> (String, usize) {
    let has_trailing_newline = markdown.ends_with('\n');
    let lines: Vec<&str> = markdown.lines().collect();
    if lines.is_empty() {
        return (markdown.to_string(), 0);
    }

    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    let mut count = 0usize;
    let mut in_fence = false;
    let mut fence_marker = "";

    // Skip YAML frontmatter intact
    if lines[0].trim() == "---" {
        out_lines.push(lines[0].to_string());
        i = 1;
        while i < lines.len() {
            out_lines.push(lines[i].to_string());
            let t = lines[i].trim();
            i += 1;
            if t == "---" || t == "..." {
                break;
            }
        }
    }

    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let marker = if trimmed.starts_with("```") { "```" } else { "~~~" };
            if !in_fence {
                in_fence = true;
                fence_marker = marker;
            } else if trimmed.starts_with(fence_marker) {
                in_fence = false;
            }
            out_lines.push(lines[i].to_string());
            i += 1;
            continue;
        }

        if !in_fence {
            if let Some(table) = try_parse_table_at(&lines, i) {
                let formatted = table.to_formatted_markdown_lines();
                out_lines.extend(formatted);
                count += 1;
                i = table.end_line + 1;
                continue;
            }
        }

        out_lines.push(lines[i].to_string());
        i += 1;
    }

    let mut result = out_lines.join("\n");
    if has_trailing_newline {
        result.push('\n');
    }
    (result, count)
}

/// Parse CSV or TSV text into a `ParsedTable` (RFC-4180 aware).
pub fn parse_delimited_table(text: &str, delimiter: char) -> Option<ParsedTable> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    current_field.push('"');
                    i += 2;
                    continue;
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(c);
            }
        } else if c == '"' && current_field.is_empty() {
            in_quotes = true;
        } else if c == delimiter {
            current_row.push(current_field.trim().to_string());
            current_field.clear();
        } else if c == '\n' {
            current_row.push(current_field.trim().trim_end_matches('\r').to_string());
            current_field.clear();
            if current_row.iter().any(|s| !s.is_empty()) {
                records.push(current_row);
            }
            current_row = Vec::new();
        } else if c != '\r' {
            current_field.push(c);
        }
        i += 1;
    }

    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field.trim().to_string());
        if current_row.iter().any(|s| !s.is_empty()) {
            records.push(current_row);
        }
    }

    if records.is_empty() {
        return None;
    }

    let max_cols = records.iter().map(|r| r.len()).max().unwrap_or(0);
    if max_cols == 0 {
        return None;
    }

    let mut headers = records.remove(0);
    headers.resize(max_cols, String::new());
    for r in &mut records {
        r.resize(max_cols, String::new());
    }

    // Auto-right-align purely numeric columns!
    let mut alignments = vec![ColumnAlign::Left; max_cols];
    if !records.is_empty() {
        for col in 0..max_cols {
            let all_numeric = records.iter().all(|r| {
                let v = r[col].trim().trim_start_matches('$').trim_end_matches('%').replace(',', "");
                v.is_empty() || v.parse::<f64>().is_ok()
            }) && records.iter().any(|r| !r[col].trim().is_empty());
            if all_numeric {
                alignments[col] = ColumnAlign::Right;
            }
        }
    }

    Some(ParsedTable {
        headers,
        alignments,
        rows: records,
        start_line: 0,
        end_line: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_jagged_tables_and_preserves_wikilinks_with_aliases() {
        let messy = "\
# Roadmap

Project | Owner | Budget | Link
---|---:|---:|:---:
Orbit KB | Alice | $1,200 | [[Orbit Migration|Orbit]]
Cloudflare SSH | Bob | $45 | [[Cloudflare Tunnel Setup]]

```markdown
unformatted | inside | codeblock
---|---|---
a | b | c
```
";
        let (formatted, count) = format_markdown_tables(messy);
        assert_eq!(count, 1);
        assert!(formatted.contains("| Project        | Owner | Budget |            Link             |"));
        assert!(formatted.contains("| Orbit KB       | Alice | $1,200 | [[Orbit Migration\\|Orbit]]  |"));
        // Codeblock left untouched
        assert!(formatted.contains("unformatted | inside | codeblock"));
    }

    #[test]
    fn converts_pipe_block_without_separator_into_table() {
        let raw = "| Metric | Latency |\n| P50 | 4ms |\n| P99 | 19ms |\n";
        let (formatted, count) = format_markdown_tables(raw);
        assert_eq!(count, 1);
        assert!(formatted.contains("| :---"));
        assert!(formatted.contains("| P99    | 19ms    |"));
    }
}

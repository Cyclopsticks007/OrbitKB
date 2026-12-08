pub mod tables;
pub mod wikilinks;

use unicode_width::UnicodeWidthStr;

use crate::yaml::{YamlValue, extract_frontmatter};
use tables::{ParsedTable, parse_delimited_table, try_parse_table_at};
use wikilinks::{WikiLink, parse_wikilink_inner};

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedDocument {
    pub frontmatter: Option<YamlValue>,
    pub blocks: Vec<DocBlock>,
    pub headings: Vec<HeadingEntry>,
    pub tasks: Vec<TaskEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingEntry {
    pub level: u8,
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEntry {
    pub checked: bool,
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSizeHint {
    Small,
    Medium,
    Large,
    Full,
    Pixels(u32, Option<u32>),
}

impl ImageSizeHint {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        match s.as_str() {
            "small" | "sm" | "s" => Some(Self::Small),
            "medium" | "md" | "m" => Some(Self::Medium),
            "large" | "lg" | "l" => Some(Self::Large),
            "full" | "xl" => Some(Self::Full),
            _ => {
                if let Some((w_str, h_str)) = s.split_once('x') {
                    let w = w_str.trim().parse::<u32>().ok()?;
                    let h = h_str.trim().parse::<u32>().ok()?;
                    if w > 0 && h > 0 {
                        return Some(Self::Pixels(w, Some(h)));
                    }
                } else if let Ok(w) = s.parse::<u32>() {
                    if w > 0 {
                        return Some(Self::Pixels(w, None));
                    }
                }
                None
            }
        }
    }

    /// Resolve this size hint into `(max_cols, max_rows)` constrained by the available note pane width.
    pub fn resolve_bounds(self, pane_width: usize) -> (u16, u16) {
        let max_pane = pane_width.saturating_sub(2).clamp(16, 120) as u16;
        match self {
            ImageSizeHint::Small => (28u16.min(max_pane), 12),
            ImageSizeHint::Medium => (48u16.min(max_pane), 18),
            ImageSizeHint::Large => (72u16.min(max_pane), 26),
            ImageSizeHint::Full => (max_pane, 34),
            ImageSizeHint::Pixels(w_px, h_px) => {
                // Match Obsidian's pixel width hints cleanly (~10 px per terminal column)
                let cols = ((w_px / 10).clamp(14, max_pane as u32)) as u16;
                let rows = h_px
                    .map(|h| ((h / 20).clamp(6, 40)) as u16)
                    .unwrap_or(((cols as u32 * 2) / 3).clamp(10, 32) as u16);
                (cols.min(max_pane), rows)
            }
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            ImageSizeHint::Small => "|small",
            ImageSizeHint::Medium => "|medium",
            ImageSizeHint::Large => "|large",
            ImageSizeHint::Full => "|full",
            ImageSizeHint::Pixels(_, _) => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ImageSizeHint::Small => "Small",
            ImageSizeHint::Medium => "Medium",
            ImageSizeHint::Large => "Large",
            ImageSizeHint::Full => "Full",
            ImageSizeHint::Pixels(_, _) => "Custom",
        }
    }
}

pub fn is_image_path(path: &str) -> bool {
    let clean = path.split('#').next().unwrap_or(path).split('?').next().unwrap_or(path).trim();
    let ext = clean
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
}

/// Split optional `caption|size` metadata (e.g. `Architecture|500`, `small`, `My Photo`).
pub fn split_caption_and_size(raw: Option<&str>) -> (Option<String>, Option<ImageSizeHint>) {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    if let Some(hint) = ImageSizeHint::parse(s) {
        return (None, Some(hint));
    }
    if let Some((left, right)) = s.rsplit_once('|') {
        if let Some(hint) = ImageSizeHint::parse(right) {
            let cap = left.trim();
            let caption = if cap.is_empty() {
                None
            } else {
                Some(cap.to_string())
            };
            return (caption, Some(hint));
        }
    }
    (Some(s.to_string()), None)
}

#[derive(Debug, Clone, PartialEq)]
pub enum DocBlock {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
        raw_text: String,
        line: usize,
    },
    Paragraph {
        spans: Vec<InlineSpan>,
        line: usize,
    },
    Bullet {
        indent: usize,
        ordered_num: Option<usize>,
        spans: Vec<InlineSpan>,
        raw_text: String,
        line: usize,
    },
    Task {
        indent: usize,
        checked: bool,
        spans: Vec<InlineSpan>,
        raw_text: String,
        line: usize,
    },
    Callout {
        kind: String,
        title: String,
        body: Vec<Vec<InlineSpan>>,
        line: usize,
    },
    Blockquote {
        lines: Vec<Vec<InlineSpan>>,
        line: usize,
    },
    Table(ParsedTable),
    CodeBlock {
        lang: String,
        code: String,
        line: usize,
    },
    EmbedBlock {
        link: WikiLink,
        line: usize,
    },
    ImageBlock {
        target: String,
        caption: Option<String>,
        size_hint: Option<ImageSizeHint>,
        line: usize,
    },
    HorizontalRule {
        line: usize,
    },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Highlight(String),
    Code(String),
    WikiLink(WikiLink),
    Image { alt: String, target: String },
    ExternalLink { label: String, url: String },
    Tag(String),
}

impl InlineSpan {
    pub fn rendered_width(&self) -> usize {
        match self {
            InlineSpan::Text(s)
            | InlineSpan::Bold(s)
            | InlineSpan::Italic(s)
            | InlineSpan::Strike(s)
            | InlineSpan::Highlight(s) => UnicodeWidthStr::width(s.as_str()),
            InlineSpan::Code(s) => UnicodeWidthStr::width(s.as_str()) + 2,
            InlineSpan::WikiLink(wl) => UnicodeWidthStr::width(wl.display_text().as_str()) + 2,
            InlineSpan::Image { alt, target } => {
                let lbl = if alt.trim().is_empty() { target } else { alt };
                UnicodeWidthStr::width(lbl.as_str()) + 4
            }
            InlineSpan::ExternalLink { label, .. } => UnicodeWidthStr::width(label.as_str()) + 2,
            InlineSpan::Tag(t) => UnicodeWidthStr::width(t.as_str()) + 1,
        }
    }
}

pub fn rendered_inline_width(text: &str) -> usize {
    parse_inline_spans(text, 0)
        .iter()
        .map(|s| s.rendered_width())
        .sum()
}

pub fn parse_markdown_document(markdown: &str) -> ParsedDocument {
    let (frontmatter, body, body_line_offset) = extract_frontmatter(markdown);
    let lines: Vec<&str> = body.lines().collect();
    let mut blocks = Vec::new();
    let mut headings = Vec::new();
    let mut tasks = Vec::new();

    let mut i = 0usize;
    while i < lines.len() {
        let abs_line = body_line_offset + i;
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            blocks.push(DocBlock::Blank);
            i += 1;
            continue;
        }

        // Fenced code blocks (including ```base, ```csv, ```tsv, ```mindmap)
        let trim_start = line.trim_start();
        if trim_start.starts_with("```") || trim_start.starts_with("~~~") {
            let fence = if trim_start.starts_with("```") { "```" } else { "~~~" };
            let lang = trim_start[3..].trim().to_string();
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                if lines[i].trim_start().starts_with(fence) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            let code = code_lines.join("\n");
            // Automatically render ```csv and ```tsv fenced blocks as rich tables!
            if lang.eq_ignore_ascii_case("csv") {
                if let Some(mut tbl) = parse_delimited_table(&code, ',') {
                    tbl.start_line = abs_line;
                    tbl.end_line = body_line_offset + i.saturating_sub(1);
                    blocks.push(DocBlock::Table(tbl));
                    continue;
                }
            } else if lang.eq_ignore_ascii_case("tsv") {
                if let Some(mut tbl) = parse_delimited_table(&code, '\t') {
                    tbl.start_line = abs_line;
                    tbl.end_line = body_line_offset + i.saturating_sub(1);
                    blocks.push(DocBlock::Table(tbl));
                    continue;
                }
            }
            blocks.push(DocBlock::CodeBlock {
                lang,
                code,
                line: abs_line,
            });
            continue;
        }

        // Tables
        if let Some(mut table) = try_parse_table_at(&lines, i) {
            let consumed_end = table.end_line;
            table.start_line = body_line_offset + table.start_line;
            table.end_line = body_line_offset + table.end_line;
            blocks.push(DocBlock::Table(table));
            i = consumed_end + 1;
            continue;
        }

        // Horizontal rule
        if (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-'))
            || (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '*'))
            || (trimmed.len() >= 3 && trimmed.chars().all(|c| c == '_'))
        {
            blocks.push(DocBlock::HorizontalRule { line: abs_line });
            i += 1;
            continue;
        }

        // Headings (# .. ######)
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count();
            if (1..=6).contains(&level)
                && trimmed.chars().nth(level).is_some_and(|c| c.is_whitespace())
            {
                let heading_text = trimmed[level..].trim().to_string();
                headings.push(HeadingEntry {
                    level: level as u8,
                    text: heading_text.clone(),
                    line: abs_line,
                });
                blocks.push(DocBlock::Heading {
                    level: level as u8,
                    spans: parse_inline_spans(&heading_text, abs_line),
                    raw_text: heading_text,
                    line: abs_line,
                });
                i += 1;
                continue;
            }
        }

        // Standalone embed line `![[Target]]` (images -> ImageBlock with optional caption/size!)
        if trimmed.starts_with("![[") && trimmed.ends_with("]]") && !trimmed[3..trimmed.len() - 2].contains("]]") {
            let inner = &trimmed[3..trimmed.len() - 2];
            if let Some(wl) = parse_wikilink_inner(inner, true, abs_line) {
                if is_image_path(&wl.target) {
                    let (caption, size_hint) = split_caption_and_size(wl.alias.as_deref());
                    blocks.push(DocBlock::ImageBlock {
                        target: wl.target,
                        caption,
                        size_hint,
                        line: abs_line,
                    });
                } else {
                    blocks.push(DocBlock::EmbedBlock {
                        link: wl,
                        line: abs_line,
                    });
                }
                i += 1;
                continue;
            }
        }

        // Standalone standard Markdown image `![caption](path/to/image.png)` or `![caption|400](<path with spaces.png>)`
        if let Some((alt, target)) = parse_standalone_md_image(trimmed) {
            let (caption, size_hint) = split_caption_and_size(if alt.is_empty() { None } else { Some(&alt) });
            blocks.push(DocBlock::ImageBlock {
                target,
                caption,
                size_hint,
                line: abs_line,
            });
            i += 1;
            continue;
        }

        // Callouts & Blockquotes (`> [!NOTE] Title` or `> quote`)
        if trim_start.starts_with('>') {
            let first_quote = trim_start
                .strip_prefix("> ")
                .or_else(|| trim_start.strip_prefix('>'))
                .unwrap_or("")
                .trim();

            if let Some(rest) = first_quote.strip_prefix("[!") {
                if let Some(close_bracket) = rest.find(']') {
                    let kind = rest[..close_bracket].trim().to_uppercase();
                    let after_bracket = rest[close_bracket + 1..]
                        .trim_start_matches(['+', '-'])
                        .trim();
                    let title = if after_bracket.is_empty() {
                        kind.clone()
                    } else {
                        after_bracket.to_string()
                    };
                    let mut body_spans = Vec::new();
                    i += 1;
                    while i < lines.len() && lines[i].trim_start().starts_with('>') {
                        let qline = lines[i]
                            .trim_start()
                            .strip_prefix("> ")
                            .or_else(|| lines[i].trim_start().strip_prefix('>'))
                            .unwrap_or("");
                        body_spans.push(parse_inline_spans(qline, body_line_offset + i));
                        i += 1;
                    }
                    blocks.push(DocBlock::Callout {
                        kind,
                        title,
                        body: body_spans,
                        line: abs_line,
                    });
                    continue;
                }
            }

            let mut quote_lines = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let qline = lines[i]
                    .trim_start()
                    .strip_prefix("> ")
                    .or_else(|| lines[i].trim_start().strip_prefix('>'))
                    .unwrap_or("");
                quote_lines.push(parse_inline_spans(qline, body_line_offset + i));
                i += 1;
            }
            blocks.push(DocBlock::Blockquote {
                lines: quote_lines,
                line: abs_line,
            });
            continue;
        }

        // Task items (`- [ ]` / `- [x]` / `* [x]`) and Bullets (`- ` / `* ` / `+ ` / `1. `)
        let indent = line.chars().take_while(|c| c.is_whitespace()).count();
        if let Some(bullet_rest) = trim_start
            .strip_prefix("- ")
            .or_else(|| trim_start.strip_prefix("* "))
            .or_else(|| trim_start.strip_prefix("+ "))
        {
            if let Some(task_text) = bullet_rest
                .strip_prefix("[ ] ")
                .or_else(|| bullet_rest.strip_prefix("[] "))
            {
                let raw_text = task_text.to_string();
                tasks.push(TaskEntry {
                    checked: false,
                    text: raw_text.clone(),
                    line: abs_line,
                });
                blocks.push(DocBlock::Task {
                    indent,
                    checked: false,
                    spans: parse_inline_spans(&raw_text, abs_line),
                    raw_text,
                    line: abs_line,
                });
                i += 1;
                continue;
            }
            if let Some(task_text) = bullet_rest
                .strip_prefix("[x] ")
                .or_else(|| bullet_rest.strip_prefix("[X] "))
            {
                let raw_text = task_text.to_string();
                tasks.push(TaskEntry {
                    checked: true,
                    text: raw_text.clone(),
                    line: abs_line,
                });
                blocks.push(DocBlock::Task {
                    indent,
                    checked: true,
                    spans: parse_inline_spans(&raw_text, abs_line),
                    raw_text,
                    line: abs_line,
                });
                i += 1;
                continue;
            }

            let raw_text = bullet_rest.to_string();
            blocks.push(DocBlock::Bullet {
                indent,
                ordered_num: None,
                spans: parse_inline_spans(&raw_text, abs_line),
                raw_text,
                line: abs_line,
            });
            i += 1;
            continue;
        }

        // Ordered list `1. item`
        let digits_len = trim_start.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits_len > 0 && trim_start[digits_len..].starts_with(". ") {
            if let Ok(num) = trim_start[..digits_len].parse::<usize>() {
                let raw_text = trim_start[digits_len + 2..].to_string();
                blocks.push(DocBlock::Bullet {
                    indent,
                    ordered_num: Some(num),
                    spans: parse_inline_spans(&raw_text, abs_line),
                    raw_text,
                    line: abs_line,
                });
                i += 1;
                continue;
            }
        }

        // Regular paragraph line
        blocks.push(DocBlock::Paragraph {
            spans: parse_inline_spans(line, abs_line),
            line: abs_line,
        });
        i += 1;
    }

    ParsedDocument {
        frontmatter,
        blocks,
        headings,
        tasks,
    }
}

/// Toggle `- [ ]` <-> `- [x]` on a 0-indexed line of a Markdown file.
pub fn toggle_task_on_line(markdown: &str, target_line: usize) -> Option<String> {
    let has_newline = markdown.ends_with('\n');
    let mut lines: Vec<String> = markdown.lines().map(|s| s.to_string()).collect();
    let line = lines.get_mut(target_line)?;
    if let Some(pos) = line.find("[ ]") {
        line.replace_range(pos..pos + 3, "[x]");
    } else if let Some(pos) = line.find("[x]").or_else(|| line.find("[X]")) {
        line.replace_range(pos..pos + 3, "[ ]");
    } else {
        return None;
    }
    let mut out = lines.join("\n");
    if has_newline {
        out.push('\n');
    }
    Some(out)
}

/// Parse inline Markdown formatting, `[[Wikilinks]]`, `![[Embeds]]`, `[Label](URL)`, `` `code` ``,
/// `**bold**`, `*italic*`, `==highlight==`, `~~strike~~`, and `#tags`.
pub fn parse_inline_spans(text: &str, line_idx: usize) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    let flush_plain = |plain: &mut String, spans: &mut Vec<InlineSpan>| {
        if !plain.is_empty() {
            spans.push(InlineSpan::Text(std::mem::take(plain)));
        }
    };

    while i < chars.len() {
        // Inline code `...`
        if chars[i] == '`' {
            if let Some(end) = find_closing_single(&chars, i + 1, '`') {
                flush_plain(&mut plain, &mut spans);
                let code: String = chars[i + 1..end].iter().collect();
                spans.push(InlineSpan::Code(code));
                i = end + 1;
                continue;
            }
        }

        // Embed `![[...]]` or Wikilink `[[...]]`
        let is_embed = chars[i] == '!'
            && i + 2 < chars.len()
            && chars[i + 1] == '['
            && chars[i + 2] == '[';
        let is_wl = chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '[';
        if is_embed || is_wl {
            let start = if is_embed { i + 3 } else { i + 2 };
            if let Some(end) = find_closing_double(&chars, start, ']', ']') {
                let inner: String = chars[start..end].iter().collect();
                if let Some(wl) = parse_wikilink_inner(&inner, is_embed, line_idx) {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::WikiLink(wl));
                    i = end + 2;
                    continue;
                }
            }
        }

        // Inline standard Markdown image `![alt](target)`
        if chars[i] == '!'
            && i + 1 < chars.len()
            && chars[i + 1] == '['
            && (i + 2 >= chars.len() || chars[i + 2] != '[')
        {
            if let Some(close_br) = find_closing_single(&chars, i + 2, ']') {
                if close_br + 1 < chars.len() && chars[close_br + 1] == '(' {
                    if let Some(close_paren) = find_closing_single(&chars, close_br + 2, ')') {
                        flush_plain(&mut plain, &mut spans);
                        let alt: String = chars[i + 2..close_br].iter().collect();
                        let raw_target: String = chars[close_br + 2..close_paren].iter().collect();
                        let target = clean_md_image_target(&raw_target);
                        spans.push(InlineSpan::Image { alt, target });
                        i = close_paren + 1;
                        continue;
                    }
                }
            }
        }

        // Standard Markdown external link `[label](url)`
        if chars[i] == '[' && (i + 1 >= chars.len() || chars[i + 1] != '[') {
            if let Some(close_br) = find_closing_single(&chars, i + 1, ']') {
                if close_br + 1 < chars.len() && chars[close_br + 1] == '(' {
                    if let Some(close_paren) = find_closing_single(&chars, close_br + 2, ')') {
                        flush_plain(&mut plain, &mut spans);
                        let label: String = chars[i + 1..close_br].iter().collect();
                        let url: String = chars[close_br + 2..close_paren].iter().collect();
                        spans.push(InlineSpan::ExternalLink { label, url });
                        i = close_paren + 1;
                        continue;
                    }
                }
            }
        }

        // Bold `**...**`
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            if let Some(end) = find_closing_double(&chars, i + 2, '*', '*') {
                flush_plain(&mut plain, &mut spans);
                let s: String = chars[i + 2..end].iter().collect();
                spans.push(InlineSpan::Bold(s));
                i = end + 2;
                continue;
            }
        }

        // Highlight `==...==` (Obsidian syntax!)
        if chars[i] == '=' && i + 1 < chars.len() && chars[i + 1] == '=' {
            if let Some(end) = find_closing_double(&chars, i + 2, '=', '=') {
                flush_plain(&mut plain, &mut spans);
                let s: String = chars[i + 2..end].iter().collect();
                spans.push(InlineSpan::Highlight(s));
                i = end + 2;
                continue;
            }
        }

        // Strikethrough `~~...~~`
        if chars[i] == '~' && i + 1 < chars.len() && chars[i + 1] == '~' {
            if let Some(end) = find_closing_double(&chars, i + 2, '~', '~') {
                flush_plain(&mut plain, &mut spans);
                let s: String = chars[i + 2..end].iter().collect();
                spans.push(InlineSpan::Strike(s));
                i = end + 2;
                continue;
            }
        }

        // Italic `*...*`
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] != ' ' {
            if let Some(end) = find_closing_single(&chars, i + 1, '*') {
                flush_plain(&mut plain, &mut spans);
                let s: String = chars[i + 1..end].iter().collect();
                spans.push(InlineSpan::Italic(s));
                i = end + 1;
                continue;
            }
        }

        // Inline `#tag`
        if chars[i] == '#' {
            let prev_ok = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
            if prev_ok && i + 1 < chars.len() && !chars[i + 1].is_whitespace() && chars[i + 1] != '#' {
                let mut j = i + 1;
                while j < chars.len()
                    && (chars[j].is_alphanumeric()
                        || chars[j] == '_'
                        || chars[j] == '-'
                        || chars[j] == '/')
                {
                    j += 1;
                }
                let tag: String = chars[i + 1..j].iter().collect();
                if tag.chars().any(|ch| ch.is_alphabetic()) {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Tag(tag));
                    i = j;
                    continue;
                }
            }
        }

        plain.push(chars[i]);
        i += 1;
    }

    flush_plain(&mut plain, &mut spans);
    spans
}

fn find_closing_single(chars: &[char], start: usize, target: char) -> Option<usize> {
    (start..chars.len()).find(|&idx| chars[idx] == target)
}

fn find_closing_double(chars: &[char], start: usize, c1: char, c2: char) -> Option<usize> {
    let mut idx = start;
    while idx + 1 < chars.len() {
        if chars[idx] == c1 && chars[idx + 1] == c2 {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

fn clean_md_image_target(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('<') {
        if let Some(end) = trimmed.find('>') {
            return trimmed[1..end].trim().to_string();
        }
    }
    // Strip optional Markdown image title: `path.png "Title"` or `path.png 'Title'`
    if let Some((path_part, rest)) = trimmed.split_once(" \"") {
        if rest.ends_with('"') {
            return path_part.trim().to_string();
        }
    }
    if let Some((path_part, rest)) = trimmed.split_once(" '") {
        if rest.ends_with('\'') {
            return path_part.trim().to_string();
        }
    }
    trimmed.to_string()
}

fn parse_standalone_md_image(trimmed: &str) -> Option<(String, String)> {
    if !trimmed.starts_with("![") || trimmed.starts_with("![[") || !trimmed.ends_with(')') {
        return None;
    }
    let close_br = trimmed[2..].find("](")? + 2;
    let alt = trimmed[2..close_br].trim().to_string();
    let raw_inner = &trimmed[close_br + 2..trimmed.len() - 1];
    // Ensure there isn't a second `](` or extra text after the closing `)`
    if raw_inner.contains("](") {
        return None;
    }
    let target = clean_md_image_target(raw_inner);
    if target.is_empty() {
        return None;
    }
    Some((alt, target))
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn parses_obsidian_and_markdown_image_blocks_with_size_and_caption() {
        let md = "![[orbit-badge.png|400]]\n![Orbit Badge|small](Attachments/orbit-badge.png)\n![Simple](<Attachments/my photo.png>)\n";
        let doc = parse_markdown_document(md);
        assert_eq!(doc.blocks.len(), 3);

        assert_eq!(
            doc.blocks[0],
            DocBlock::ImageBlock {
                target: "orbit-badge.png".to_string(),
                caption: None,
                size_hint: Some(ImageSizeHint::Pixels(400, None)),
                line: 0,
            }
        );
        assert_eq!(
            doc.blocks[1],
            DocBlock::ImageBlock {
                target: "Attachments/orbit-badge.png".to_string(),
                caption: Some("Orbit Badge".to_string()),
                size_hint: Some(ImageSizeHint::Small),
                line: 1,
            }
        );
        assert_eq!(
            doc.blocks[2],
            DocBlock::ImageBlock {
                target: "Attachments/my photo.png".to_string(),
                caption: Some("Simple".to_string()),
                size_hint: None,
                line: 2,
            }
        );
    }
}

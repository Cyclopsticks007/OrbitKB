/// Represents an Obsidian `[[Wikilink]]` or `![[Embed]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLink {
    /// Target note name or path (empty if same-note heading link like `[[#Section]]`)
    pub target: String,
    /// Optional `#Heading` or `#^block-id` subpath
    pub subpath: Option<String>,
    /// Optional `|Alias` display text
    pub alias: Option<String>,
    /// True if prefixed with `!` (`![[Embed]]`)
    pub is_embed: bool,
    /// 0-indexed line number in document
    pub line: usize,
}

impl WikiLink {
    pub fn display_text(&self) -> String {
        if let Some(alias) = &self.alias {
            if !alias.is_empty() {
                return alias.clone();
            }
        }
        match (&self.target.is_empty(), &self.subpath) {
            (true, Some(sub)) => format!("#{}", sub),
            (false, Some(sub)) => format!("{} › {}", self.target, sub),
            _ => self.target.clone(),
        }
    }
}

/// Parse the inner text of `[[ ... ]]` into `(target, subpath, alias)`.
pub fn parse_wikilink_inner(inner: &str, is_embed: bool, line: usize) -> Option<WikiLink> {
    let cleaned = inner.replace("\\|", "|");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (target_and_sub, alias) = if let Some(pipe_idx) = trimmed.find('|') {
        (
            trimmed[..pipe_idx].trim(),
            Some(trimmed[pipe_idx + 1..].trim().to_string()),
        )
    } else {
        (trimmed, None)
    };

    let (target, subpath) = if let Some(hash_idx) = target_and_sub.find('#') {
        let t = target_and_sub[..hash_idx].trim().to_string();
        let sub = target_and_sub[hash_idx + 1..].trim().to_string();
        (t, if sub.is_empty() { None } else { Some(sub) })
    } else {
        (target_and_sub.to_string(), None)
    };

    if target.is_empty() && subpath.is_none() {
        return None;
    }

    Some(WikiLink {
        target,
        subpath,
        alias,
        is_embed,
        line,
    })
}

/// Extract all `[[Wikilinks]]` and `![[Embeds]]` from Markdown text (skipping fenced code blocks and inline code).
pub fn extract_wikilinks(markdown: &str) -> Vec<WikiLink> {
    let mut links = Vec::new();
    let mut in_fence = false;

    for (line_idx, raw_line) in markdown.lines().enumerate() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        extract_wikilinks_from_line(raw_line, line_idx, &mut links);
    }
    links
}

pub fn extract_wikilinks_from_line(line: &str, line_idx: usize, out: &mut Vec<WikiLink>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_code = false;

    while i < chars.len() {
        if chars[i] == '`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if in_code {
            i += 1;
            continue;
        }

        let is_embed = chars[i] == '!'
            && i + 2 < chars.len()
            && chars[i + 1] == '['
            && chars[i + 2] == '[';
        let is_plain = chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '[';

        if is_embed || is_plain {
            let start_inner = if is_embed { i + 3 } else { i + 2 };
            let mut j = start_inner;
            let mut found_end = None;
            while j + 1 < chars.len() {
                if chars[j] == ']' && chars[j + 1] == ']' {
                    found_end = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(end_idx) = found_end {
                let inner: String = chars[start_inner..end_idx].iter().collect();
                if let Some(wl) = parse_wikilink_inner(&inner, is_embed, line_idx) {
                    out.push(wl);
                }
                i = end_idx + 2;
                continue;
            }
        }
        i += 1;
    }
}

/// Extract Obsidian `#tags` (including `#nested/subtags`) from Markdown body,
/// ignoring fenced code blocks, inline code, headings, URLs, and hex color codes.
pub fn extract_inline_tags(body: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut in_fence = false;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        let chars: Vec<char> = raw_line.chars().collect();
        let mut i = 0;
        let mut in_code = false;
        let mut wikilink_depth = 0usize;

        while i < chars.len() {
            let c = chars[i];
            if c == '`' {
                in_code = !in_code;
                i += 1;
                continue;
            }
            if !in_code && c == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
                wikilink_depth += 1;
                i += 2;
                continue;
            }
            if !in_code && c == ']' && i + 1 < chars.len() && chars[i + 1] == ']' && wikilink_depth > 0 {
                wikilink_depth -= 1;
                i += 2;
                continue;
            }
            if !in_code && wikilink_depth == 0 && c == '#' {
                let prev_ok = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
                let next_non_hash = i + 1 < chars.len() && chars[i + 1] != '#' && !chars[i + 1].is_whitespace();
                if prev_ok && next_non_hash {
                    let mut j = i + 1;
                    while j < chars.len() {
                        let ch = chars[j];
                        if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '/' {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let tag: String = chars[i + 1..j].iter().collect();
                    // Obsidian tags cannot be purely numeric (e.g. #123) or 6-char hex if standalone?
                    let has_alpha = tag.chars().any(|ch| ch.is_alphabetic());
                    if has_alpha && !tags.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&tag)) {
                        tags.push(tag);
                    }
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
    }
    tags
}

/// Rewrite `[[Old Note]]`, `[[Old Note|Alias]]`, `[[Old Note#Heading]]`, and `![[Old Note]]`
/// across a document when a note is renamed! Returns `(updated_content, replacements_count)`.
pub fn rewrite_wikilinks_on_rename(
    content: &str,
    old_stem: &str,
    old_rel_no_ext: &str,
    new_stem: &str,
) -> (String, usize) {
    let mut out = String::with_capacity(content.len());
    let chars: Vec<char> = content.chars().collect();
    let mut i = 0;
    let mut replacements = 0usize;

    while i < chars.len() {
        if chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
            let mut j = i + 2;
            let mut end_opt = None;
            while j + 1 < chars.len() {
                if chars[j] == ']' && chars[j + 1] == ']' && chars[j] != '\n' {
                    end_opt = Some(j);
                    break;
                }
                if chars[j] == '\n' {
                    break;
                }
                j += 1;
            }
            if let Some(end_idx) = end_opt {
                let inner: String = chars[i + 2..end_idx].iter().collect();
                let escaped_pipe = inner.contains("\\|");
                let normalized = inner.replace("\\|", "|");
                let (left, alias_part) = if let Some(p) = normalized.find('|') {
                    (&normalized[..p], Some(&normalized[p + 1..]))
                } else {
                    (normalized.as_str(), None)
                };
                let (target, sub_part) = if let Some(h) = left.find('#') {
                    (&left[..h], Some(&left[h..]))
                } else {
                    (left, None)
                };
                let target_trimmed = target.trim();
                if target_trimmed.eq_ignore_ascii_case(old_stem)
                    || target_trimmed.eq_ignore_ascii_case(old_rel_no_ext)
                {
                    replacements += 1;
                    out.push_str("[[");
                    out.push_str(new_stem);
                    if let Some(sub) = sub_part {
                        out.push_str(sub);
                    }
                    if let Some(alias) = alias_part {
                        if escaped_pipe {
                            out.push_str("\\|");
                        } else {
                            out.push('|');
                        }
                        out.push_str(alias);
                    }
                    out.push_str("]]");
                    i = end_idx + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    (out, replacements)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_wikilinks_embeds_and_tags() {
        let md = "\
Check [[Orbit Architecture|Orbit]] and [[Cloudflare Tunnel#DNS Setup]].
Embedded diagram: ![[System Architecture.canvas]]
Tags: #second-brain #rust/ratatui and ignore `#not-a-tag` or #12345.
";
        let links = extract_wikilinks(md);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].target, "Orbit Architecture");
        assert_eq!(links[0].alias.as_deref(), Some("Orbit"));
        assert!(!links[0].is_embed);

        assert_eq!(links[1].target, "Cloudflare Tunnel");
        assert_eq!(links[1].subpath.as_deref(), Some("DNS Setup"));

        assert_eq!(links[2].target, "System Architecture.canvas");
        assert!(links[2].is_embed);

        let tags = extract_inline_tags(md);
        assert_eq!(tags, vec!["second-brain", "rust/ratatui"]);
    }

    #[test]
    fn rewrites_wikilinks_on_note_rename() {
        let doc = "See [[Old Plan#Q1|Plan]] and ![[Old Plan]] plus [[Other]].";
        let (updated, count) = rewrite_wikilinks_on_rename(doc, "Old Plan", "Projects/Old Plan", "New Plan");
        assert_eq!(count, 2);
        assert_eq!(updated, "See [[New Plan#Q1|Plan]] and ![[New Plan]] plus [[Other]].");
    }
}

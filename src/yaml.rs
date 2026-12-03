use anyhow::{Result, anyhow};
use std::fmt;

/// Order-preserving YAML value representation tailored for Obsidian YAML frontmatter,
/// `.base` database schemas, and standalone `.yaml`/`.yml` files.
#[derive(Debug, Clone, PartialEq)]
pub enum YamlValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Sequence(Vec<YamlValue>),
    Mapping(Vec<(String, YamlValue)>),
}

impl YamlValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            YamlValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            YamlValue::Bool(b) => Some(*b),
            YamlValue::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" => Some(true),
                "false" | "no" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            YamlValue::Number(n) => Some(*n),
            YamlValue::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }

    pub fn as_sequence(&self) -> Option<&[YamlValue]> {
        match self {
            YamlValue::Sequence(seq) => Some(seq.as_slice()),
            _ => None,
        }
    }

    pub fn as_mapping(&self) -> Option<&[(String, YamlValue)]> {
        match self {
            YamlValue::Mapping(map) => Some(map.as_slice()),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&YamlValue> {
        match self {
            YamlValue::Mapping(entries) => entries
                .iter()
                .find(|(k, _)| k == key || k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn set(&mut self, key: String, value: YamlValue) {
        if let YamlValue::Mapping(entries) = self {
            if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == &key) {
                *existing = value;
            } else {
                entries.push((key, value));
            }
        }
    }

    pub fn remove(&mut self, key: &str) -> bool {
        if let YamlValue::Mapping(entries) = self {
            let before = entries.len();
            entries.retain(|(k, _)| k != key);
            return entries.len() != before;
        }
        false
    }

    pub fn to_display_string(&self) -> String {
        match self {
            YamlValue::Null => String::new(),
            YamlValue::Bool(b) => b.to_string(),
            YamlValue::Number(n) => format_number(*n),
            YamlValue::String(s) => s.clone(),
            YamlValue::Sequence(items) => items
                .iter()
                .map(|v| v.to_display_string())
                .collect::<Vec<_>>()
                .join(", "),
            YamlValue::Mapping(entries) => entries
                .iter()
                .map(|(k, v)| format!("{}: {}", k, v.to_display_string()))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    pub fn to_string_list(&self) -> Vec<String> {
        match self {
            YamlValue::Sequence(seq) => seq
                .iter()
                .map(|v| v.to_display_string())
                .filter(|s| !s.trim().is_empty())
                .collect(),
            YamlValue::String(s) => {
                if s.contains(',') {
                    s.split(',')
                        .map(|p| p.trim().to_string())
                        .filter(|p| !p.is_empty())
                        .collect()
                } else if s.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![s.trim().to_string()]
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn is_empty_value(&self) -> bool {
        match self {
            YamlValue::Null => true,
            YamlValue::String(s) => s.trim().is_empty(),
            YamlValue::Sequence(seq) => seq.is_empty(),
            YamlValue::Mapping(map) => map.is_empty(),
            _ => false,
        }
    }
}

impl fmt::Display for YamlValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_display_string())
    }
}

pub fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{:.6}", n);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Extract YAML frontmatter (`--- ... ---`) from the start of a Markdown document.
/// Returns `(Option<YamlValue>, body_slice, body_start_line_0_indexed)`.
pub fn extract_frontmatter(markdown: &str) -> (Option<YamlValue>, &str, usize) {
    let trimmed_bom = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let mut lines = trimmed_bom.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return (None, markdown, 0);
    };
    if first.trim_end_matches(['\r', '\n']) != "---" {
        return (None, markdown, 0);
    }

    let mut offset = first.len();
    let mut line_count = 1usize;
    let yaml_start = offset;
    for line in lines {
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean == "---" || clean == "..." {
            let yaml_raw = &trimmed_bom[yaml_start..offset];
            let body_offset = offset + line.len();
            line_count += 1;
            let parsed = parse_yaml(yaml_raw).ok();
            return (parsed, &trimmed_bom[body_offset..], line_count);
        }
        offset += line.len();
        line_count += 1;
    }

    (None, markdown, 0)
}

/// Replace or insert YAML frontmatter at the top of a Markdown document.
pub fn replace_frontmatter(markdown: &str, frontmatter: &YamlValue) -> String {
    let (_, body, _) = extract_frontmatter(markdown);
    let serialized = serialize_yaml(frontmatter);
    if serialized.trim().is_empty() {
        return body.to_string();
    }
    let body_clean = body.strip_prefix('\n').unwrap_or(body);
    format!("---\n{}---\n\n{}", serialized, body_clean.trim_start_matches('\n'))
}

#[derive(Debug, Clone)]
struct LineToken {
    indent: usize,
    text: String,
}

/// Parse a YAML document into `YamlValue`.
pub fn parse_yaml(input: &str) -> Result<YamlValue> {
    let raw_lines: Vec<&str> = input.lines().collect();
    let mut tokens = Vec::new();

    let mut i = 0;
    while i < raw_lines.len() {
        let raw = raw_lines[i].trim_end_matches('\r');
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            i += 1;
            continue;
        }
        let indent = raw.chars().take_while(|&c| c == ' ').count();
        let stripped = strip_unquoted_comment(&raw[indent..]);
        if !stripped.trim().is_empty() {
            tokens.push(LineToken {
                indent,
                text: stripped.trim_end().to_string(),
            });
        }
        i += 1;
    }

    if tokens.is_empty() {
        return Ok(YamlValue::Mapping(Vec::new()));
    }

    let mut pos = 0;
    let base_indent = tokens[0].indent;
    parse_block(&tokens, &mut pos, base_indent)
}

fn parse_block(tokens: &[LineToken], pos: &mut usize, min_indent: usize) -> Result<YamlValue> {
    if *pos >= tokens.len() || tokens[*pos].indent < min_indent {
        return Ok(YamlValue::Null);
    }

    let cur_indent = tokens[*pos].indent;
    if is_seq_item(&tokens[*pos].text) {
        parse_sequence(tokens, pos, cur_indent)
    } else {
        parse_mapping(tokens, pos, cur_indent)
    }
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

fn parse_sequence(tokens: &[LineToken], pos: &mut usize, seq_indent: usize) -> Result<YamlValue> {
    let mut items = Vec::new();
    while *pos < tokens.len() {
        let tok = &tokens[*pos];
        if tok.indent < seq_indent || (tok.indent == seq_indent && !is_seq_item(&tok.text)) {
            break;
        }
        if tok.indent > seq_indent {
            // Unexpected extra indent; attach or skip safely
            *pos += 1;
            continue;
        }

        let rest = if tok.text == "-" {
            ""
        } else {
            tok.text[2..].trim()
        };
        *pos += 1;

        if rest.is_empty() {
            if *pos < tokens.len() && tokens[*pos].indent > seq_indent {
                let child = parse_block(tokens, pos, seq_indent + 1)?;
                items.push(child);
            } else {
                items.push(YamlValue::Null);
            }
        } else if let Some((k, v_str)) = split_key_value(rest) {
            // Inline mapping inside sequence item, e.g.:
            // - type: table
            //   name: "My table"
            let item_map_indent = seq_indent + 2;
            let mut entries = Vec::new();
            let first_val = if v_str.is_empty() {
                if *pos < tokens.len() && tokens[*pos].indent > item_map_indent {
                    parse_block(tokens, pos, item_map_indent + 1)?
                } else if *pos < tokens.len()
                    && tokens[*pos].indent == item_map_indent
                    && is_seq_item(&tokens[*pos].text)
                {
                    parse_sequence(tokens, pos, item_map_indent)?
                } else {
                    YamlValue::Null
                }
            } else {
                parse_scalar_or_inline(v_str)?
            };
            entries.push((unquote_key(k), first_val));

            // Consume subsequent sibling keys indented deeper than seq_indent
            while *pos < tokens.len() && tokens[*pos].indent > seq_indent {
                let sub_indent = tokens[*pos].indent;
                if is_seq_item(&tokens[*pos].text) {
                    // Could belong to previous empty key if indent matches
                    if let Some((_, last_v)) = entries.last_mut() {
                        if *last_v == YamlValue::Null {
                            *last_v = parse_sequence(tokens, pos, sub_indent)?;
                            continue;
                        }
                    }
                    break;
                }
                if let Some((sk, sv_str)) = split_key_value(&tokens[*pos].text) {
                    *pos += 1;
                    let sv = if sv_str.is_empty() {
                        if *pos < tokens.len() && tokens[*pos].indent > sub_indent {
                            parse_block(tokens, pos, sub_indent + 1)?
                        } else if *pos < tokens.len()
                            && tokens[*pos].indent == sub_indent
                            && is_seq_item(&tokens[*pos].text)
                        {
                            parse_sequence(tokens, pos, sub_indent)?
                        } else {
                            YamlValue::Null
                        }
                    } else {
                        parse_scalar_or_inline(sv_str)?
                    };
                    entries.push((unquote_key(sk), sv));
                } else {
                    *pos += 1;
                }
            }
            items.push(YamlValue::Mapping(entries));
        } else {
            items.push(parse_scalar_or_inline(rest)?);
        }
    }
    Ok(YamlValue::Sequence(items))
}

fn parse_mapping(tokens: &[LineToken], pos: &mut usize, map_indent: usize) -> Result<YamlValue> {
    let mut entries = Vec::new();
    while *pos < tokens.len() {
        let tok = &tokens[*pos];
        if tok.indent < map_indent {
            break;
        }
        if tok.indent > map_indent {
            *pos += 1;
            continue;
        }
        if is_seq_item(&tok.text) {
            break;
        }

        if let Some((k, v_str)) = split_key_value(&tok.text) {
            *pos += 1;
            let val = if v_str.is_empty() || v_str == "|" || v_str == ">" {
                if *pos < tokens.len() && tokens[*pos].indent > map_indent {
                    if v_str == "|" || v_str == ">" {
                        let mut lines = Vec::new();
                        let block_indent = tokens[*pos].indent;
                        while *pos < tokens.len() && tokens[*pos].indent >= block_indent {
                            lines.push(tokens[*pos].text.clone());
                            *pos += 1;
                        }
                        let sep = if v_str == "|" { "\n" } else { " " };
                        YamlValue::String(lines.join(sep))
                    } else {
                        parse_block(tokens, pos, map_indent + 1)?
                    }
                } else if *pos < tokens.len()
                    && tokens[*pos].indent == map_indent
                    && is_seq_item(&tokens[*pos].text)
                {
                    // YAML allows sequence items at the same indent as the parent mapping key!
                    parse_sequence(tokens, pos, map_indent)?
                } else {
                    YamlValue::Null
                }
            } else {
                parse_scalar_or_inline(v_str)?
            };
            entries.push((unquote_key(k), val));
        } else {
            return Err(anyhow!("Invalid YAML mapping line: {}", tok.text));
        }
    }
    Ok(YamlValue::Mapping(entries))
}

/// Split `key: value` at the first unquoted colon followed by space or end-of-line.
fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut bracket_depth = 0i32;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'\\' if in_double => {
                i += 1;
            }
            b'[' | b'{' if !in_single && !in_double => bracket_depth += 1,
            b']' | b'}' if !in_single && !in_double => bracket_depth -= 1,
            b':' if !in_single && !in_double && bracket_depth == 0 => {
                let next_ok = i + 1 == bytes.len() || bytes[i + 1] == b' ' || bytes[i + 1] == b'\t';
                if next_ok {
                    let key = line[..i].trim();
                    let val = line[i + 1..].trim();
                    if !key.is_empty() {
                        return Some((key, val));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn unquote_key(k: &str) -> String {
    let t = k.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_scalar_or_inline(raw: &str) -> Result<YamlValue> {
    let s = raw.trim();
    if s.is_empty() || s == "null" || s == "~" {
        return Ok(YamlValue::Null);
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = &s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(YamlValue::Sequence(Vec::new()));
        }
        let parts = split_inline_collection(inner);
        let mut items = Vec::new();
        for p in parts {
            items.push(parse_scalar_or_inline(p)?);
        }
        return Ok(YamlValue::Sequence(items));
    }
    if s.starts_with('{') && s.ends_with('}') {
        let inner = &s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(YamlValue::Mapping(Vec::new()));
        }
        let parts = split_inline_collection(inner);
        let mut entries = Vec::new();
        for p in parts {
            if let Some((k, v)) = split_key_value(p) {
                entries.push((unquote_key(k), parse_scalar_or_inline(v)?));
            }
        }
        return Ok(YamlValue::Mapping(entries));
    }
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        let unescaped = s[1..s.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .replace("\\\\", "\\");
        return Ok(YamlValue::String(unescaped));
    }
    if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        let unescaped = s[1..s.len() - 1].replace("''", "'");
        return Ok(YamlValue::String(unescaped));
    }
    match s {
        "true" | "True" | "TRUE" => return Ok(YamlValue::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(YamlValue::Bool(false)),
        _ => {}
    }
    // Avoid parsing dates like 2026-12-01 as numbers; pure numbers only
    if let Ok(n) = s.parse::<f64>() {
        if n.is_finite() && !s.contains(':') {
            return Ok(YamlValue::Number(n));
        }
    }
    Ok(YamlValue::String(s.to_string()))
}

fn split_inline_collection(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0i32;
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'\\' if in_double => i += 1,
            b'[' | b'{' if !in_single && !in_double => depth += 1,
            b']' | b'}' if !in_single && !in_double => depth -= 1,
            b',' if !in_single && !in_double && depth == 0 => {
                parts.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn strip_unquoted_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'\\' if in_double => i += 1,
            b'#' if !in_single && !in_double => {
                if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' {
                    return &line[..i];
                }
            }
            _ => {}
        }
        i += 1;
    }
    line
}

/// Serialize `YamlValue` into clean, human-readable YAML.
pub fn serialize_yaml(val: &YamlValue) -> String {
    let mut out = String::new();
    serialize_into(val, 0, &mut out);
    out
}

fn serialize_into(val: &YamlValue, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match val {
        YamlValue::Mapping(entries) => {
            for (k, v) in entries {
                let key_fmt = if needs_quotes(k) {
                    format!("\"{}\"", k.replace('"', "\\\""))
                } else {
                    k.clone()
                };
                match v {
                    YamlValue::Mapping(sub) if !sub.is_empty() => {
                        out.push_str(&format!("{}{}:\n", pad, key_fmt));
                        serialize_into(v, indent + 2, out);
                    }
                    YamlValue::Sequence(seq) if !seq.is_empty() => {
                        out.push_str(&format!("{}{}:\n", pad, key_fmt));
                        serialize_into(v, indent + 2, out);
                    }
                    _ => {
                        out.push_str(&format!("{}{}: {}\n", pad, key_fmt, format_scalar(v)));
                    }
                }
            }
        }
        YamlValue::Sequence(items) => {
            for item in items {
                match item {
                    YamlValue::Mapping(entries) if !entries.is_empty() => {
                        let (first_k, first_v) = &entries[0];
                        match first_v {
                            YamlValue::Mapping(_) | YamlValue::Sequence(_) => {
                                out.push_str(&format!("{}- {}:\n", pad, first_k));
                                serialize_into(first_v, indent + 4, out);
                            }
                            _ => {
                                out.push_str(&format!(
                                    "{}- {}: {}\n",
                                    pad,
                                    first_k,
                                    format_scalar(first_v)
                                ));
                            }
                        }
                        if entries.len() > 1 {
                            let rest = YamlValue::Mapping(entries[1..].to_vec());
                            serialize_into(&rest, indent + 2, out);
                        }
                    }
                    YamlValue::Sequence(_) => {
                        out.push_str(&format!("{}-\n", pad));
                        serialize_into(item, indent + 2, out);
                    }
                    _ => {
                        out.push_str(&format!("{}- {}\n", pad, format_scalar(item)));
                    }
                }
            }
        }
        _ => {
            out.push_str(&format!("{}{}\n", pad, format_scalar(val)));
        }
    }
}

fn format_scalar(val: &YamlValue) -> String {
    match val {
        YamlValue::Null => "null".to_string(),
        YamlValue::Bool(b) => b.to_string(),
        YamlValue::Number(n) => format_number(*n),
        YamlValue::Sequence(_) => "[]".to_string(),
        YamlValue::Mapping(_) => "{}".to_string(),
        YamlValue::String(s) => {
            if needs_quotes(s) {
                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                s.clone()
            }
        }
    }
}

fn needs_quotes(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let special_starts = ['[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', '-'];
    if s.starts_with(special_starts) || s.starts_with(' ') || s.ends_with(' ') {
        return true;
    }
    s.contains(": ")
        || s.contains(" #")
        || s.contains('\n')
        || s == "true"
        || s == "false"
        || s == "null"
        || s.parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_obsidian_frontmatter_and_roundtrips() {
        let md = "---\ntitle: Orbit Architecture\ntags: [rust, second-brain, tui]\naliases:\n  - Orbit\n  - Second Brain\npriority: 1\npublished: true\nrelated: \"[[Cloudflare Tunnel]]\"\n---\n# Heading\nBody text.\n";
        let (fm, body, line_offset) = extract_frontmatter(md);
        let fm = fm.expect("frontmatter should parse");
        assert_eq!(line_offset, 10);
        assert!(body.starts_with("# Heading"));
        assert_eq!(fm.get("title").and_then(|v| v.as_str()), Some("Orbit Architecture"));
        assert_eq!(
            fm.get("tags").unwrap().to_string_list(),
            vec!["rust", "second-brain", "tui"]
        );
        assert_eq!(
            fm.get("aliases").unwrap().to_string_list(),
            vec!["Orbit", "Second Brain"]
        );
        assert_eq!(fm.get("priority").and_then(|v| v.as_f64()), Some(1.0));
        assert_eq!(fm.get("published").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(
            fm.get("related").and_then(|v| v.as_str()),
            Some("[[Cloudflare Tunnel]]")
        );
    }

    #[test]
    fn parses_obsidian_base_schema() {
        let base_yaml = r#"
filters:
  and:
    - file.hasTag("project")
    - 'status != "archived"'

formulas:
  score: "(impact * 10) / effort"

properties:
  status:
    displayName: "Current Status"

views:
  - type: table
    name: "Active Projects"
    limit: 20
    groupBy:
      property: note.status
      direction: ASC
    order:
      - file.name
      - status
      - formula.score
"#;
        let parsed = parse_yaml(base_yaml).expect("base yaml should parse");
        let views = parsed.get("views").and_then(|v| v.as_sequence()).expect("views seq");
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].get("type").and_then(|v| v.as_str()), Some("table"));
        assert_eq!(
            views[0].get("name").and_then(|v| v.as_str()),
            Some("Active Projects")
        );
        assert_eq!(views[0].get("limit").and_then(|v| v.as_f64()), Some(20.0));
        let gb = views[0].get("groupBy").expect("groupBy");
        assert_eq!(gb.get("property").and_then(|v| v.as_str()), Some("note.status"));
        assert_eq!(gb.get("direction").and_then(|v| v.as_str()), Some("ASC"));
    }
}

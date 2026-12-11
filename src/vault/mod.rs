pub mod editability;
pub mod preview;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Local};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::markdown::wikilinks::{
    WikiLink, extract_inline_tags, extract_wikilinks, extract_wikilinks_from_line,
    rewrite_wikilinks_on_rename,
};
use crate::markdown::{HeadingEntry, parse_markdown_document};
use crate::theme::IconSet;
use crate::yaml::{YamlValue, extract_frontmatter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileKind {
    Markdown,
    Todo,
    Base,
    Canvas,
    Yaml,
    Delimited,
    Image,
    Pdf,
    Archive,
    CodeText,
    Binary,
}

impl FileKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "md" | "markdown" => FileKind::Markdown,
            "todo" => FileKind::Todo,
            "base" => FileKind::Base,
            "canvas" => FileKind::Canvas,
            "yaml" | "yml" => FileKind::Yaml,
            "csv" | "tsv" => FileKind::Delimited,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => FileKind::Image,
            "pdf" => FileKind::Pdf,
            "zip" | "tar" | "gz" | "tgz" | "7z" | "xz" => FileKind::Archive,
            "toml" | "json" | "txt" | "rs" | "py" | "js" | "ts" | "tsx" | "go" | "sh" | "sql"
            | "html" | "css" | "xml" | "lua" | "c" | "cpp" | "h" | "text" | "org" | "rst"
            | "adoc" | "asciidoc" | "mdx" | "tex" | "bib" | "log" | "ini" | "cfg" | "conf"
            | "properties" | "jsx" | "mjs" | "cjs" | "scss" | "less" | "rb" | "java" | "kt"
            | "swift" | "php" | "zsh" | "bash" | "fish" | "ps1" | "bat" => FileKind::CodeText,
            _ => FileKind::Binary,
        }
    }

    pub fn icon(self, icons: &IconSet) -> &'static str {
        match self {
            FileKind::Markdown => icons.note_md,
            FileKind::Todo => icons.todo_file,
            FileKind::Base => icons.base_db,
            FileKind::Canvas => icons.canvas_file,
            FileKind::Yaml | FileKind::Delimited => icons.data_file,
            FileKind::Image => icons.image_file,
            FileKind::Pdf => icons.pdf_file,
            FileKind::Archive => icons.archive_file,
            FileKind::CodeText | FileKind::Binary => icons.other_file,
        }
    }

    pub fn is_editable_text(self) -> bool {
        matches!(
            self,
            FileKind::Markdown
                | FileKind::Todo
                | FileKind::Base
                | FileKind::Canvas
                | FileKind::Yaml
                | FileKind::Delimited
                | FileKind::CodeText
        )
    }
}

#[derive(Debug, Clone)]
pub struct VaultFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub name: String,
    pub stem: String,
    pub ext: String,
    pub folder: String,
    pub kind: FileKind,
    pub size_bytes: u64,
    pub modified: DateTime<Local>,
    pub created: DateTime<Local>,
}

#[derive(Debug, Clone)]
pub struct NoteRecord {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub name: String,
    pub stem: String,
    pub folder: String,
    pub frontmatter: Option<YamlValue>,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub wikilinks: Vec<WikiLink>,
    pub headings: Vec<HeadingEntry>,
    pub word_count: usize,
    pub size_bytes: u64,
    pub modified: DateTime<Local>,
    pub created: DateTime<Local>,
    pub raw_content: String,
}

impl NoteRecord {
    pub fn display_title(&self) -> &str {
        if let Some(fm) = &self.frontmatter {
            if let Some(t) = fm.get("title").and_then(|v| v.as_str()) {
                if !t.trim().is_empty() {
                    return t.trim();
                }
            }
        }
        &self.stem
    }

    pub fn has_tag(&self, query_tag: &str) -> bool {
        let q = query_tag.trim_start_matches('#');
        self.tags.iter().any(|t| {
            t.eq_ignore_ascii_case(q)
                || t.to_ascii_lowercase()
                    .starts_with(&format!("{}/", q.to_ascii_lowercase()))
        })
    }
}

#[derive(Debug, Clone)]
pub struct BacklinkHit {
    pub source_rel_path: String,
    pub source_title: String,
    pub line: usize,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct TreeRow {
    pub rel_path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub is_expanded: bool,
    pub kind: Option<FileKind>,
}

pub struct VaultIndex {
    pub root: PathBuf,
    pub files: Vec<VaultFile>,
    pub notes: BTreeMap<String, NoteRecord>,
    /// Lowercase stem / alias / rel_path_without_ext -> canonical `rel_path`
    pub link_lookup: HashMap<String, String>,
    /// Target `rel_path` -> incoming backlinks
    pub backlinks: HashMap<String, Vec<BacklinkHit>>,
    /// Tag name -> list of note `rel_path`s
    pub tag_index: BTreeMap<String, Vec<String>>,
    /// All non-hidden directory relative paths (including empty folders!)
    pub directories: BTreeSet<String>,
    /// Expanded directory relative paths
    pub expanded_dirs: HashSet<String>,
}

impl VaultIndex {
    pub fn scan(root: &Path) -> Result<Self> {
        let canonical_root = if root.exists() {
            root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
        } else {
            fs::create_dir_all(root)
                .with_context(|| format!("Failed to create vault directory {}", root.display()))?;
            root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
        };

        let mut index = Self {
            root: canonical_root,
            files: Vec::new(),
            notes: BTreeMap::new(),
            link_lookup: HashMap::new(),
            backlinks: HashMap::new(),
            tag_index: BTreeMap::new(),
            directories: BTreeSet::new(),
            expanded_dirs: HashSet::new(),
        };

        index.rescan()?;
        // Expand top-level directories by default for an inviting initial tree!
        let top_dirs: Vec<String> = index
            .all_directories()
            .into_iter()
            .filter(|d| !d.contains('/'))
            .collect();
        for d in top_dirs {
            index.expanded_dirs.insert(d);
        }

        Ok(index)
    }

    pub fn rescan(&mut self) -> Result<()> {
        self.files.clear();
        self.notes.clear();
        self.link_lookup.clear();
        self.backlinks.clear();
        self.tag_index.clear();
        self.directories.clear();

        // Follow symlinked notes & folders like Obsidian does (walkdir skips symlink loops for us).
        for entry in WalkDir::new(&self.root)
            .follow_links(true)
            .into_iter()
            .filter_entry(|e| !should_ignore_entry(e.path(), &self.root))
        {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.file_type().is_dir() {
                if entry.path() != self.root {
                    if let Ok(rel) = entry.path().strip_prefix(&self.root) {
                        let rel_dir = normalize_rel_path(rel);
                        if !rel_dir.is_empty() {
                            self.directories.insert(rel_dir);
                        }
                    }
                }
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }

            let abs_path = entry.path().to_path_buf();
            let Ok(rel) = abs_path.strip_prefix(&self.root) else {
                continue;
            };
            let rel_path = normalize_rel_path(rel);
            let name = abs_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if name.starts_with('.') {
                continue;
            }

            let stem = abs_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&name)
                .to_string();
            let ext = abs_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_string();
            let folder = rel
                .parent()
                .map(normalize_rel_path)
                .unwrap_or_default();
            let kind = FileKind::from_path(&abs_path);

            let meta = fs::metadata(&abs_path).ok();
            let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(DateTime::<Local>::from)
                .unwrap_or_else(Local::now);
            let created = meta
                .as_ref()
                .and_then(|m| m.created().ok())
                .map(DateTime::<Local>::from)
                .unwrap_or(modified);

            self.files.push(VaultFile {
                rel_path: rel_path.clone(),
                abs_path: abs_path.clone(),
                name: name.clone(),
                stem: stem.clone(),
                ext: ext.clone(),
                folder: folder.clone(),
                kind,
                size_bytes,
                modified,
                created,
            });

            // Register every file into `link_lookup` so `[[Projects Tracker.base]]` or `![[logo.png]]` resolves too!
            self.link_lookup
                .entry(rel_path.to_ascii_lowercase())
                .or_insert_with(|| rel_path.clone());
            self.link_lookup
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| rel_path.clone());

            if kind == FileKind::Markdown {
                // Decode UTF-16 / Windows-1252 notes too, so notes from other systems still render.
                if let Ok((raw_content, _)) = read_text_file(&abs_path) {
                    let record = build_note_record(
                        rel_path.clone(),
                        abs_path,
                        name,
                        stem,
                        folder,
                        size_bytes,
                        modified,
                        created,
                        raw_content,
                    );
                    self.notes.insert(rel_path, record);
                }
            }
        }

        self.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        self.rebuild_graph_indices();
        Ok(())
    }

    pub fn rebuild_graph_indices(&mut self) {
        self.link_lookup.clear();
        self.backlinks.clear();
        self.tag_index.clear();

        for f in &self.files {
            self.link_lookup
                .insert(f.rel_path.to_ascii_lowercase(), f.rel_path.clone());
            self.link_lookup
                .entry(f.name.to_ascii_lowercase())
                .or_insert_with(|| f.rel_path.clone());
        }

        // Priority 1: note relative paths without `.md` & stems
        for (rel_path, note) in &self.notes {
            let no_ext = rel_path
                .strip_suffix(".md")
                .or_else(|| rel_path.strip_suffix(".markdown"))
                .unwrap_or(rel_path);
            self.link_lookup
                .insert(no_ext.to_ascii_lowercase(), rel_path.clone());
            self.link_lookup
                .entry(note.stem.to_ascii_lowercase())
                .or_insert_with(|| rel_path.clone());
            for alias in &note.aliases {
                self.link_lookup
                    .entry(alias.trim().to_ascii_lowercase())
                    .or_insert_with(|| rel_path.clone());
            }

            for tag in &note.tags {
                self.tag_index
                    .entry(tag.clone())
                    .or_default()
                    .push(rel_path.clone());
            }
        }

        // Build incoming backlinks across all notes
        let mut backlinks: HashMap<String, Vec<BacklinkHit>> = HashMap::new();
        for (src_rel, note) in &self.notes {
            let lines: Vec<&str> = note.raw_content.lines().collect();
            let mut seen_target_lines: HashSet<(String, usize)> = HashSet::new();
            for wl in &note.wikilinks {
                if wl.target.is_empty() {
                    continue;
                }
                if let Some(target_rel) = self.resolve_link_target(&wl.target) {
                    if &target_rel != src_rel && seen_target_lines.insert((target_rel.clone(), wl.line))
                    {
                        let snippet = lines
                            .get(wl.line)
                            .map(|l| l.trim().to_string())
                            .unwrap_or_default();
                        backlinks.entry(target_rel).or_default().push(BacklinkHit {
                            source_rel_path: src_rel.clone(),
                            source_title: note.display_title().to_string(),
                            line: wl.line,
                            snippet,
                        });
                    }
                }
            }
        }
        self.backlinks = backlinks;
    }

    pub fn resolve_link_target(&self, target: &str) -> Option<String> {
        let cleaned = target.trim().replace('\\', "/");
        if cleaned.is_empty() {
            return None;
        }
        let lower = cleaned.to_ascii_lowercase();
        if let Some(found) = self.link_lookup.get(&lower) {
            return Some(found.clone());
        }
        let no_md = lower.strip_suffix(".md").unwrap_or(&lower);
        self.link_lookup.get(no_md).cloned()
    }

    /// Resolve an image path referenced in a note (supports URL-encoded `%20`, relative `../` paths,
    /// vault-relative paths, or bare filename lookup like `orbit-badge.png`).
    pub fn resolve_image_target(&self, target: &str, note_folder: Option<&str>) -> Option<String> {
        let decoded = percent_encoding::percent_decode_str(target.trim())
            .decode_utf8_lossy()
            .replace('\\', "/");
        let cleaned = decoded.trim().trim_start_matches("./");
        if cleaned.is_empty() || cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            return None;
        }

        // 1. Try relative to current note's folder (resolving `..` safely inside vault)
        if let Some(folder) = note_folder.filter(|f| !f.is_empty()) {
            let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
            let mut escaped = false;
            for seg in cleaned.split('/') {
                match seg {
                    "" | "." => {}
                    ".." => {
                        if parts.pop().is_none() {
                            escaped = true;
                            break;
                        }
                    }
                    other => parts.push(other),
                }
            }
            if !escaped && !parts.is_empty() {
                let candidate = parts.join("/");
                if let Some(found) = self.resolve_link_target(&candidate) {
                    return Some(found);
                }
            }
        }

        // 2. Try vault-root relative path or bare filename lookup
        let stripped = cleaned.trim_start_matches('/');
        if let Some(found) = self.resolve_link_target(stripped) {
            return Some(found);
        }

        // 3. Try filename stem/name fallback if path had leading `../` segments
        if let Some((_, fname)) = stripped.rsplit_once('/') {
            if let Some(found) = self.resolve_link_target(fname) {
                return Some(found);
            }
        }

        None
    }

    /// Find notes that mention `stem` or one of its `aliases` in plain text without `[[...]]`.
    pub fn unlinked_mentions(&self, target_rel: &str) -> Vec<BacklinkHit> {
        let Some(target_note) = self.notes.get(target_rel) else {
            return Vec::new();
        };
        let mut terms = vec![target_note.stem.to_ascii_lowercase()];
        for a in &target_note.aliases {
            if a.len() >= 3 {
                terms.push(a.to_ascii_lowercase());
            }
        }
        terms.retain(|t| t.len() >= 3);
        if terms.is_empty() {
            return Vec::new();
        }

        let linked_sources: HashSet<&str> = self
            .backlinks
            .get(target_rel)
            .map(|v| v.iter().map(|b| b.source_rel_path.as_str()).collect())
            .unwrap_or_default();

        let mut hits = Vec::new();
        for (src_rel, note) in &self.notes {
            if src_rel == target_rel || linked_sources.contains(src_rel.as_str()) {
                continue;
            }
            for (line_idx, line) in note.raw_content.lines().enumerate() {
                let lower_line = line.to_ascii_lowercase();
                if terms.iter().any(|t| lower_line.contains(t)) {
                    hits.push(BacklinkHit {
                        source_rel_path: src_rel.clone(),
                        source_title: note.display_title().to_string(),
                        line: line_idx,
                        snippet: line.trim().to_string(),
                    });
                    break;
                }
            }
        }
        hits
    }

    pub fn all_directories(&self) -> BTreeSet<String> {
        let mut dirs = BTreeSet::new();
        for d in &self.directories {
            let mut accum = String::new();
            for p in d.split('/') {
                if !accum.is_empty() {
                    accum.push('/');
                }
                accum.push_str(p);
                dirs.insert(accum.clone());
            }
        }
        for f in &self.files {
            if !f.folder.is_empty() {
                let parts: Vec<&str> = f.folder.split('/').collect();
                let mut accum = String::new();
                for p in parts {
                    if !accum.is_empty() {
                        accum.push('/');
                    }
                    accum.push_str(p);
                    dirs.insert(accum.clone());
                }
            }
        }
        dirs
    }

    /// Build visible hierarchical tree rows honoring `expanded_dirs` and an optional filter string.
    pub fn build_tree_rows(&self, filter: &str) -> Vec<TreeRow> {
        let q = filter.trim().to_ascii_lowercase();
        if !q.is_empty() {
            return self
                .files
                .iter()
                .filter(|f| f.rel_path.to_ascii_lowercase().contains(&q))
                .map(|f| TreeRow {
                    rel_path: f.rel_path.clone(),
                    name: f.rel_path.clone(),
                    depth: 0,
                    is_dir: false,
                    is_expanded: false,
                    kind: Some(f.kind),
                })
                .collect();
        }

        let dirs = self.all_directories();
        let mut children_dirs: HashMap<String, Vec<String>> = HashMap::new();
        for d in &dirs {
            let parent = d
                .rsplit_once('/')
                .map(|(p, _)| p.to_string())
                .unwrap_or_default();
            children_dirs.entry(parent).or_default().push(d.clone());
        }

        let mut children_files: HashMap<String, Vec<&VaultFile>> = HashMap::new();
        for f in &self.files {
            children_files
                .entry(f.folder.clone())
                .or_default()
                .push(f);
        }

        let mut rows = Vec::new();
        self.emit_tree_level("", 0, &children_dirs, &children_files, &mut rows);
        rows
    }

    fn emit_tree_level(
        &self,
        folder: &str,
        depth: usize,
        children_dirs: &HashMap<String, Vec<String>>,
        children_files: &HashMap<String, Vec<&VaultFile>>,
        out: &mut Vec<TreeRow>,
    ) {
        if let Some(subdirs) = children_dirs.get(folder) {
            let mut sorted = subdirs.clone();
            sorted.sort_by_key(|s| s.to_ascii_lowercase());
            for dir_path in sorted {
                let name = dir_path
                    .rsplit_once('/')
                    .map(|(_, n)| n)
                    .unwrap_or(&dir_path)
                    .to_string();
                let is_expanded = self.expanded_dirs.contains(&dir_path);
                out.push(TreeRow {
                    rel_path: dir_path.clone(),
                    name,
                    depth,
                    is_dir: true,
                    is_expanded,
                    kind: None,
                });
                if is_expanded {
                    self.emit_tree_level(&dir_path, depth + 1, children_dirs, children_files, out);
                }
            }
        }

        if let Some(files) = children_files.get(folder) {
            let mut sorted = files.clone();
            sorted.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
            for f in sorted {
                out.push(TreeRow {
                    rel_path: f.rel_path.clone(),
                    name: f.name.clone(),
                    depth,
                    is_dir: false,
                    is_expanded: false,
                    kind: Some(f.kind),
                });
            }
        }
    }

    pub fn toggle_dir(&mut self, dir_rel: &str) {
        if !self.expanded_dirs.remove(dir_rel) {
            self.expanded_dirs.insert(dir_rel.to_string());
        }
    }

    pub fn image_files(&self) -> Vec<&VaultFile> {
        self.files
            .iter()
            .filter(|f| f.kind == FileKind::Image)
            .collect()
    }

    pub fn todo_files(&self) -> Vec<&VaultFile> {
        self.files
            .iter()
            .filter(|f| f.kind == FileKind::Todo)
            .collect()
    }

    pub fn base_files(&self) -> Vec<&VaultFile> {
        self.files
            .iter()
            .filter(|f| f.kind == FileKind::Base)
            .collect()
    }

    pub fn canvas_files(&self) -> Vec<&VaultFile> {
        self.files
            .iter()
            .filter(|f| f.kind == FileKind::Canvas)
            .collect()
    }

    pub fn create_file(&mut self, rel_path: &str, content: &str) -> Result<String> {
        let clean_rel = sanitize_rel_path(rel_path)?;
        let abs = self.root.join(&clean_rel);
        if abs.exists() {
            return Err(anyhow!("File already exists: {}", clean_rel));
        }
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&abs, content)?;
        if let Some((parent_dir, _)) = clean_rel.rsplit_once('/') {
            let mut accum = String::new();
            for p in parent_dir.split('/') {
                if !accum.is_empty() {
                    accum.push('/');
                }
                accum.push_str(p);
                self.expanded_dirs.insert(accum.clone());
            }
        }
        self.rescan()?;
        Ok(clean_rel)
    }

    pub fn create_dir(&mut self, rel_dir: &str) -> Result<String> {
        let clean_rel = sanitize_rel_path(rel_dir)?;
        let abs = self.root.join(&clean_rel);
        fs::create_dir_all(&abs)?;
        let mut accum = String::new();
        for p in clean_rel.split('/') {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(p);
            self.expanded_dirs.insert(accum.clone());
        }
        self.rescan()?;
        Ok(clean_rel)
    }

    pub fn open_or_create_daily_note(&mut self, daily_folder: &str) -> Result<String> {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let folder = daily_folder.trim_matches('/');
        let rel = if folder.is_empty() {
            format!("{}.md", today)
        } else {
            format!("{}/{}.md", folder, today)
        };
        let abs = self.root.join(&rel);
        if !abs.exists() {
            let template = format!(
                "---\ntitle: \"Daily Note — {today}\"\ndate: {today}\ntags:\n  - daily\n---\n\n# {today}\n\n## Focus\n- [ ] \n\n## Notes\n\n"
            );
            return self.create_file(&rel, &template);
        }
        Ok(rel)
    }

    pub fn save_text_file(&mut self, rel_path: &str, content: &str) -> Result<()> {
        // Existing files are written back to their real on-disk path. Re-sanitizing would trim
        // names such as " Inbox/Note.md" and silently write a second copy somewhere else.
        let abs = match self.files.iter().find(|f| f.rel_path == rel_path) {
            Some(existing) => existing.abs_path.clone(),
            None => self.root.join(sanitize_rel_path(rel_path)?),
        };
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| anyhow!("Couldn't save '{}': {}", rel_path, describe_io_error(&e)))?;
        }
        fs::write(&abs, content)
            .map_err(|e| anyhow!("Couldn't save '{}': {}", rel_path, describe_io_error(&e)))?;
        self.rescan()?;
        Ok(())
    }

    pub fn save_binary_file(&mut self, rel_path: &str, bytes: &[u8]) -> Result<String> {
        let clean_rel = sanitize_rel_path(rel_path)?;
        let abs = self.root.join(&clean_rel);
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&abs, bytes)?;
        self.rescan()?;
        Ok(clean_rel)
    }

    /// Rename a file and, if it is a `.md` note, automatically refactor `[[Wikilinks]]` across the entire vault!
    pub fn rename_file(&mut self, old_rel: &str, new_rel_input: &str) -> Result<(String, usize)> {
        let old_clean = sanitize_rel_path(old_rel)?;
        let mut new_clean = sanitize_rel_path(new_rel_input)?;
        if old_clean.ends_with(".md") && !new_clean.contains('.') {
            new_clean.push_str(".md");
        }
        // If user entered just a new filename without folder, keep it in same folder unless `/` provided
        if !new_rel_input.contains('/') {
            if let Some((folder, _)) = old_clean.rsplit_once('/') {
                new_clean = format!("{}/{}", folder, new_clean);
            }
        }

        let old_abs = self.root.join(&old_clean);
        let new_abs = self.root.join(&new_clean);
        if !old_abs.exists() {
            return Err(anyhow!("Source does not exist: {}", old_clean));
        }
        if new_abs.exists() {
            return Err(anyhow!("Destination already exists: {}", new_clean));
        }
        if let Some(parent) = new_abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&old_abs, &new_abs)?;

        let mut updated_links = 0usize;
        if old_clean.ends_with(".md") && new_clean.ends_with(".md") {
            let old_stem = Path::new(&old_clean)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let old_no_ext = old_clean.strip_suffix(".md").unwrap_or(&old_clean);
            let new_stem = Path::new(&new_clean)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");

            for (note_rel, note) in &self.notes {
                if note_rel == &old_clean {
                    continue;
                }
                let (rewritten, count) = rewrite_wikilinks_on_rename(
                    &note.raw_content,
                    old_stem,
                    old_no_ext,
                    new_stem,
                );
                if count > 0 {
                    let target_abs = self.root.join(note_rel);
                    let _ = fs::write(target_abs, rewritten);
                    updated_links += count;
                }
            }
        }

        self.rescan()?;
        Ok((new_clean, updated_links))
    }

    /// Move a file safely into `<vault>/.orbit-kb/trash/` instead of permanently deleting it.
    pub fn trash_file(&mut self, rel_path: &str) -> Result<PathBuf> {
        let clean = sanitize_rel_path(rel_path)?;
        let abs = self.root.join(&clean);
        if !abs.exists() {
            return Err(anyhow!("File not found: {}", clean));
        }
        let trash_dir = self.root.join(".orbit-kb").join("trash");
        fs::create_dir_all(&trash_dir)?;
        let ts = Local::now().format("%Y%m%d_%H%M%S");
        let flat_name = clean.replace('/', "__");
        let dest = trash_dir.join(format!("{}_{}", ts, flat_name));
        fs::rename(&abs, &dest)?;
        self.rescan()?;
        Ok(dest)
    }
}

fn build_note_record(
    rel_path: String,
    abs_path: PathBuf,
    name: String,
    stem: String,
    folder: String,
    size_bytes: u64,
    modified: DateTime<Local>,
    created: DateTime<Local>,
    raw_content: String,
) -> NoteRecord {
    let (frontmatter, body, body_line_offset) = extract_frontmatter(&raw_content);
    let parsed_doc = parse_markdown_document(&raw_content);

    let mut tags: Vec<String> = Vec::new();
    let mut aliases: Vec<String> = Vec::new();
    let mut wikilinks = extract_wikilinks(body);
    for wl in &mut wikilinks {
        wl.line += body_line_offset;
    }

    if let Some(fm) = &frontmatter {
        if let Some(fm_tags) = fm.get("tags").or_else(|| fm.get("tag")) {
            for t in fm_tags.to_string_list() {
                let clean = t.trim_start_matches('#').trim().to_string();
                if !clean.is_empty() && !tags.iter().any(|e| e.eq_ignore_ascii_case(&clean)) {
                    tags.push(clean);
                }
            }
        }
        if let Some(fm_aliases) = fm.get("aliases").or_else(|| fm.get("alias")) {
            for a in fm_aliases.to_string_list() {
                let clean = a.trim().to_string();
                if !clean.is_empty() {
                    aliases.push(clean);
                }
            }
        }
        // Also extract `[[Wikilinks]]` stored inside YAML frontmatter properties!
        if let Some(entries) = fm.as_mapping() {
            for (_, val) in entries {
                let text = val.to_display_string();
                extract_wikilinks_from_line(&text, 0, &mut wikilinks);
            }
        }
    }

    for inline_tag in extract_inline_tags(body) {
        if !tags.iter().any(|e| e.eq_ignore_ascii_case(&inline_tag)) {
            tags.push(inline_tag);
        }
    }

    let word_count = body.split_whitespace().count();

    NoteRecord {
        rel_path,
        abs_path,
        name,
        stem,
        folder,
        frontmatter,
        tags,
        aliases,
        wikilinks,
        headings: parsed_doc.headings,
        word_count,
        size_bytes,
        modified,
        created,
        raw_content,
    }
}

fn should_ignore_entry(path: &Path, root: &Path) -> bool {
    if path == root {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    matches!(
        name,
        ".git" | ".orbit-kb" | ".obsidian" | ".trash" | ".DS_Store" | "node_modules" | "target"
    )
}

fn normalize_rel_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn sanitize_rel_path(input: &str) -> Result<String> {
    let normalized = input.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return Err(anyhow!("Path cannot be empty"));
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(anyhow!("Invalid path segment in '{}'", input));
        }
    }
    Ok(trimmed.to_string())
}

/// Character encoding a text file was read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// Legacy single-byte Windows / Latin-1 text (e.g. notes saved by older Windows apps).
    Windows1252,
}

impl TextEncoding {
    pub fn label(self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::Utf16Le => "UTF-16 LE",
            TextEncoding::Utf16Be => "UTF-16 BE",
            TextEncoding::Windows1252 => "Windows-1252",
        }
    }
}

/// Read a text file for viewing or editing. UTF-8 is used when valid; UTF-16 files with a BOM
/// (Windows Notepad "Unicode") and legacy Windows-1252 / Latin-1 files are decoded instead of
/// failing, so notes copied from other systems can still be opened. Saving writes UTF-8.
pub fn read_text_file(path: &Path) -> std::io::Result<(String, TextEncoding)> {
    Ok(decode_text(fs::read(path)?))
}

pub fn decode_text(bytes: Vec<u8>) -> (String, TextEncoding) {
    if let [0xFF, 0xFE, rest @ ..] = bytes.as_slice() {
        return (decode_utf16(rest, u16::from_le_bytes), TextEncoding::Utf16Le);
    }
    if let [0xFE, 0xFF, rest @ ..] = bytes.as_slice() {
        return (decode_utf16(rest, u16::from_be_bytes), TextEncoding::Utf16Be);
    }
    match String::from_utf8(bytes) {
        Ok(text) => (text, TextEncoding::Utf8),
        Err(err) => {
            let text = err.as_bytes().iter().map(|&b| windows_1252_char(b)).collect();
            (text, TextEncoding::Windows1252)
        }
    }
}

/// Cheap check used for files with unknown extensions: no NUL bytes in the first 8 KiB and
/// either valid UTF-8 or a UTF-16 byte-order mark.
pub fn looks_like_text_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::with_capacity(8192);
    if file.take(8192).read_to_end(&mut head).is_err() {
        return false;
    }
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(&head) {
        Ok(_) => true,
        // Only the 8 KiB cut may split a multi-byte character at the very end.
        Err(e) => e.error_len().is_none(),
    }
}

/// Human-readable explanation of an I/O error, with a hint for permission problems.
pub fn describe_io_error(err: &std::io::Error) -> String {
    // EPERM ("Operation not permitted") on macOS: a locked file, or the system's privacy
    // protection blocking the terminal from Documents / Desktop / iCloud Drive / network volumes.
    if cfg!(target_os = "macos") && err.raw_os_error() == Some(1) {
        return format!(
            "{} — the file is locked (Finder › Get Info › Locked) or macOS is blocking your terminal app from this folder (System Settings › Privacy & Security › Files and Folders / Full Disk Access).",
            err
        );
    }
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => format!(
            "{} — the file or its folder is read-only, locked, or owned by another user. Make it writable and try again.",
            err
        ),
        std::io::ErrorKind::NotFound => format!(
            "{} — it may have been moved or deleted outside Orbit KB. Press [R] in 1 Vault to rescan.",
            err
        ),
        _ => err.to_string(),
    }
}

fn decode_utf16(bytes: &[u8], to_u16: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| to_u16([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn windows_1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[(byte - 0x80) as usize],
        _ => byte as char,
    }
}

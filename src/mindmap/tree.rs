use std::collections::HashSet;

use unicode_width::UnicodeWidthStr;

use crate::markdown::{DocBlock, parse_markdown_document};
use crate::mindmap::{MindMapLayout, MindStyle};

/// Cap on direct bullet/task children per node so huge lists stay readable.
const MAX_LIST_CHILDREN: usize = 24;

#[derive(Debug, Clone)]
pub struct MindTreeNode {
    pub id: usize,
    /// Full, un-truncated label with inline markup removed (layout wraps it).
    pub label: String,
    pub kind: MindNodeKind,
    /// 0-based line of this node in the note.
    pub source_line: usize,
    /// Leading whitespace width for bullets/tasks (0 for headings).
    pub indent: usize,
    /// Last line occupied by this node's subtree (headings: last line of their section).
    pub last_line: usize,
    /// Exclusive end of the section: next heading of the same or higher level (headings only;
    /// for other nodes `last_line + 1`).
    pub end_line: usize,
    /// Completed / total tasks anywhere inside this node's section.
    pub tasks_done: usize,
    pub tasks_total: usize,
    /// False when the tree came from a ```mindmap block, whose lines can't be edited in place.
    pub editable: bool,
    pub children: Vec<MindTreeNode>,
}

impl MindTreeNode {
    pub fn total_descendants(&self) -> usize {
        self.children
            .iter()
            .map(|c| 1 + c.total_descendants())
            .sum()
    }

    pub fn collect_branch_ids(&self, out: &mut Vec<usize>) {
        if !self.children.is_empty() && self.id != 0 {
            out.push(self.id);
        }
        for c in &self.children {
            c.collect_branch_ids(out);
        }
    }

    /// Find the subtree rooted at `id` (used by Focus mode).
    pub fn find(&self, id: usize) -> Option<&MindTreeNode> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }

    /// Nodes from this node down to `id` (inclusive), or `None` if `id` isn't in the subtree.
    pub fn path_to(&self, id: usize) -> Option<Vec<&MindTreeNode>> {
        if self.id == id {
            return Some(vec![self]);
        }
        self.children.iter().find_map(|c| {
            c.path_to(id).map(|mut p| {
                p.insert(0, self);
                p
            })
        })
    }

    /// Id of the node that starts at `line`, if it is in the tree.
    pub fn id_at_line(&self, line: usize) -> Option<usize> {
        if self.source_line == line && self.kind != MindNodeKind::Root {
            return Some(self.id);
        }
        self.children.iter().find_map(|c| c.id_at_line(line))
    }

    fn first_child_heading_level(&self) -> Option<u8> {
        self.children.iter().find_map(|c| match c.kind {
            MindNodeKind::Heading(l) => Some(l),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindNodeKind {
    Root,
    Heading(u8),
    Bullet,
    Task(bool),
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindSide {
    Center,
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub struct PositionedMindNode {
    pub id: usize,
    pub parent_id: Option<usize>,
    pub children_ids: Vec<usize>,
    pub label: String,
    /// Label wrapped to the node's width (one entry per rendered row of text).
    pub lines: Vec<String>,
    pub kind: MindNodeKind,
    pub depth: usize,
    pub branch_idx: usize,
    pub side: MindSide,
    pub source_line: usize,
    pub indent: usize,
    pub last_line: usize,
    pub end_line: usize,
    pub tasks_done: usize,
    pub tasks_total: usize,
    pub editable: bool,
    /// Heading level of the first heading child, if any (decides what "add child" inserts).
    pub first_child_heading: Option<u8>,
    pub has_children: bool,
    pub hidden_descendants: usize,
    pub is_collapsed: bool,
    /// Connectors attach to the first text row (outline-style text) instead of the middle.
    pub anchor_top: bool,
    /// Virtual coordinates in terminal cell units (shifted to >= 0 by layout).
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

impl PositionedMindNode {
    /// Row (in virtual coordinates) where connectors attach to this node.
    pub fn anchor_y(&self) -> i32 {
        if self.anchor_top {
            self.y
        } else {
            self.y + (self.height.saturating_sub(1) / 2) as i32
        }
    }

    /// Short status badge shown after the label: fold count and/or task progress.
    pub fn badge(&self) -> String {
        let mut parts = Vec::new();
        if self.is_collapsed && self.hidden_descendants > 0 {
            parts.push(format!("⊕{}", self.hidden_descendants));
        }
        if self.tasks_total > 0 && !matches!(self.kind, MindNodeKind::Task(_)) {
            parts.push(format!("☑{}/{}", self.tasks_done, self.tasks_total));
        }
        parts.join(" ")
    }
}

/// Build a hierarchical Mind Map tree from a Markdown note.
/// Supports explicit ```mindmap indented blocks AND automatic `# / ## / ###` headings with
/// nested bullet/task outlines underneath them.
pub fn build_note_mind_tree(
    title: &str,
    markdown: &str,
    include_bullets_and_links: bool,
) -> MindTreeNode {
    let doc = parse_markdown_document(markdown);
    let total_lines = markdown.lines().count();
    let mut next_id = 1usize;

    // If the note contains an explicit ```mindmap block, parse that indentation tree
    for block in &doc.blocks {
        if let DocBlock::CodeBlock { lang, code, line } = block {
            if lang.eq_ignore_ascii_case("mindmap") {
                if let Some(tree) = parse_indented_mindmap(code, *line, &mut next_id) {
                    return tree;
                }
            }
        }
    }

    let mut root = new_node(0, clean_inline_markup(title), MindNodeKind::Root, 0, 0);
    root.end_line = total_lines;

    // Stack of `(heading_level, path_of_child_indices)`
    let mut stack: Vec<(u8, Vec<usize>)> = vec![(0, Vec::new())];
    // Nested list stack under the current heading: `(indent, path)`
    let mut list_stack: Vec<(usize, Vec<usize>)> = Vec::new();
    // `(level, path)` of every heading, in document order, to compute section ends.
    let mut headings: Vec<(u8, usize, Vec<usize>)> = Vec::new();

    for block in &doc.blocks {
        match block {
            DocBlock::Heading {
                level,
                raw_text,
                line,
                ..
            } => {
                list_stack.clear();
                if *level == 1
                    && root.children.is_empty()
                    && raw_text.trim().eq_ignore_ascii_case(title.trim())
                {
                    root.source_line = *line;
                    continue;
                }

                while stack.len() > 1 && stack.last().unwrap().0 >= *level {
                    stack.pop();
                }

                let parent_path = stack.last().unwrap().1.clone();
                let parent = get_node_mut(&mut root, &parent_path);
                let child_idx = parent.children.len();
                parent.children.push(new_node(
                    next_id,
                    clean_inline_markup(raw_text),
                    MindNodeKind::Heading(*level),
                    *line,
                    0,
                ));
                next_id += 1;

                let mut new_path = parent_path;
                new_path.push(child_idx);
                headings.push((*level, *line, new_path.clone()));
                stack.push((*level, new_path));
            }
            DocBlock::Task {
                indent,
                checked,
                raw_text,
                line,
                ..
            } => {
                // Count task progress on every enclosing heading, even when bullets are hidden.
                for (_, path) in &stack {
                    let node = get_node_mut(&mut root, path);
                    node.tasks_total += 1;
                    if *checked {
                        node.tasks_done += 1;
                    }
                }
                if include_bullets_and_links {
                    push_list_item(
                        &mut root,
                        &stack,
                        &mut list_stack,
                        &mut next_id,
                        *indent,
                        clean_inline_markup(raw_text),
                        MindNodeKind::Task(*checked),
                        *line,
                    );
                }
            }
            DocBlock::Bullet {
                indent,
                raw_text,
                line,
                ..
            } if include_bullets_and_links => {
                push_list_item(
                    &mut root,
                    &stack,
                    &mut list_stack,
                    &mut next_id,
                    *indent,
                    clean_inline_markup(raw_text),
                    MindNodeKind::Bullet,
                    *line,
                );
            }
            _ => {}
        }
    }

    // Section ends: a heading's section runs until the next heading of the same or higher level.
    for (i, (level, _, path)) in headings.iter().enumerate() {
        let end = headings[i + 1..]
            .iter()
            .find(|(l, _, _)| l <= level)
            .map(|(_, line, _)| *line)
            .unwrap_or(total_lines);
        get_node_mut(&mut root, path).end_line = end;
    }
    finalize_ranges(&mut root, markdown);
    root
}

#[allow(clippy::too_many_arguments)]
fn push_list_item(
    root: &mut MindTreeNode,
    heading_stack: &[(u8, Vec<usize>)],
    list_stack: &mut Vec<(usize, Vec<usize>)>,
    next_id: &mut usize,
    indent: usize,
    label: String,
    kind: MindNodeKind,
    line: usize,
) {
    while list_stack.last().is_some_and(|(i, _)| *i >= indent) {
        list_stack.pop();
    }
    let parent_path = list_stack
        .last()
        .map(|(_, p)| p.clone())
        .unwrap_or_else(|| heading_stack.last().unwrap().1.clone());
    let parent = get_node_mut(root, &parent_path);
    if parent.children.len() >= MAX_LIST_CHILDREN {
        return;
    }
    let child_idx = parent.children.len();
    parent
        .children
        .push(new_node(*next_id, label, kind, line, indent));
    *next_id += 1;
    let mut path = parent_path;
    path.push(child_idx);
    list_stack.push((indent, path));
}

fn new_node(
    id: usize,
    label: String,
    kind: MindNodeKind,
    line: usize,
    indent: usize,
) -> MindTreeNode {
    MindTreeNode {
        id,
        label,
        kind,
        source_line: line,
        indent,
        last_line: line,
        end_line: line + 1,
        tasks_done: 0,
        tasks_total: 0,
        editable: true,
        children: Vec::new(),
    }
}

/// Fill `last_line` bottom-up; for headings it is the last non-blank line of their section.
fn finalize_ranges(node: &mut MindTreeNode, markdown: &str) {
    for c in &mut node.children {
        finalize_ranges(c, markdown);
    }
    match node.kind {
        MindNodeKind::Root | MindNodeKind::Heading(_) => {
            let lines: Vec<&str> = markdown.lines().collect();
            let mut last = node.source_line;
            for idx in (node.source_line..node.end_line.min(lines.len())).rev() {
                if !lines[idx].trim().is_empty() {
                    last = idx;
                    break;
                }
            }
            node.last_line = last.max(node.source_line);
        }
        _ => {
            let child_last = node.children.iter().map(|c| c.last_line).max();
            node.last_line = child_last.unwrap_or(node.source_line).max(node.source_line);
            node.end_line = node.last_line + 1;
        }
    }
}

fn parse_indented_mindmap(
    code: &str,
    base_line: usize,
    next_id: &mut usize,
) -> Option<MindTreeNode> {
    let mut items: Vec<(usize, String, usize)> = Vec::new();
    for (idx, raw) in code.lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("mindmap") {
            continue;
        }
        let indent = raw.chars().take_while(|c| c.is_whitespace()).count();
        let cleaned = t
            .trim_start_matches("root((")
            .trim_end_matches("))")
            .trim_start_matches(['-', '*', '+'])
            .trim()
            .to_string();
        items.push((indent, cleaned, base_line + idx + 1));
    }
    let (root_indent, root_label, root_line) = items.first()?.clone();
    let mut root = new_node(0, root_label, MindNodeKind::Root, root_line, 0);
    root.editable = false;

    let mut stack: Vec<(usize, Vec<usize>)> = vec![(root_indent, Vec::new())];
    for (indent, label, line) in items.into_iter().skip(1) {
        while stack.len() > 1 && stack.last().unwrap().0 >= indent {
            stack.pop();
        }
        let parent_path = stack.last().unwrap().1.clone();
        let depth = parent_path.len() as u8 + 1;
        let parent = get_node_mut(&mut root, &parent_path);
        let child_idx = parent.children.len();
        let mut node = new_node(
            *next_id,
            label,
            MindNodeKind::Heading(depth.min(4)),
            line,
            0,
        );
        node.editable = false;
        parent.children.push(node);
        *next_id += 1;
        let mut new_path = parent_path;
        new_path.push(child_idx);
        stack.push((indent, new_path));
    }
    Some(root)
}

fn get_node_mut<'a>(root: &'a mut MindTreeNode, path: &[usize]) -> &'a mut MindTreeNode {
    let mut cur = root;
    for &idx in path {
        cur = &mut cur.children[idx];
    }
    cur
}

// ============================================================================
// Layout
// ============================================================================

struct Measured {
    width: u16,
    height: u16,
    lines: Vec<String>,
    /// Total rows needed by this node plus its visible descendants.
    subtree_h: i32,
    children: Vec<Measured>,
}

struct LayoutCtx<'a> {
    collapsed: &'a HashSet<usize>,
    style: MindStyle,
    radial: bool,
    out: Vec<PositionedMindNode>,
}

impl LayoutCtx<'_> {
    fn h_gap(&self, depth: usize) -> i32 {
        match (self.style, depth) {
            (_, 0) => 5,
            (MindStyle::Organic, _) => 4,
            (MindStyle::Cards, _) => 5,
        }
    }

    /// Vertical gap after a sibling subtree at `depth`.
    fn v_gap(&self, depth: usize) -> i32 {
        match (self.style, depth) {
            (MindStyle::Cards, _) => 1,
            (MindStyle::Organic, 1) => 1,
            (MindStyle::Organic, _) => 0,
        }
    }

    fn measure(&self, node: &MindTreeNode, depth: usize) -> Measured {
        let collapsed = self.collapsed.contains(&node.id);
        let badge_w = badge_width(node, collapsed);
        let display = display_label(node);
        let (width, height, lines) = match self.style {
            MindStyle::Cards => {
                let max_w: usize = if self.radial {
                    match depth {
                        0 => 34,
                        1 => 28,
                        _ => 26,
                    }
                } else {
                    40
                };
                let text_w = (max_w - 4).saturating_sub(badge_w + 1).max(6);
                let lines = wrap_label(&display, text_w, 1);
                let w = (str_w(&lines[0]) + badge_w + (if badge_w > 0 { 1 } else { 0 }) + 4)
                    .clamp(10, max_w);
                (w as u16, 3u16, lines)
            }
            MindStyle::Organic => match depth {
                0 => {
                    let lines = wrap_label(&display, 24, 2);
                    let stats = root_stats_width(node);
                    let inner = lines.iter().map(|l| str_w(l)).max().unwrap_or(0).max(stats);
                    ((inner + 4).max(14) as u16, (lines.len() + 3) as u16, lines)
                }
                1 => {
                    let lines = wrap_label(&display, 20, 2);
                    let w = lines_width(&lines, badge_w) + 2;
                    (w as u16, lines.len() as u16, lines)
                }
                _ => {
                    let lines = wrap_label(&display, 22, 3);
                    let w = lines_width(&lines, badge_w) + 2;
                    (w as u16, lines.len() as u16, lines)
                }
            },
        };

        let mut children = Vec::new();
        let mut subtree_h = height as i32;
        if !collapsed && !node.children.is_empty() {
            let mut sum = 0i32;
            for (i, ch) in node.children.iter().enumerate() {
                let m = self.measure(ch, depth + 1);
                if i > 0 {
                    sum += self.v_gap(depth + 1);
                }
                sum += m.subtree_h;
                children.push(m);
            }
            subtree_h = subtree_h.max(sum);
        }
        if self.style == MindStyle::Cards {
            subtree_h = subtree_h.max(height as i32);
        }
        Measured {
            width,
            height,
            lines,
            subtree_h,
            children,
        }
    }

    /// Place `node` (already measured) whose subtree block starts at row `top`.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        node: &MindTreeNode,
        m: &Measured,
        parent_id: Option<usize>,
        depth: usize,
        branch_idx: usize,
        side: MindSide,
        anchor_x: i32,
        top: i32,
    ) -> i32 {
        let collapsed = self.collapsed.contains(&node.id);
        let w = m.width as i32;
        let x = match side {
            MindSide::Left => anchor_x - w,
            _ => anchor_x,
        };
        let child_anchor_x = match side {
            MindSide::Left => x - self.h_gap(depth),
            _ => x + w + self.h_gap(depth),
        };

        let mut child_ids = Vec::new();
        let mut child_anchors = Vec::new();
        if !collapsed && !node.children.is_empty() {
            let block: i32 = m.children.iter().map(|c| c.subtree_h).sum::<i32>()
                + self.v_gap(depth + 1) * (m.children.len() as i32 - 1);
            let mut row = top + (m.subtree_h - block) / 2;
            for (idx, (ch, cm)) in node.children.iter().zip(&m.children).enumerate() {
                let b = if depth == 0 { idx } else { branch_idx };
                let a = self.place(
                    ch,
                    cm,
                    Some(node.id),
                    depth + 1,
                    b,
                    side,
                    child_anchor_x,
                    row,
                );
                child_anchors.push(a);
                child_ids.push(ch.id);
                row += cm.subtree_h + self.v_gap(depth + 1);
            }
        }

        let h = m.height as i32;
        let anchor_top = self.style == MindStyle::Organic && depth >= 1;
        let anchor_off = if anchor_top { 0 } else { (h - 1) / 2 };
        let y = if child_anchors.is_empty() {
            top + (m.subtree_h - h) / 2
        } else {
            let mid = (child_anchors[0] + child_anchors[child_anchors.len() - 1]) / 2;
            (mid - anchor_off).clamp(top, top + m.subtree_h - h)
        };

        let mut p = positioned(
            node, m, parent_id, child_ids, depth, branch_idx, side, collapsed, x, y,
        );
        p.anchor_top = anchor_top;
        self.out.push(p);
        y + anchor_off
    }
}

#[allow(clippy::too_many_arguments)]
fn positioned(
    node: &MindTreeNode,
    m: &Measured,
    parent_id: Option<usize>,
    children_ids: Vec<usize>,
    depth: usize,
    branch_idx: usize,
    side: MindSide,
    collapsed: bool,
    x: i32,
    y: i32,
) -> PositionedMindNode {
    PositionedMindNode {
        id: node.id,
        parent_id,
        children_ids,
        label: node.label.clone(),
        lines: m.lines.clone(),
        kind: node.kind,
        depth,
        branch_idx,
        side,
        source_line: node.source_line,
        indent: node.indent,
        last_line: node.last_line,
        end_line: node.end_line,
        tasks_done: node.tasks_done,
        tasks_total: node.tasks_total,
        editable: node.editable,
        first_child_heading: node.first_child_heading_level(),
        has_children: !node.children.is_empty(),
        hidden_descendants: if collapsed {
            node.total_descendants()
        } else {
            0
        },
        is_collapsed: collapsed,
        anchor_top: false,
        x,
        y,
        width: m.width,
        height: m.height,
    }
}

/// Lay out visible Mind Map nodes as a balanced bidirectional Radial map or a left-to-right
/// Tree. Node sizes follow `style`; labels wrap instead of being cut off.
pub fn layout_mind_tree(
    root: &MindTreeNode,
    collapsed_ids: &HashSet<usize>,
    layout: MindMapLayout,
    style: MindStyle,
) -> Vec<PositionedMindNode> {
    let root_collapsed = collapsed_ids.contains(&root.id);
    // `Auto` is resolved by the caller (it needs the panel size); treat it as Radial here.
    let radial =
        layout != MindMapLayout::LeftToRight && root.children.len() >= 2 && !root_collapsed;
    let mut ctx = LayoutCtx {
        collapsed: collapsed_ids,
        style,
        radial,
        out: Vec::new(),
    };
    let m = ctx.measure(root, 0);

    if !radial {
        ctx.place(root, &m, None, 0, 0, MindSide::Right, 0, 0);
        if let Some(rn) = ctx.out.iter_mut().find(|n| n.id == root.id) {
            rn.side = MindSide::Center;
        }
    } else {
        // Balance top-level branches across the right and left sides by subtree height.
        let mut right: Vec<usize> = Vec::new();
        let mut left: Vec<usize> = Vec::new();
        let (mut rh, mut lh) = (0i32, 0i32);
        for (idx, cm) in m.children.iter().enumerate() {
            if rh <= lh {
                right.push(idx);
                rh += cm.subtree_h + ctx.v_gap(1);
            } else {
                left.push(idx);
                lh += cm.subtree_h + ctx.v_gap(1);
            }
        }
        let side_h = |ids: &[usize]| -> i32 {
            ids.iter().map(|&i| m.children[i].subtree_h).sum::<i32>()
                + ctx.v_gap(1) * (ids.len() as i32 - 1).max(0)
        };
        let (rh, lh) = (side_h(&right), side_h(&left));
        let total_h = rh.max(lh).max(m.height as i32);
        let root_w = m.width as i32;
        let gap = ctx.h_gap(0);

        let mut anchors = Vec::new();
        for (ids, side, start_x, side_total) in [
            (&right, MindSide::Right, root_w + gap, rh),
            (&left, MindSide::Left, -gap, lh),
        ] {
            let mut row = (total_h - side_total) / 2;
            for &i in ids.iter() {
                let a = ctx.place(
                    &root.children[i],
                    &m.children[i],
                    Some(root.id),
                    1,
                    i,
                    side,
                    start_x,
                    row,
                );
                anchors.push(a);
                row += m.children[i].subtree_h + ctx.v_gap(1);
            }
        }
        let root_h = m.height as i32;
        let root_y = ((total_h - root_h) / 2).max(0);
        let child_ids = root.children.iter().map(|c| c.id).collect();
        ctx.out.push(positioned(
            root,
            &m,
            None,
            child_ids,
            0,
            0,
            MindSide::Center,
            false,
            0,
            root_y,
        ));
    }

    let mut out = ctx.out;
    // Normalize all coordinates so min_x >= 2 and min_y >= 1
    if !out.is_empty() {
        let min_x = out.iter().map(|n| n.x).min().unwrap_or(0);
        let min_y = out.iter().map(|n| n.y).min().unwrap_or(0);
        for n in &mut out {
            n.x += 2 - min_x;
            n.y += 1 - min_y;
        }
    }
    out.sort_by_key(|n| n.id);
    out
}

/// Label as drawn: tasks get their checkbox glyph.
fn display_label(node: &MindTreeNode) -> String {
    match node.kind {
        MindNodeKind::Task(true) => format!("☑ {}", node.label),
        MindNodeKind::Task(false) => format!("☐ {}", node.label),
        _ => node.label.clone(),
    }
}

fn badge_width(node: &MindTreeNode, collapsed: bool) -> usize {
    let mut parts = Vec::new();
    if collapsed && !node.children.is_empty() {
        parts.push(format!("⊕{}", node.total_descendants()));
    }
    if node.tasks_total > 0 && !matches!(node.kind, MindNodeKind::Task(_)) {
        parts.push(format!("☑{}/{}", node.tasks_done, node.tasks_total));
    }
    let s = parts.join(" ");
    str_w(&s)
}

/// Width of the root card's stats line (`12 ideas · ☑ 3/7`).
fn root_stats_width(node: &MindTreeNode) -> usize {
    str_w(&root_stats(
        node.total_descendants(),
        node.tasks_done,
        node.tasks_total,
    ))
}

pub fn root_stats(ideas: usize, done: usize, total: usize) -> String {
    let mut s = format!("{} idea{}", ideas, if ideas == 1 { "" } else { "s" });
    if total > 0 {
        s.push_str(&format!(" · ☑ {}/{}", done, total));
    }
    s
}

fn lines_width(lines: &[String], badge_w: usize) -> usize {
    let widest = lines.iter().map(|l| str_w(l)).max().unwrap_or(0);
    let last = lines.last().map(|l| str_w(l)).unwrap_or(0);
    if badge_w > 0 {
        widest.max(last + 1 + badge_w)
    } else {
        widest
    }
}

fn str_w(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Word-wrap `label` to `max_w` columns over at most `max_lines` rows (ellipsis on overflow).
pub fn wrap_label(label: &str, max_w: usize, max_lines: usize) -> Vec<String> {
    let max_w = max_w.max(4);
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in label.split_whitespace() {
        let word = if str_w(word) > max_w {
            truncate_label(word, max_w)
        } else {
            word.to_string()
        };
        let needed = if cur.is_empty() {
            str_w(&word)
        } else {
            str_w(&cur) + 1 + str_w(&word)
        };
        if needed <= max_w {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(&word);
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word;
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        let last = lines.last_mut().unwrap();
        let mut t = truncate_label(last, max_w.saturating_sub(1));
        if !t.ends_with('…') {
            t.push('…');
        }
        *last = t;
    }
    lines
}

/// Build breadcrumb path from root to the selected node.
pub fn breadcrumb_for_node(nodes: &[PositionedMindNode], selected_idx: usize) -> Vec<String> {
    let Some(mut cur) = nodes.get(selected_idx) else {
        return Vec::new();
    };
    let mut path = vec![cur.label.clone()];
    let mut guard = 0usize;
    while let Some(pid) = cur.parent_id {
        guard += 1;
        if guard > 32 {
            break;
        }
        if let Some(parent) = nodes.iter().find(|n| n.id == pid) {
            path.push(parent.label.clone());
            cur = parent;
        } else {
            break;
        }
    }
    path.reverse();
    path
}

pub fn clean_inline_markup(s: &str) -> String {
    let mut out = s.replace("**", "").replace("__", "").replace('`', "");
    // `[[Target|Alias]]` → `Alias`, `[[Target]]` → `Target`
    while let Some(start) = out.find("[[") {
        let Some(rel_end) = out[start..].find("]]") else {
            break;
        };
        let inner = out[start + 2..start + rel_end].to_string();
        let shown = inner.rsplit('|').next().unwrap_or(&inner).to_string();
        out.replace_range(start..start + rel_end + 2, &shown);
    }
    out.trim().to_string()
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.trim().chars().collect();
    if chars.len() <= max_chars {
        chars.into_iter().collect()
    } else {
        let mut t: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntitle: Plan\n---\n# Plan\n\nIntro text.\n\n## Goals\n- Ship v1\n  - Write docs\n  - [x] Tests\n- [ ] Launch\n\n## Risks\n### Timeline\nToo tight.\n";

    #[test]
    fn nests_bullets_and_tracks_sections() {
        let root = build_note_mind_tree("Plan", NOTE, true);
        assert_eq!(root.children.len(), 2);
        let goals = &root.children[0];
        assert_eq!(goals.label, "Goals");
        assert_eq!(goals.children.len(), 2, "two top-level list items");
        assert_eq!(
            goals.children[0].children.len(),
            2,
            "nested bullets become children"
        );
        assert_eq!((goals.tasks_done, goals.tasks_total), (1, 2));
        assert_eq!(goals.end_line, 13, "Goals section ends at ## Risks");
        let risks = &root.children[1];
        assert_eq!(risks.children[0].label, "Timeline");
        assert_eq!(risks.end_line, 16);
        assert_eq!(root.tasks_total, 2);
    }

    #[test]
    fn labels_are_not_truncated_and_wrap_instead() {
        let long = "# A\n## An extremely long heading that would previously have been cut off\n";
        let root = build_note_mind_tree("A", long, true);
        assert_eq!(
            root.children[0].label,
            "An extremely long heading that would previously have been cut off"
        );
        let lines = wrap_label(&root.children[0].label, 24, 3);
        assert!(lines.len() > 1 && lines.iter().all(|l| str_w(l) <= 24));
    }

    #[test]
    fn layout_never_overlaps_nodes() {
        let root = build_note_mind_tree("Plan", NOTE, true);
        for layout in [MindMapLayout::Radial, MindMapLayout::LeftToRight] {
            for style in [MindStyle::Organic, MindStyle::Cards] {
                let nodes = layout_mind_tree(&root, &HashSet::new(), layout, style);
                for (i, a) in nodes.iter().enumerate() {
                    for b in &nodes[i + 1..] {
                        let overlap = a.x < b.x + b.width as i32
                            && b.x < a.x + a.width as i32
                            && a.y < b.y + b.height as i32
                            && b.y < a.y + a.height as i32;
                        assert!(
                            !overlap,
                            "{:?}/{:?}: '{}' overlaps '{}'",
                            layout, style, a.label, b.label
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn wikilinks_show_their_alias() {
        assert_eq!(
            clean_inline_markup("See [[Some Note|the note]] and [[Other]]"),
            "See the note and Other"
        );
    }
}

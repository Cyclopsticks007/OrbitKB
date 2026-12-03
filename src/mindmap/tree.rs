use std::collections::HashSet;

use crate::markdown::{DocBlock, parse_markdown_document};
use crate::mindmap::MindMapLayout;

#[derive(Debug, Clone)]
pub struct MindTreeNode {
    pub id: usize,
    pub label: String,
    pub kind: MindNodeKind,
    pub source_line: usize,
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
    pub kind: MindNodeKind,
    pub depth: usize,
    pub branch_idx: usize,
    pub side: MindSide,
    pub source_line: usize,
    pub has_children: bool,
    pub hidden_descendants: usize,
    pub is_collapsed: bool,
    /// Virtual coordinates in terminal cell units (can be shifted to >= 0 by layout).
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

/// Build a hierarchical Mind Map tree from a Markdown note.
/// Supports explicit ```mindmap indented blocks AND automatic `# / ## / ###` + bullet/task extraction.
pub fn build_note_mind_tree(
    title: &str,
    markdown: &str,
    include_bullets_and_links: bool,
) -> MindTreeNode {
    let doc = parse_markdown_document(markdown);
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

    let mut root = MindTreeNode {
        id: 0,
        label: truncate_label(title, 34),
        kind: MindNodeKind::Root,
        source_line: 0,
        children: Vec::new(),
    };

    // Stack of `(heading_level, path_of_child_indices)`
    let mut stack: Vec<(u8, Vec<usize>)> = vec![(0, Vec::new())];

    for block in &doc.blocks {
        match block {
            DocBlock::Heading {
                level,
                raw_text,
                line,
                ..
            } => {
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
                let id = next_id;
                next_id += 1;
                parent.children.push(MindTreeNode {
                    id,
                    label: truncate_label(&clean_inline_markup(raw_text), 34),
                    kind: MindNodeKind::Heading(*level),
                    source_line: *line,
                    children: Vec::new(),
                });

                let mut new_path = parent_path;
                new_path.push(child_idx);
                stack.push((*level, new_path));
            }
            DocBlock::Task {
                checked,
                raw_text,
                line,
                ..
            } if include_bullets_and_links => {
                let parent_path = &stack.last().unwrap().1;
                let parent = get_node_mut(&mut root, parent_path);
                if parent.children.len() < 16 {
                    let id = next_id;
                    next_id += 1;
                    let prefix = if *checked { "☑ " } else { "☐ " };
                    parent.children.push(MindTreeNode {
                        id,
                        label: format!(
                            "{}{}",
                            prefix,
                            truncate_label(&clean_inline_markup(raw_text), 30)
                        ),
                        kind: MindNodeKind::Task(*checked),
                        source_line: *line,
                        children: Vec::new(),
                    });
                }
            }
            DocBlock::Bullet {
                raw_text, line, ..
            } if include_bullets_and_links => {
                let parent_path = &stack.last().unwrap().1;
                let parent = get_node_mut(&mut root, parent_path);
                if parent.children.len() < 16 {
                    let id = next_id;
                    next_id += 1;
                    parent.children.push(MindTreeNode {
                        id,
                        label: truncate_label(&clean_inline_markup(raw_text), 32),
                        kind: MindNodeKind::Bullet,
                        source_line: *line,
                        children: Vec::new(),
                    });
                }
            }
            _ => {}
        }
    }

    root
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
    let mut root = MindTreeNode {
        id: 0,
        label: truncate_label(&root_label, 34),
        kind: MindNodeKind::Root,
        source_line: root_line,
        children: Vec::new(),
    };

    let mut stack: Vec<(usize, Vec<usize>)> = vec![(root_indent, Vec::new())];
    for (indent, label, line) in items.into_iter().skip(1) {
        while stack.len() > 1 && stack.last().unwrap().0 >= indent {
            stack.pop();
        }
        let parent_path = stack.last().unwrap().1.clone();
        let depth = parent_path.len() as u8 + 1;
        let parent = get_node_mut(&mut root, &parent_path);
        let child_idx = parent.children.len();
        let id = *next_id;
        *next_id += 1;
        parent.children.push(MindTreeNode {
            id,
            label: truncate_label(&label, 34),
            kind: MindNodeKind::Heading(depth.min(4)),
            source_line: line,
            children: Vec::new(),
        });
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

fn node_box_width(node: &MindTreeNode, is_collapsed: bool, compact: bool, radial: bool) -> u16 {
    let has_children = !node.children.is_empty();
    let badge_len = if !has_children {
        0
    } else if is_collapsed {
        let count = node.total_descendants();
        format!(" [+{}]", count).len()
    } else {
        4 // " [−]"
    };
    let text_w = unicode_width::UnicodeWidthStr::width(node.label.as_str()) + badge_len;
    let pad = if compact { 3 } else { 4 };
    let max_w = if radial {
        match node.kind {
            MindNodeKind::Root => 32,
            MindNodeKind::Heading(_) => 26,
            _ => 24,
        }
    } else {
        40
    };
    ((text_w + pad) as u16).clamp(10, max_w)
}

/// Lay out visible Mind Map nodes in either Radial Bidirectional (Obsidian Mind Map style)
/// or Left-to-Right Tree layout, with optional Compact (1-row) or Boxed (3-row) node height.
pub fn layout_mind_tree(
    root: &MindTreeNode,
    collapsed_ids: &HashSet<usize>,
    layout: MindMapLayout,
    compact: bool,
) -> Vec<PositionedMindNode> {
    let node_h: u16 = if compact { 1 } else { 3 };
    let row_step: i32 = if compact { 2 } else { 4 };
    let h_gap: i32 = 5;

    let mut out = Vec::new();
    let root_collapsed = collapsed_ids.contains(&root.id);
    let is_radial = layout == MindMapLayout::Radial && root.children.len() >= 2 && !root_collapsed;
    let root_w = node_box_width(root, root_collapsed, compact, is_radial);

    if !is_radial {
        let mut next_row = 0i32;
        let _root_y = layout_directional(
            root,
            None,
            0,
            0,
            MindSide::Right,
            0,
            &mut next_row,
            node_h,
            row_step,
            h_gap,
            collapsed_ids,
            compact,
            false,
            &mut out,
        );
        // Mark root side as Center
        if let Some(rn) = out.iter_mut().find(|n| n.id == root.id) {
            rn.side = MindSide::Center;
        }
    } else {
        // Bidirectional Radial layout: balance top-level branches across Right and Left sides
        // by weighted leaf count so both sides feel visually balanced!
        let mut right_branches: Vec<(usize, &MindTreeNode)> = Vec::new();
        let mut left_branches: Vec<(usize, &MindTreeNode)> = Vec::new();
        let mut right_weight = 0usize;
        let mut left_weight = 0usize;

        for (idx, child) in root.children.iter().enumerate() {
            let w = visible_leaf_count(child, collapsed_ids).max(1);
            if right_weight <= left_weight {
                right_branches.push((idx, child));
                right_weight += w;
            } else {
                left_branches.push((idx, child));
                left_weight += w;
            }
        }

        let mut right_nodes = Vec::new();
        let mut r_row = 0i32;
        let mut right_ys = Vec::new();
        for (b_idx, ch) in &right_branches {
            let cy = layout_directional(
                ch,
                Some(root.id),
                1,
                *b_idx,
                MindSide::Right,
                root_w as i32 + h_gap,
                &mut r_row,
                node_h,
                row_step,
                h_gap,
                collapsed_ids,
                compact,
                true,
                &mut right_nodes,
            );
            right_ys.push(cy);
        }

        let mut left_nodes = Vec::new();
        let mut l_row = 0i32;
        let mut left_ys = Vec::new();
        for (b_idx, ch) in &left_branches {
            let cy = layout_directional(
                ch,
                Some(root.id),
                1,
                *b_idx,
                MindSide::Left,
                -h_gap,
                &mut l_row,
                node_h,
                row_step,
                h_gap,
                collapsed_ids,
                compact,
                true,
                &mut left_nodes,
            );
            left_ys.push(cy);
        }

        // Vertically center the shorter side relative to the taller side so root sits at midpoint
        let right_mid = if right_ys.is_empty() {
            0
        } else {
            (right_ys.first().unwrap() + right_ys.last().unwrap()) / 2
        };
        let left_mid = if left_ys.is_empty() {
            0
        } else {
            (left_ys.first().unwrap() + left_ys.last().unwrap()) / 2
        };
        let root_y = right_mid.max(left_mid);

        let r_shift = root_y - right_mid;
        for n in &mut right_nodes {
            n.y += r_shift;
        }
        let l_shift = root_y - left_mid;
        for n in &mut left_nodes {
            n.y += l_shift;
        }

        let visible_children: Vec<usize> = root.children.iter().map(|c| c.id).collect();
        out.push(PositionedMindNode {
            id: root.id,
            parent_id: None,
            children_ids: visible_children,
            label: root.label.clone(),
            kind: root.kind,
            depth: 0,
            branch_idx: 0,
            side: MindSide::Center,
            source_line: root.source_line,
            has_children: !root.children.is_empty(),
            hidden_descendants: 0,
            is_collapsed: false,
            x: 0,
            y: root_y,
            width: root_w,
            height: node_h,
        });
        out.extend(left_nodes);
        out.extend(right_nodes);
    }

    // Normalize all coordinates so min_x >= 2 and min_y >= 1
    if !out.is_empty() {
        let min_x = out.iter().map(|n| n.x).min().unwrap_or(0);
        let min_y = out.iter().map(|n| n.y).min().unwrap_or(0);
        let shift_x = 2 - min_x;
        let shift_y = 1 - min_y;
        for n in &mut out {
            n.x += shift_x;
            n.y += shift_y;
        }
    }

    out.sort_by_key(|n| n.id);
    out
}

fn visible_leaf_count(node: &MindTreeNode, collapsed_ids: &HashSet<usize>) -> usize {
    if node.children.is_empty() || collapsed_ids.contains(&node.id) {
        1
    } else {
        node.children
            .iter()
            .map(|c| visible_leaf_count(c, collapsed_ids))
            .sum()
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_directional(
    node: &MindTreeNode,
    parent_id: Option<usize>,
    depth: usize,
    branch_idx: usize,
    side: MindSide,
    anchor_x: i32,
    next_row: &mut i32,
    node_h: u16,
    row_step: i32,
    h_gap: i32,
    collapsed_ids: &HashSet<usize>,
    compact: bool,
    radial: bool,
    out: &mut Vec<PositionedMindNode>,
) -> i32 {
    let is_collapsed = collapsed_ids.contains(&node.id);
    let has_children = !node.children.is_empty();
    let box_width = node_box_width(node, is_collapsed, compact, radial);

    // For Right side: `anchor_x` is left edge of this node.
    // For Left side: `anchor_x` is right edge of this node (so x = anchor_x - box_width).
    let x = match side {
        MindSide::Left => anchor_x - box_width as i32,
        MindSide::Right | MindSide::Center => anchor_x,
    };

    let child_anchor_x = match side {
        MindSide::Left => x - h_gap,
        MindSide::Right | MindSide::Center => x + box_width as i32 + h_gap,
    };

    let (y, visible_children) = if !has_children || is_collapsed {
        let cur = *next_row;
        *next_row += row_step;
        (cur, Vec::new())
    } else {
        let mut child_ys = Vec::with_capacity(node.children.len());
        let mut child_ids = Vec::with_capacity(node.children.len());
        for (idx, ch) in node.children.iter().enumerate() {
            let next_branch = if depth == 0 { idx } else { branch_idx };
            let cy = layout_directional(
                ch,
                Some(node.id),
                depth + 1,
                next_branch,
                side,
                child_anchor_x,
                next_row,
                node_h,
                row_step,
                h_gap,
                collapsed_ids,
                compact,
                radial,
                out,
            );
            child_ys.push(cy);
            child_ids.push(ch.id);
        }
        let first = *child_ys.first().unwrap_or(&0);
        let last = *child_ys.last().unwrap_or(&0);
        ((first + last) / 2, child_ids)
    };

    out.push(PositionedMindNode {
        id: node.id,
        parent_id,
        children_ids: visible_children,
        label: node.label.clone(),
        kind: node.kind,
        depth,
        branch_idx,
        side,
        source_line: node.source_line,
        has_children,
        hidden_descendants: if is_collapsed {
            node.total_descendants()
        } else {
            0
        },
        is_collapsed,
        x,
        y,
        width: box_width,
        height: node_h,
    });

    y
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

fn clean_inline_markup(s: &str) -> String {
    s.replace("**", "")
        .replace("__", "")
        .replace("[[", "")
        .replace("]]", "")
        .replace('`', "")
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

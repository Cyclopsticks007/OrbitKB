use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Line as CanvasLine};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ClickTarget, MindViewport};
use crate::mindmap::{MindMapSubMode, MindStyle};
use crate::mindmap::canvas::CanvasNode;
use crate::mindmap::tree::{MindNodeKind, MindSide, PositionedMindNode, breadcrumb_for_node};
use crate::theme::Theme;

// Bitmask flags for seamless box-drawing connectors
const CONN_UP: u8 = 1;
const CONN_DOWN: u8 = 2;
const CONN_LEFT: u8 = 4;
const CONN_RIGHT: u8 = 8;

struct ConnectorGrid {
    cells: HashMap<(i32, i32), (u8, Color)>,
}

impl ConnectorGrid {
    fn new() -> Self {
        Self {
            cells: HashMap::new(),
        }
    }

    fn or_bits(&mut self, x: i32, y: i32, bits: u8, color: Color) {
        let entry = self.cells.entry((x, y)).or_insert((0, color));
        entry.0 |= bits;
        entry.1 = color;
    }

    /// Connect horizontal segment between `x1` and `x2` (inclusive) at row `y`.
    fn add_h_seg(&mut self, x1: i32, x2: i32, y: i32, color: Color) {
        if x1 == x2 {
            return;
        }
        let (lo, hi) = if x1 < x2 { (x1, x2) } else { (x2, x1) };
        for x in lo..=hi {
            let mut bits = 0u8;
            if x > lo {
                bits |= CONN_LEFT;
            }
            if x < hi {
                bits |= CONN_RIGHT;
            }
            self.or_bits(x, y, bits, color);
        }
    }

    /// Connect vertical segment between `y1` and `y2` (inclusive) at column `x`.
    fn add_v_seg(&mut self, x: i32, y1: i32, y2: i32, color: Color) {
        if y1 == y2 {
            return;
        }
        let (lo, hi) = if y1 < y2 { (y1, y2) } else { (y2, y1) };
        for y in lo..=hi {
            let mut bits = 0u8;
            if y > lo {
                bits |= CONN_UP;
            }
            if y < hi {
                bits |= CONN_DOWN;
            }
            self.or_bits(x, y, bits, color);
        }
    }

    fn mask_to_char(mask: u8) -> char {
        match mask {
            m if m == CONN_UP | CONN_DOWN => '│',
            m if m == CONN_LEFT | CONN_RIGHT => '─',
            m if m == CONN_DOWN | CONN_RIGHT => '╭',
            m if m == CONN_DOWN | CONN_LEFT => '╮',
            m if m == CONN_UP | CONN_RIGHT => '╰',
            m if m == CONN_UP | CONN_LEFT => '╯',
            m if m == CONN_UP | CONN_DOWN | CONN_RIGHT => '├',
            m if m == CONN_UP | CONN_DOWN | CONN_LEFT => '┤',
            m if m == CONN_LEFT | CONN_RIGHT | CONN_DOWN => '┬',
            m if m == CONN_LEFT | CONN_RIGHT | CONN_UP => '┴',
            m if m == CONN_UP | CONN_DOWN | CONN_LEFT | CONN_RIGHT => '┼',
            m if m == CONN_UP || m == CONN_DOWN => '│',
            _ => '─',
        }
    }

    fn render(&self, buf: &mut Buffer, inner: Rect, scroll_x: i32, scroll_y: i32) {
        for (&(vx, vy), &(mask, color)) in &self.cells {
            let rx = vx - scroll_x;
            let ry = vy - scroll_y;
            if rx >= 0 && ry >= 0 && (rx as u16) < inner.width && (ry as u16) < inner.height {
                if let Some(cell) = buf.cell_mut((inner.x + rx as u16, inner.y + ry as u16)) {
                    cell.set_char(Self::mask_to_char(mask))
                        .set_style(Style::default().fg(color));
                }
            }
        }
    }
}

fn branch_color(theme: &Theme, idx: usize) -> Color {
    let palette = [
        theme.accent,
        theme.accent_secondary,
        theme.wikilink,
        theme.success,
        theme.warning,
        theme.h1,
        theme.h2,
        theme.h3,
    ];
    palette[idx % palette.len()]
}

fn canvas_obsidian_color(theme: &Theme, code: Option<&str>, node_type: &str) -> Color {
    match code {
        Some("1") => theme.error,
        Some("2") => theme.warning,
        Some("3") => theme.h3,
        Some("4") => theme.success,
        Some("5") => theme.accent,
        Some("6") => theme.accent_secondary,
        _ => match node_type {
            "file" => theme.wikilink,
            "link" => theme.accent_secondary,
            "group" => theme.border_focused,
            _ => theme.accent,
        },
    }
}

pub fn draw_mindmap_tab(f: &mut Frame, area: Rect, app: &App) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(8)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let modes = [
        MindMapSubMode::HeadingTree,
        MindMapSubMode::KnowledgeGraph,
        MindMapSubMode::CanvasBoard,
    ];

    let mut pills = vec![Span::raw(" ")];
    let mut cur_x = split[0].x + 2;
    let bar_y = split[0].y + 1;
    for mode in modes {
        let active = app.mind_mode == mode;
        let st = if active {
            Style::default()
                .fg(app.theme.bg)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_dim)
                .bg(app.theme.bg_elevated)
        };
        let lbl = format!(" ✦ {} ", mode.label());
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        app.register_click_region(
            Rect::new(cur_x, bar_y, w, 1),
            ClickTarget::SwitchMindMode(mode),
        );
        cur_x = cur_x.saturating_add(w + 2);
        pills.push(Span::styled(lbl, st));
        pills.push(Span::raw("  "));
    }

    let hint = match app.mind_mode {
        MindMapSubMode::HeadingTree => {
            "│ [m] mode · [a] add · [r] rename · [x] tick · [z] focus · [o] dive · [c] style · [L] layout · [d] bullets · [p] panel · Space fold"
        }
        MindMapSubMode::KnowledgeGraph if app.link_map_active() => {
            "│ [m] mode · ↵ travel · [o] open · ⌫ back · Space fold · [ / ] hops · [L] layout · [g] global · [f] filter · [p] panel"
        }
        MindMapSubMode::KnowledgeGraph => {
            "│ [m] mode · [g] local/global · [L] layout · [#] tags · [O] orphans · [f] filter · [o] open"
        }
        MindMapSubMode::CanvasBoard => {
            "│ [m] mode · [ / ] canvas · [a] card · [e] edit · [c] link · [x] del · HJKL move · [0] fit"
        }
    };
    pills.push(Span::styled(hint, Style::default().fg(app.theme.fg_muted)));

    let bar = Paragraph::new(Line::from(pills)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel)),
    );
    f.render_widget(bar, split[0]);

    match app.mind_mode {
        MindMapSubMode::HeadingTree => draw_heading_mind_tree(f, split[1], app),
        MindMapSubMode::KnowledgeGraph if app.link_map_active() => draw_link_map(f, split[1], app),
        MindMapSubMode::KnowledgeGraph => draw_knowledge_graph(f, split[1], app),
        MindMapSubMode::CanvasBoard => draw_canvas_board(f, split[1], app),
    }
}

// ============================================================================
// 1. HEADING MIND MAP — Organic / Cards styles, inspector, minimap
// ============================================================================

/// Box-drawing glyph for a connector mask in the heavy (main trunk) weight.
fn heavy_mask_to_char(mask: u8) -> char {
    match mask {
        m if m == CONN_UP | CONN_DOWN => '┃',
        m if m == CONN_LEFT | CONN_RIGHT => '━',
        m if m == CONN_DOWN | CONN_RIGHT => '┏',
        m if m == CONN_DOWN | CONN_LEFT => '┓',
        m if m == CONN_UP | CONN_RIGHT => '┗',
        m if m == CONN_UP | CONN_LEFT => '┛',
        m if m == CONN_UP | CONN_DOWN | CONN_RIGHT => '┣',
        m if m == CONN_UP | CONN_DOWN | CONN_LEFT => '┫',
        m if m == CONN_LEFT | CONN_RIGHT | CONN_DOWN => '┳',
        m if m == CONN_LEFT | CONN_RIGHT | CONN_UP => '┻',
        m if m == CONN_UP | CONN_DOWN | CONN_LEFT | CONN_RIGHT => '╋',
        m if m == CONN_UP || m == CONN_DOWN => '┃',
        _ => '━',
    }
}

fn mind_node_color(app: &App, node: &PositionedMindNode) -> Color {
    match node.kind {
        MindNodeKind::Root => app.theme.accent,
        MindNodeKind::Task(true) => app.theme.success,
        MindNodeKind::Task(false) => app.theme.warning,
        _ => branch_color(&app.theme, node.branch_idx),
    }
}

fn draw_heading_mind_tree(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let title = app.active_file.as_deref().unwrap_or("Mind Map");
    let mut crumb_parts = app.mind_focus_trail.clone();
    crumb_parts.extend(breadcrumb_for_node(&app.mind_nodes, app.mind_selected_idx));
    let crumb = crumb_parts.join(" › ");
    let ideas = app.mind_nodes.len().saturating_sub(1)
        + app.mind_nodes.iter().map(|n| n.hidden_descendants).sum::<usize>();

    let header_title = format!(
        " ❖ {} · {} · {}{} ({} idea{}) ",
        title,
        if app.mind_layout == crate::mindmap::MindMapLayout::Auto {
            format!("Auto ({})", app.mind_effective_layout.label())
        } else {
            app.mind_layout.label().to_string()
        },
        app.mind_style.label(),
        if app.mind_focus.is_empty() { "" } else { " · ◎ Focus" },
        ideas,
        if ideas == 1 { "" } else { "s" }
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(header_title, app.theme.title_style(true)))
        .title_bottom(Span::styled(
            format!(" {} ", truncate_chars(&crumb, area.width.saturating_sub(6) as usize)),
            Style::default().fg(app.theme.fg_dim),
        ));
    let inner = block.inner(area);
    app.register_copy_pane(inner, true);
    f.render_widget(block, area);

    if inner.width < 10 || inner.height < 4 {
        return;
    }
    if app.mind_nodes.is_empty() {
        let msg = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "Open a Markdown note to see it as a mind map.",
                Style::default().fg(app.theme.fg_dim),
            )),
        ])
        .alignment(ratatui::layout::Alignment::Center);
        f.render_widget(msg, inner);
        return;
    }

    let insp_w = 34u16.min(inner.width / 3);
    let show_inspector = app.mind_inspector && inner.width >= 100;
    let (map_area, insp_area) = if show_inspector {
        (
            Rect::new(inner.x, inner.y, inner.width - insp_w, inner.height),
            Some(Rect::new(inner.x + inner.width - insp_w, inner.y, insp_w, inner.height)),
        )
    } else {
        (inner, None)
    };

    let ideas = app.mind_nodes.len().saturating_sub(1)
        + app.mind_nodes.iter().map(|n| n.hidden_descendants).sum::<usize>();
    let root = &app.mind_nodes[0];
    let mv = MapView {
        nodes: &app.mind_nodes,
        selected: app.mind_selected_idx,
        pan: app.mind_pan,
        style: app.mind_style,
        viewport: &app.mind_viewport,
        click: ClickTarget::SelectMindNode,
        center_stats: crate::mindmap::tree::root_stats(ideas, root.tasks_done, root.tasks_total),
    };
    draw_mind_canvas(f, map_area, app, &mv, insp_area.is_some());
    if let Some(r) = insp_area {
        draw_mind_inspector(f, r, app, &mv);
    }
}

/// What the shared map renderer draws: the heading mind map or the Link Map.
struct MapView<'a> {
    nodes: &'a [PositionedMindNode],
    selected: usize,
    pan: (i32, i32),
    style: MindStyle,
    viewport: &'a std::cell::Cell<MindViewport>,
    click: fn(usize) -> ClickTarget,
    /// Second line of the center card.
    center_stats: String,
}

fn draw_mind_canvas(f: &mut Frame, inner: Rect, app: &App, mv: &MapView, inspector_shown: bool) {
    let organic = mv.style == MindStyle::Organic;
    let max_vx = mv.nodes.iter().map(|n| n.x + n.width as i32).max().unwrap_or(0) + 2;
    let max_vy = mv.nodes.iter().map(|n| n.y + n.height as i32).max().unwrap_or(0) + 1;

    // Center the whole map when it fits, otherwise keep the selected node in view.
    let sel = mv.nodes
        .get(mv.selected)
        .unwrap_or(&mv.nodes[0]);
    let view_w = inner.width as i32;
    let view_h = inner.height as i32;
    let base_scroll_x = if max_vx <= view_w {
        -((view_w - max_vx) / 2)
    } else {
        let sel_center_x = sel.x + sel.width as i32 / 2;
        (sel_center_x - view_w / 2).clamp(0, (max_vx - view_w).max(0))
    };
    let base_scroll_y = if max_vy <= view_h {
        -((view_h - max_vy) / 2)
    } else {
        (sel.anchor_y() - view_h / 2).clamp(0, (max_vy - view_h).max(0))
    };
    let scroll_x = base_scroll_x + mv.pan.0;
    let scroll_y = base_scroll_y + mv.pan.1;
    mv.viewport.set(MindViewport {
        width: inner.width,
        height: inner.height,
        scroll: (scroll_x, scroll_y),
        extent: (max_vx, max_vy),
    });

    let id_map: HashMap<usize, usize> = mv.nodes
        .iter()
        .enumerate()
        .map(|(idx, n)| (n.id, idx))
        .collect();

    // 1. Connectors: heavy trunks from the center, light rounded twigs further out.
    let mut light = ConnectorGrid::new();
    let mut heavy = ConnectorGrid::new();
    for node in mv.nodes {
        let Some(&p_idx) = node.parent_id.and_then(|pid| id_map.get(&pid)) else {
            continue;
        };
        let parent = &mv.nodes[p_idx];
        let col = branch_color(&app.theme, node.branch_idx);
        let grid = if organic && node.depth == 1 { &mut heavy } else { &mut light };
        let (py, cy) = (parent.anchor_y(), node.anchor_y());
        let (start_x, end_x, stub) = match node.side {
            MindSide::Left => (parent.x - 1, node.x + node.width as i32, CONN_RIGHT),
            _ => (parent.x + parent.width as i32, node.x - 1, CONN_LEFT),
        };
        // Twigs bend right next to the child so siblings share one tidy spine.
        let spine_x = if organic && node.depth >= 2 {
            if node.side == MindSide::Left { end_x + 1 } else { end_x - 1 }
        } else {
            (start_x + end_x) / 2
        };
        grid.add_h_seg(start_x, spine_x, py, col);
        grid.add_v_seg(spine_x, py, cy, col);
        grid.add_h_seg(spine_x, end_x, cy, col);
        grid.or_bits(start_x, py, stub, col);
        grid.or_bits(end_x, cy, if stub == CONN_LEFT { CONN_RIGHT } else { CONN_LEFT }, col);
    }

    let buf = f.buffer_mut();
    light.render(buf, inner, scroll_x, scroll_y);
    for (&(vx, vy), &(mask, color)) in &heavy.cells {
        let (rx, ry) = (vx - scroll_x, vy - scroll_y);
        if rx >= 0
            && ry >= 0
            && rx < view_w
            && ry < view_h
            && let Some(cell) = buf.cell_mut((inner.x + rx as u16, inner.y + ry as u16))
        {
            cell.set_char(heavy_mask_to_char(mask))
                .set_style(Style::default().fg(color));
        }
    }

    // 2. Nodes
    let box_chars = app.config.border_style.table_chars();
    for (idx, node) in mv.nodes.iter().enumerate() {
        let (w, h) = (node.width as i32, node.height as i32);
        if node.x + w <= scroll_x
            || node.x >= scroll_x + view_w
            || node.y + h <= scroll_y
            || node.y >= scroll_y + view_h
        {
            continue;
        }
        let vis_x1 = (node.x - scroll_x).max(0) as u16;
        let vis_y1 = (node.y - scroll_y).max(0) as u16;
        let vis_x2 = (node.x + w - scroll_x).min(view_w).max(0) as u16;
        let vis_y2 = (node.y + h - scroll_y).min(view_h).max(0) as u16;
        if vis_x2 > vis_x1 && vis_y2 > vis_y1 {
            app.register_click_region(
                Rect::new(inner.x + vis_x1, inner.y + vis_y1, vis_x2 - vis_x1, vis_y2 - vis_y1),
                (mv.click)(idx),
            );
        }
        let is_sel = idx == mv.selected;
        if node.depth == 0 || !organic {
            draw_mind_card(buf, inner, app, mv, node, is_sel, scroll_x, scroll_y, &box_chars);
        } else {
            draw_mind_label(buf, inner, app, node, is_sel, scroll_x, scroll_y);
        }
    }

    // 3. Overflow arrows + minimap when the map is bigger than the view.
    let ind_style = Style::default()
        .fg(app.theme.warning)
        .bg(app.theme.bg_elevated)
        .add_modifier(Modifier::BOLD);
    if scroll_x > 1 {
        put_clipped_str(buf, inner, 0, view_h / 2, 3, " ◀ ", ind_style);
    }
    if scroll_x + view_w < max_vx {
        put_clipped_str(buf, inner, view_w - 3, view_h / 2, 3, " ▶ ", ind_style);
    }
    if scroll_y > 0 {
        put_clipped_str(buf, inner, view_w / 2, 0, 3, " ▲ ", ind_style);
    }
    if scroll_y + view_h < max_vy {
        put_clipped_str(buf, inner, view_w / 2, view_h - 1, 3, " ▼ ", ind_style);
    }
    let overflow = max_vx > view_w || max_vy > view_h;
    if overflow && !inspector_shown && view_w >= 60 && view_h >= 14 {
        // Bottom-right corner, but only over empty space.
        let mini = Rect::new(inner.x + inner.width - 25, inner.y + inner.height - 9, 24, 8);
        let covers_node = mv.nodes.iter().any(|n| {
            let nx = inner.x as i32 + n.x - scroll_x;
            let ny = inner.y as i32 + n.y - scroll_y;
            nx < (mini.x + mini.width) as i32
                && mini.x as i32 <= nx + n.width as i32
                && ny < (mini.y + mini.height) as i32
                && mini.y as i32 <= ny + n.height as i32
        });
        if !covers_node {
            draw_mind_minimap(buf, mini, app, mv);
        }
    }
}

/// Boxed node: the center card in Organic style, every node in Cards style.
#[allow(clippy::too_many_arguments)]
fn draw_mind_card(
    buf: &mut Buffer,
    inner: Rect,
    app: &App,
    mv: &MapView,
    node: &PositionedMindNode,
    is_sel: bool,
    scroll_x: i32,
    scroll_y: i32,
    box_chars: &crate::theme::TableBoxChars,
) {
    let col = mind_node_color(app, node);
    let is_center = node.depth == 0;
    let (w, h) = (node.width as i32, node.height as i32);
    let (bg, fg) = if is_sel && !is_center {
        (col, app.theme.bg)
    } else if is_center {
        (app.theme.bg_selection, app.theme.fg)
    } else {
        (app.theme.bg_elevated, app.theme.fg)
    };
    let border_fg = if is_sel { app.theme.warning } else { col };
    let b_style = Style::default().fg(border_fg).bg(bg).add_modifier(Modifier::BOLD);
    let bold = is_sel || is_center || matches!(node.kind, MindNodeKind::Heading(1 | 2));
    let t_style = Style::default()
        .fg(fg)
        .bg(bg)
        .add_modifier(if bold { Modifier::BOLD } else { Modifier::empty() });

    for dy in 0..h {
        for dx in 0..w {
            let (rx, ry) = (node.x + dx - scroll_x, node.y + dy - scroll_y);
            if rx < 0 || ry < 0 || rx >= inner.width as i32 || ry >= inner.height as i32 {
                continue;
            }
            let edge_x = dx == 0 || dx == w - 1;
            let ch = match (dy == 0, dy == h - 1) {
                (true, _) if dx == 0 => box_chars.top_left,
                (true, _) if dx == w - 1 => box_chars.top_right,
                (true, _) => box_chars.horiz,
                (_, true) if dx == 0 => box_chars.bot_left,
                (_, true) if dx == w - 1 => box_chars.bot_right,
                (_, true) => box_chars.horiz,
                _ if edge_x => box_chars.vert,
                _ => ' ',
            };
            let st = if dy == 0 || dy == h - 1 || edge_x { b_style } else { t_style };
            if let Some(cell) = buf.cell_mut((inner.x + rx as u16, inner.y + ry as u16)) {
                cell.set_char(ch).set_style(st);
            }
        }
    }

    let text_w = (w - 4).max(0) as u16;
    if is_center && mv.style == MindStyle::Organic {
        // Centered title lines + a stats line.
        for (i, line) in node.lines.iter().enumerate() {
            let lw = UnicodeWidthStr::width(line.as_str()) as i32;
            let x = node.x + (w - lw) / 2;
            put_clipped_str(buf, inner, x - scroll_x, node.y + 1 + i as i32 - scroll_y, text_w + 2, line, t_style);
        }
        let stats = mv.center_stats.clone();
        let sw = UnicodeWidthStr::width(stats.as_str()) as i32;
        put_clipped_str(
            buf,
            inner,
            node.x + (w - sw) / 2 - scroll_x,
            node.y + h - 2 - scroll_y,
            text_w + 2,
            &stats,
            Style::default().fg(app.theme.fg_dim).bg(bg),
        );
        return;
    }

    let label = node.lines.first().cloned().unwrap_or_default();
    let badge = node.badge();
    let text = if badge.is_empty() { label } else { format!("{} {}", label, badge) };
    put_clipped_str(
        buf,
        inner,
        node.x + 2 - scroll_x,
        node.y + h / 2 - scroll_y,
        text_w,
        &truncate_chars(&text, text_w as usize),
        t_style,
    );
}

/// Lightweight Organic node: color-filled pill for main branches, plain text further out.
fn draw_mind_label(
    buf: &mut Buffer,
    inner: Rect,
    app: &App,
    node: &PositionedMindNode,
    is_sel: bool,
    scroll_x: i32,
    scroll_y: i32,
) {
    let col = mind_node_color(app, node);
    let pill = node.depth == 1;
    let (bg, fg) = if is_sel {
        (if pill { app.theme.warning } else { col }, app.theme.bg)
    } else if pill {
        (col, app.theme.bg)
    } else {
        let fg = match node.kind {
            MindNodeKind::Heading(_) | MindNodeKind::Root => col,
            MindNodeKind::Task(true) => app.theme.success,
            _ => app.theme.fg,
        };
        (app.theme.bg_panel, fg)
    };
    let mut modifier = Modifier::empty();
    if is_sel || pill || matches!(node.kind, MindNodeKind::Heading(1 | 2)) {
        modifier |= Modifier::BOLD;
    }
    if node.kind == MindNodeKind::Task(true) && !is_sel {
        modifier |= Modifier::DIM;
    }
    let style = Style::default().fg(fg).bg(bg).add_modifier(modifier);
    let w = node.width as i32;
    let badge = node.badge();
    let last = node.lines.len().saturating_sub(1);

    for (i, line) in node.lines.iter().enumerate() {
        let ry = node.y + i as i32 - scroll_y;
        // Paint the background across the node's width (pills / selection highlight).
        if pill || is_sel {
            put_clipped_str(buf, inner, node.x - scroll_x, ry, w as u16, &" ".repeat(w as usize), style);
        }
        let lw = UnicodeWidthStr::width(line.as_str()) as i32;
        // Left-side labels hug their connector on the right.
        let x = if node.side == MindSide::Left && !pill {
            let bw = if i == last && !badge.is_empty() {
                UnicodeWidthStr::width(badge.as_str()) as i32 + 1
            } else {
                0
            };
            node.x + w - 1 - lw - bw
        } else {
            node.x + 1
        };
        put_clipped_str(buf, inner, x - scroll_x, ry, lw as u16, line, style);
        if i == last && !badge.is_empty() {
            let badge_style = if pill || is_sel {
                style
            } else {
                Style::default().fg(app.theme.fg_muted).bg(app.theme.bg_panel)
            };
            put_clipped_str(
                buf,
                inner,
                x + lw + 1 - scroll_x,
                ry,
                UnicodeWidthStr::width(badge.as_str()) as u16,
                &badge,
                badge_style,
            );
        }
    }
}

/// Overview of the whole map with the visible region shaded, drawn into `mini` (screen coords).
fn draw_mind_minimap(buf: &mut Buffer, mini: Rect, app: &App, mv: &MapView) {
    let view = mv.viewport.get();
    let extent = (view.extent.0.max(1), view.extent.1.max(1));
    let (mw, mh) = (mini.width as i32, mini.height as i32);
    if mw < 8 || mh < 4 {
        return;
    }
    let (cw, ch) = (mw - 2, mh - 2);
    let frame_style = Style::default().fg(app.theme.fg_muted).bg(app.theme.bg_elevated);
    let put = |buf: &mut Buffer, dx: i32, dy: i32, glyph: &str, st: Style| {
        if let Some(cell) = buf.cell_mut((mini.x + dx as u16, mini.y + dy as u16)) {
            cell.set_symbol(glyph).set_style(st);
        }
    };

    for dy in 0..mh {
        for dx in 0..mw {
            let edge = dx == 0 || dy == 0 || dx == mw - 1 || dy == mh - 1;
            let glyph = match (dx, dy) {
                (0, 0) => "╭",
                (x, 0) if x == mw - 1 => "╮",
                (0, y) if y == mh - 1 => "╰",
                (x, y) if x == mw - 1 && y == mh - 1 => "╯",
                (_, 0) => "─",
                (_, y) if y == mh - 1 => "─",
                _ if edge => "│",
                _ => " ",
            };
            let mut st = frame_style;
            if !edge {
                // Shade cells covering the part of the map that is currently visible.
                let vx0 = (dx - 1) * extent.0 / cw;
                let vx1 = dx * extent.0 / cw;
                let vy0 = (dy - 1) * extent.1 / ch;
                let vy1 = dy * extent.1 / ch;
                if vx1 > view.scroll.0
                    && vx0 < view.scroll.0 + view.width as i32
                    && vy1 > view.scroll.1
                    && vy0 < view.scroll.1 + view.height as i32
                {
                    st = st.bg(app.theme.bg_selection);
                }
            }
            put(buf, dx, dy, glyph, st);
        }
    }
    for (i, c) in " overview ".chars().enumerate() {
        if 2 + (i as i32) < mw - 1 {
            put(buf, 2 + i as i32, 0, &c.to_string(), frame_style);
        }
    }

    for (idx, n) in mv.nodes.iter().enumerate() {
        let mx = (1 + (n.x + n.width as i32 / 2) * cw / extent.0).clamp(1, cw);
        let my = (1 + n.anchor_y() * ch / extent.1).clamp(1, ch);
        let is_sel = idx == mv.selected;
        let (glyph, fg) = match (is_sel, n.depth) {
            (true, _) => ("◆", app.theme.warning),
            (_, 0) => ("●", app.theme.accent),
            (_, 1) => ("■", branch_color(&app.theme, n.branch_idx)),
            _ => ("·", branch_color(&app.theme, n.branch_idx)),
        };
        // Don't let a dot overwrite the selection marker or a branch square.
        let existing = buf
            .cell((mini.x + mx as u16, mini.y + my as u16))
            .map(|c| c.symbol().to_string())
            .unwrap_or_default();
        if !is_sel && (existing == "◆" || (existing == "■" && glyph == "·")) {
            continue;
        }
        let bg = buf
            .cell((mini.x + mx as u16, mini.y + my as u16))
            .map(|c| c.bg)
            .unwrap_or(app.theme.bg_elevated);
        put(buf, mx, my, glyph, Style::default().fg(fg).bg(bg));
    }
}

fn draw_mind_inspector(f: &mut Frame, area: Rect, app: &App, mv: &MapView) {
    let Some(node) = mv.nodes.get(mv.selected) else {
        return;
    };
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(app.theme.border))
        .style(Style::default().bg(app.theme.bg_panel));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width < 12 {
        return;
    }
    let w = inner.width.saturating_sub(2) as usize;
    let col = mind_node_color(app, node);
    let heading = Style::default().fg(app.theme.fg_muted).add_modifier(Modifier::BOLD);
    let mut lines: Vec<Line> = Vec::new();
    let mut link_rows: Vec<(u16, crate::markdown::wikilinks::WikiLink)> = Vec::new();

    for l in wrap_lines(std::slice::from_ref(&node.label), w.saturating_sub(2), 3) {
        let prefix = if lines.is_empty() { "◆ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(col)),
            Span::styled(l, Style::default().fg(app.theme.fg).add_modifier(Modifier::BOLD)),
        ]));
    }
    let kind = match node.kind {
        MindNodeKind::Root => "Note".to_string(),
        MindNodeKind::Heading(l) => format!("Heading {}", l),
        MindNodeKind::Bullet => "Bullet".to_string(),
        MindNodeKind::Task(true) => "Task · done".to_string(),
        MindNodeKind::Task(false) => "Task · open".to_string(),
        MindNodeKind::Link => "Link".to_string(),
        MindNodeKind::Row => "Table row".to_string(),
    };
    let mut meta = format!("{} · line {}", kind, node.source_line + 1);
    if node.tasks_total > 0 && !matches!(node.kind, MindNodeKind::Task(_)) {
        meta.push_str(&format!(" · ☑ {}/{}", node.tasks_done, node.tasks_total));
    }
    lines.push(Line::from(Span::styled(format!("  {}", meta), Style::default().fg(app.theme.fg_dim))));
    if node.tasks_total > 0 && !matches!(node.kind, MindNodeKind::Task(_)) {
        let bar_w = w.saturating_sub(4).min(24);
        let filled = node.tasks_done * bar_w / node.tasks_total.max(1);
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled("█".repeat(filled), Style::default().fg(app.theme.success)),
            Span::styled("░".repeat(bar_w - filled), Style::default().fg(app.theme.fg_muted)),
        ]));
    }

    let preview = app.mind_node_preview(node, 8);
    if !preview.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("  NOTES", heading)));
        for l in wrap_lines(&preview, w.saturating_sub(2), 7) {
            lines.push(Line::from(Span::styled(format!("  {}", l), Style::default().fg(app.theme.fg))));
        }
    }

    let links = app.mind_node_links(node);
    if !links.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("  LINKS  [o] dive into map", heading)));
        for link in links.into_iter().take(6) {
            let resolved = app.vault.resolve_link_target(&link.target).is_some();
            let shown = link.alias.clone().unwrap_or_else(|| link.target.clone());
            let fg = if resolved { app.theme.wikilink } else { app.theme.wikilink_missing };
            link_rows.push((lines.len() as u16, link));
            lines.push(Line::from(vec![
                Span::styled("  ↗ ", Style::default().fg(fg)),
                Span::styled(truncate_chars(&shown, w.saturating_sub(4)), Style::default().fg(fg)),
            ]));
        }
    }

    let key = |k: &'static str, what: &'static str| {
        vec![
            Span::styled(k, Style::default().fg(app.theme.accent).add_modifier(Modifier::BOLD)),
            Span::styled(what, Style::default().fg(app.theme.fg_dim)),
        ]
    };
    let mut keys: Vec<Line> = vec![
        Line::from(Span::styled("  ACTIONS", heading)),
        Line::from([key("  a ", "add idea   "), key("A ", "sibling")].concat()),
        Line::from([key("  r ", "rename     "), key("x ", "tick task")].concat()),
        Line::from([key("  z ", "focus      "), key("⌫ ", "zoom out")].concat()),
        Line::from([key("  ↵ ", "read note  "), key("o ", "follow link")].concat()),
    ];
    if node.kind == MindNodeKind::Row {
        keys.push(Line::from(Span::styled(
            "  (table row: edit it in the note)",
            Style::default().fg(app.theme.fg_muted),
        )));
    } else if !node.editable {
        keys.push(Line::from(Span::styled(
            "  (```mindmap block: read-only)",
            Style::default().fg(app.theme.fg_muted),
        )));
    }
    let room = inner.height as usize;
    let view = mv.viewport.get();
    let overflow = view.extent.0 > view.width as i32 || view.extent.1 > view.height as i32;
    let mini_h = 8usize;
    let mut mini_row = None;
    if lines.len() + keys.len() < room {
        let mut pad = room - lines.len() - keys.len();
        if overflow && pad > mini_h + 1 {
            pad -= mini_h + 1;
            lines.extend(std::iter::repeat_n(Line::from(""), pad));
            mini_row = Some(lines.len() as u16);
            lines.extend(std::iter::repeat_n(Line::from(""), mini_h + 1));
        } else {
            lines.extend(std::iter::repeat_n(Line::from(""), pad));
        }
        lines.extend(keys);
    }

    for (row, link) in link_rows {
        if row < inner.height {
            app.register_click_region(
                Rect::new(inner.x, inner.y + row, inner.width, 1),
                ClickTarget::FollowWikiLink {
                    target: link.target,
                    subpath: link.subpath,
                },
            );
        }
    }
    f.render_widget(Paragraph::new(lines), Rect::new(inner.x + 1, inner.y, inner.width - 1, inner.height));
    if let Some(row) = mini_row {
        let mini = Rect::new(inner.x + 2, inner.y + row, inner.width.saturating_sub(4).min(30), mini_h as u16);
        draw_mind_minimap(f.buffer_mut(), mini, app, mv);
    }
}

// ============================================================================
// 2a. LINK MAP — the note's neighbourhood as a mind map
// ============================================================================

fn draw_link_map(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let filter_badge = if app.graph_filtering {
        format!(" · Filter: {}▌", app.graph_filter)
    } else if !app.graph_filter.is_empty() {
        format!(" · Filter: '{}'", app.graph_filter)
    } else {
        String::new()
    };
    let (center, count) = app
        .link_map
        .as_ref()
        .map(|m| (m.tree.label.clone(), m.note_count))
        .unwrap_or_else(|| ("No note open".to_string(), 0));
    let title = format!(
        " ◉ Link Map — {} · {}-hop · {} linked note{}{} ",
        center,
        app.graph_hops,
        count,
        if count == 1 { "" } else { "s" },
        filter_badge
    );
    let crumb = breadcrumb_for_node(&app.link_nodes, app.link_selected)
        .into_iter()
        .map(|c| c.trim_start_matches(['⇄', '↩', ' ']).to_string())
        .collect::<Vec<_>>()
        .join(" › ");
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(title, app.theme.title_style(true)))
        .title_bottom(Span::styled(
            format!(" {} ", truncate_chars(&crumb, area.width.saturating_sub(6) as usize)),
            Style::default().fg(app.theme.fg_dim),
        ));
    let inner = block.inner(area);
    app.register_copy_pane(inner, true);
    f.render_widget(block, area);
    if inner.width < 10 || inner.height < 4 {
        return;
    }
    let Some(map) = &app.link_map else {
        let msg = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "Open a note to see what it links to and what links to it.",
                Style::default().fg(app.theme.fg_dim),
            )),
        ])
        .alignment(ratatui::layout::Alignment::Center);
        f.render_widget(msg, inner);
        return;
    };
    if app.link_nodes.is_empty() {
        return;
    }

    let insp_w = 34u16.min(inner.width / 3);
    let show_inspector = app.mind_inspector && inner.width >= 100;
    let (map_area, insp_area) = if show_inspector {
        (
            Rect::new(inner.x, inner.y, inner.width - insp_w, inner.height),
            Some(Rect::new(inner.x + inner.width - insp_w, inner.y, insp_w, inner.height)),
        )
    } else {
        (inner, None)
    };
    let mv = MapView {
        nodes: &app.link_nodes,
        selected: app.link_selected,
        pan: app.link_pan,
        style: app.mind_style,
        viewport: &app.link_viewport,
        click: ClickTarget::SelectLinkNode,
        center_stats: map.stats(),
    };
    draw_mind_canvas(f, map_area, app, &mv, insp_area.is_some());

    if map.tree.children.is_empty() {
        let msg = if app.graph_filter.is_empty() {
            "No [[links]] to or from this note yet."
        } else {
            "No linked notes match the filter (Esc clears it)."
        };
        let w = UnicodeWidthStr::width(msg) as u16;
        let x = map_area.x + map_area.width.saturating_sub(w) / 2;
        let y = map_area.y + map_area.height * 2 / 3;
        f.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(app.theme.fg_muted))),
            Rect::new(x, y, w.min(map_area.width), 1),
        );
    }
    if let Some(r) = insp_area {
        draw_link_inspector(f, r, app, &mv);
    }
}

/// First readable lines of a note: no frontmatter, title, tables, code or embeds.
fn note_preview_lines(raw: &str, max: usize) -> Vec<String> {
    let body_start = crate::yaml::extract_frontmatter(raw).2;
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut skipped_title = false;
    for line in raw.lines().skip(body_start) {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || t.is_empty() || t.starts_with('|') || t.starts_with("![[") || t == "---" {
            continue;
        }
        if !skipped_title && t.starts_with("# ") {
            skipped_title = true;
            continue;
        }
        if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            if out.is_empty() {
                continue; // no intro text: start with the first section's text
            }
            break; // the intro is enough
        }
        let t = t.trim_start_matches('>').trim();
        let t = t.trim_start_matches('#').trim();
        let t = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .unwrap_or(t);
        let t = match t.strip_prefix("[!").and_then(|r| r.split_once(']')) {
            Some((kind, rest)) => format!("{} · {}", kind.trim_end_matches(['-', '+']).to_uppercase(), rest.trim()),
            None => t.to_string(),
        };
        let cleaned = crate::mindmap::tree::clean_inline_markup(&t);
        if !cleaned.trim().is_empty() {
            out.push(cleaned);
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

fn draw_link_inspector(f: &mut Frame, area: Rect, app: &App, mv: &MapView) {
    let Some(node) = app.link_nodes.get(app.link_selected) else {
        return;
    };
    let Some(map) = &app.link_map else {
        return;
    };
    let info = map.info.get(&node.id);
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(app.theme.border))
        .style(Style::default().bg(app.theme.bg_panel));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width < 12 {
        return;
    }
    let w = inner.width.saturating_sub(2) as usize;
    let col = mind_node_color(app, node);
    let heading = Style::default().fg(app.theme.fg_muted).add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(app.theme.fg_dim);
    let mut lines: Vec<Line> = Vec::new();
    let mut click_rows: Vec<(u16, ClickTarget)> = Vec::new();

    let name = node.label.trim_start_matches(['⇄', '↩', ' ']).to_string();
    for l in wrap_lines(&[name], w.saturating_sub(2), 2) {
        let prefix = if lines.is_empty() { "◆ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(col)),
            Span::styled(l, Style::default().fg(app.theme.fg).add_modifier(Modifier::BOLD)),
        ]));
    }

    match info.and_then(|i| i.rel_path.clone()) {
        None => {
            // Folder group.
            let n = node.children_ids.len() + node.hidden_descendants;
            lines.push(Line::from(Span::styled(
                format!("  Folder group · {} note{}", n, if n == 1 { "" } else { "s" }),
                dim,
            )));
        }
        Some(rel) => {
            let info = info.expect("info for a path");
            lines.push(Line::from(vec![
                Span::styled("  ● ", Style::default().fg(branch_color(&app.theme, info.color_group))),
                Span::styled(truncate_chars(&info.folder, w.saturating_sub(4)), dim),
            ]));
            let outs = crate::mindmap::linkmap::outgoing(&app.vault, &rel).len();
            let ins = crate::mindmap::linkmap::incoming(&app.vault, &rel).len();
            lines.push(Line::from(vec![
                Span::styled(format!("  ↗ {} out", outs), Style::default().fg(app.theme.accent)),
                Span::styled("  ·  ", Style::default().fg(app.theme.fg_muted)),
                Span::styled(format!("↩ {} in", ins), Style::default().fg(app.theme.accent_secondary)),
            ]));
            if info.hop > 0 {
                // How it connects to the note it hangs off.
                let mut parent = node.parent_id;
                let mut parent_name = None;
                while let Some(pid) = parent {
                    let pn = app.link_nodes.iter().find(|n| n.id == pid);
                    if map.info.get(&pid).is_some_and(|i| i.rel_path.is_some()) {
                        parent_name = pn.map(|n| n.label.trim_start_matches(['⇄', '↩', ' ']).to_string());
                        break;
                    }
                    parent = pn.and_then(|n| n.parent_id);
                }
                let p = parent_name.unwrap_or_default();
                let rel_txt = match info.dir {
                    crate::mindmap::linkmap::LinkDir::Out => format!("linked from {}", p),
                    crate::mindmap::linkmap::LinkDir::In => format!("links to {}", p),
                    crate::mindmap::linkmap::LinkDir::Both => format!("linked both ways with {}", p),
                };
                for l in wrap_lines(&[rel_txt], w.saturating_sub(2), 2) {
                    lines.push(Line::from(Span::styled(format!("  {}", l), Style::default().fg(app.theme.fg_muted))));
                }
            }
            if let Some(note) = app.vault.notes.get(&rel) {
                if !note.tags.is_empty() {
                    let tags = format!("♯{}", note.tags.join(" ♯"));
                    lines.push(Line::from(Span::styled(
                        format!("  {}", truncate_chars(&tags, w.saturating_sub(2))),
                        Style::default().fg(app.theme.tag_fg),
                    )));
                }
                let preview = note_preview_lines(&note.raw_content, 6);
                if !preview.is_empty() {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled("  PREVIEW", heading)));
                    for l in wrap_lines(&preview, w.saturating_sub(2), 8) {
                        lines.push(Line::from(Span::styled(format!("  {}", l), Style::default().fg(app.theme.fg))));
                    }
                }
            } else {
                lines.push(Line::from(Span::styled("  File (not a note) · ↵ opens it", dim)));
            }
            lines.push(Line::from(""));
            click_rows.push((lines.len() as u16, ClickTarget::OpenFile(rel.clone())));
            lines.push(Line::from(Span::styled(
                format!("  ↗ Open {}", truncate_chars(&rel, w.saturating_sub(9))),
                Style::default().fg(app.theme.wikilink),
            )));
        }
    }

    let key = |k: &'static str, what: &'static str| {
        vec![
            Span::styled(k, Style::default().fg(app.theme.accent).add_modifier(Modifier::BOLD)),
            Span::styled(what, Style::default().fg(app.theme.fg_dim)),
        ]
    };
    let keys: Vec<Line> = vec![
        Line::from(Span::styled("  ACTIONS", heading)),
        Line::from([key("  ↵ ", "travel here "), key("o ", "open note")].concat()),
        Line::from([key("  ␣ ", "fold        "), key("⌫ ", "back")].concat()),
        Line::from([key("  [ ", "fewer hops  "), key("] ", "more hops")].concat()),
        Line::from([key("  L ", "layout      "), key("g ", "whole vault")].concat()),
    ];
    let room = inner.height as usize;
    let view = mv.viewport.get();
    let overflow = view.extent.0 > view.width as i32 || view.extent.1 > view.height as i32;
    let mini_h = 8usize;
    let mut mini_row = None;
    if lines.len() + keys.len() < room {
        let mut pad = room - lines.len() - keys.len();
        if overflow && pad > mini_h + 1 {
            pad -= mini_h + 1;
            lines.extend(std::iter::repeat_n(Line::from(""), pad));
            mini_row = Some(lines.len() as u16);
            lines.extend(std::iter::repeat_n(Line::from(""), mini_h + 1));
        } else {
            lines.extend(std::iter::repeat_n(Line::from(""), pad));
        }
        lines.extend(keys);
    }
    for (row, target) in click_rows {
        if row < inner.height {
            app.register_click_region(Rect::new(inner.x, inner.y + row, inner.width, 1), target);
        }
    }
    f.render_widget(Paragraph::new(lines), Rect::new(inner.x + 1, inner.y, inner.width - 1, inner.height));
    if let Some(row) = mini_row {
        let mini = Rect::new(inner.x + 2, inner.y + row, inner.width.saturating_sub(4).min(30), mini_h as u16);
        draw_mind_minimap(f.buffer_mut(), mini, app, mv);
    }
}

// ============================================================================
// 2. OBSIDIAN-GRADE WIKILINK KNOWLEDGE GRAPH
// ============================================================================

fn draw_knowledge_graph(f: &mut Frame, area: Rect, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(73), Constraint::Percentage(27)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let Some(graph) = &app.graph else {
        return;
    };

    let scope = if graph.local_mode {
        format!("Local ({}-hop)", graph.max_hops)
    } else {
        "Global Vault".to_string()
    };
    let filter_badge = if app.graph_filtering {
        format!(" · Filter: {}▌", app.graph_filter)
    } else if !app.graph_filter.is_empty() {
        format!(" · Filter: '{}'", app.graph_filter)
    } else {
        String::new()
    };

    // Auto-fit bounds with zoom & pan!
    let (b_min_x, b_max_x, b_min_y, b_max_y) = graph.bounds();
    let mid_x = (b_min_x + b_max_x) / 2.0 + app.graph_pan.0;
    let mid_y = (b_min_y + b_max_y) / 2.0 + app.graph_pan.1;
    let half_w = ((b_max_x - b_min_x) / 2.0) / app.graph_zoom.max(0.2);
    let half_h = ((b_max_y - b_min_y) / 2.0) / app.graph_zoom.max(0.2);
    let x_bounds = [mid_x - half_w, mid_x + half_w];
    let y_bounds = [mid_y - half_h, mid_y + half_h];

    let selected_idx = app
        .graph_selected_idx
        .min(graph.nodes.len().saturating_sub(1));
    let neighbors = graph.neighbors_of(selected_idx);
    let theme = app.theme.clone();
    // Draw only a spanning skeleton of the links; the rest appear when they touch the selection.
    let skeleton = graph_skeleton(graph);

    let graph_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(theme.border_style(true))
        .style(Style::default().bg(theme.bg_panel))
        .title(Span::styled(
            format!(
                " ◉ Knowledge Graph — {} · {} ({} nodes, {} links){} ",
                scope,
                graph.layout_mode.label(),
                graph.nodes.len(),
                graph.edges.len(),
                filter_badge,
            ),
            theme.title_style(true),
        ))
        .title_bottom(Span::styled(
            format!(
                " Zoom {:.0}% · [0] Fit · [ / ] Hops:{} · [O] Orphans:{} · [#] Tags:{} ",
                app.graph_zoom * 100.0,
                app.graph_hops,
                if app.graph_show_orphans { "On" } else { "Off" },
                if app.graph_show_tags { "On" } else { "Off" },
            ),
            Style::default().fg(theme.fg_muted),
        ));
    let inner = graph_block.inner(chunks[0]);
    app.register_copy_pane(inner, true);

    // Layer 1: High-res Braille edges (dim background edges first, bright 1-hop neighborhood edges on top!)
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds(x_bounds)
        .y_bounds(y_bounds)
        .background_color(theme.bg_panel)
        .block(graph_block)
        .paint(|ctx| {
            // Background edges: the skeleton only, so the picture stays readable.
            for (ei, edge) in graph.edges.iter().enumerate() {
                let touches_sel = edge.from_idx == selected_idx || edge.to_idx == selected_idx;
                if touches_sel || !skeleton.contains(&ei) {
                    continue;
                }
                let n1 = &graph.nodes[edge.from_idx];
                let n2 = &graph.nodes[edge.to_idx];
                ctx.draw(&CanvasLine {
                    x1: n1.x,
                    y1: n1.y,
                    x2: n2.x,
                    y2: n2.y,
                    color: theme.border,
                });
            }
            // Highlighted edges touching selected node
            for edge in &graph.edges {
                let is_out = edge.from_idx == selected_idx;
                let is_in = edge.to_idx == selected_idx;
                if !is_out && !is_in {
                    continue;
                }
                let n1 = &graph.nodes[edge.from_idx];
                let n2 = &graph.nodes[edge.to_idx];
                let col = if edge.is_tag_edge {
                    theme.tag_fg
                } else if is_out {
                    theme.accent
                } else {
                    theme.accent_secondary
                };
                ctx.draw(&CanvasLine {
                    x1: n1.x,
                    y1: n1.y,
                    x2: n2.x,
                    y2: n2.y,
                    color: col,
                });
            }
        });

    f.render_widget(canvas, chunks[0]);

    // Layer 2: Crisp terminal node dots + collision-free labels rendered cleanly over edges!
    if !graph.nodes.is_empty() && inner.width >= 8 && inner.height >= 4 {
        let buf = f.buffer_mut();
        let w = inner.width as usize;
        let h = inner.height as usize;
        let mut occupied = vec![vec![false; w]; h];

        let project = |wx: f64, wy: f64| -> Option<(usize, usize)> {
            let nx = (wx - x_bounds[0]) / (x_bounds[1] - x_bounds[0]).max(0.001);
            let ny = (y_bounds[1] - wy) / (y_bounds[1] - y_bounds[0]).max(0.001);
            if !(-0.02..=1.02).contains(&nx) || !(-0.02..=1.02).contains(&ny) {
                return None;
            }
            let cx = (nx * (w.saturating_sub(1)) as f64).round() as isize;
            let cy = (ny * (h.saturating_sub(1)) as f64).round() as isize;
            if cx >= 0 && cy >= 0 && (cx as usize) < w && (cy as usize) < h {
                Some((cx as usize, cy as usize))
            } else {
                None
            }
        };

        let mut projected: Vec<Option<(usize, usize)>> = Vec::with_capacity(graph.nodes.len());
        for node in &graph.nodes {
            let p = project(node.x, node.y);
            if let Some((cx, cy)) = p {
                occupied[cy][cx] = true;
            }
            projected.push(p);
        }

        // Render node markers first so every node has a clear visual anchor
        for (idx, node) in graph.nodes.iter().enumerate() {
            let Some((cx, cy)) = projected[idx] else {
                continue;
            };
            let is_sel = idx == selected_idx;
            let is_neighbor = neighbors.contains(&idx);
            let glyph = if is_sel {
                '◆'
            } else if node.is_tag_node {
                '♯'
            } else if node.is_center {
                '◎'
            } else if node.degree >= 4 {
                '◉'
            } else if node.is_orphan {
                '○'
            } else {
                '●'
            };

            let col = if is_sel {
                theme.warning
            } else if node.is_tag_node {
                theme.tag_fg
            } else if node.is_center {
                theme.accent
            } else if is_neighbor {
                branch_color(&theme, node.color_group)
            } else {
                // Obsidian focus dimming for unrelated nodes!
                theme.fg_muted
            };

            if let Some(cell) = buf.cell_mut((inner.x + cx as u16, inner.y + cy as u16)) {
                cell.set_char(glyph).set_style(
                    Style::default()
                        .fg(col)
                        .bg(theme.bg_panel)
                        .add_modifier(if is_sel || is_neighbor || node.is_center {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                );
            }
            app.register_click_region(
                Rect::new(inner.x + cx as u16, inner.y + cy as u16, 1, 1),
                ClickTarget::SelectGraphNode(idx),
            );
        }

        // Priority-ordered collision-free label placement!
        let mut order: Vec<usize> = (0..graph.nodes.len()).collect();
        order.sort_by_key(|&idx| {
            let n = &graph.nodes[idx];
            let prio = if idx == selected_idx {
                0usize
            } else if n.is_center {
                1
            } else if neighbors.contains(&idx) {
                2
            } else {
                3
            };
            (prio, usize::MAX - n.degree)
        });

        for idx in order {
            let Some((cx, cy)) = projected[idx] else {
                continue;
            };
            let node = &graph.nodes[idx];
            let is_sel = idx == selected_idx;
            let is_neighbor = neighbors.contains(&idx);
            let max_lbl = if is_sel || node.is_center { 32 } else if is_neighbor { 26 } else { 20 };
            let raw_lbl = truncate_chars(&node.label, max_lbl);
            // A one-cell margin on both sides keeps link lines from running into the text.
            let display = format!(" {} ", raw_lbl);
            let lw = UnicodeWidthStr::width(display.as_str()).max(1);

            // Try 4 non-overlapping label positions around (cx, cy): right, below, above, left
            let candidates: [(isize, isize); 4] = [
                (cx as isize + 1, cy as isize),
                (cx as isize - (lw as isize / 2), cy as isize + 1),
                (cx as isize - (lw as isize / 2), cy as isize - 1),
                (cx as isize - lw as isize, cy as isize),
            ];

            let mut chosen: Option<(usize, usize)> = None;
            for (lx, ly) in candidates {
                if ly < 0 || (ly as usize) >= h || lx < 0 || (lx as usize) + lw > w {
                    continue;
                }
                let lx_u = lx as usize;
                let ly_u = ly as usize;
                let collides = (lx_u..(lx_u + lw)).any(|x| occupied[ly_u][x]);
                if !collides {
                    chosen = Some((lx_u, ly_u));
                    break;
                }
            }

            // Always render selected node's label even if crowded!
            if chosen.is_none() && is_sel {
                let lx = (cx + 1).min(w.saturating_sub(lw));
                chosen = Some((lx, cy));
            }

            if let Some((lx, ly)) = chosen {
                for x in lx..(lx + lw).min(w) {
                    occupied[ly][x] = true;
                }
                let style = if is_sel {
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.warning)
                        .add_modifier(Modifier::BOLD)
                } else if node.is_tag_node {
                    Style::default().fg(theme.tag_fg).bg(theme.bg_panel)
                } else if node.is_center {
                    Style::default()
                        .fg(theme.accent)
                        .bg(theme.bg_panel)
                        .add_modifier(Modifier::BOLD)
                } else if is_neighbor {
                    Style::default()
                        .fg(theme.fg)
                        .bg(theme.bg_panel)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.fg_muted).bg(theme.bg_panel)
                };

                put_clipped_str(buf, inner, lx as i32, ly as i32, lw as u16, &display, style);
                app.register_click_region(
                    Rect::new(inner.x + lx as u16, inner.y + ly as u16, lw as u16, 1),
                    ClickTarget::SelectGraphNode(idx),
                );
            }
        }
    }

    // Right Inspector for Selected Node
    let inspector_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " Node Inspector ([o] open) ",
            app.theme.title_style(false),
        ));
    let insp_inner = inspector_block.inner(chunks[1]);

    let mut info_lines: Vec<Line<'static>> = Vec::new();
    let mut click_links: Vec<(usize, ClickTarget)> = Vec::new();

    if let Some(node) = graph.nodes.get(selected_idx) {
        let icon = if node.is_tag_node { "♯" } else { "◈" };
        info_lines.push(Line::from(Span::styled(
            format!(" {} {}", icon, node.label),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        info_lines.push(Line::from(Span::styled(
            format!("   {}  [{}]", node.rel_path, node.folder),
            Style::default().fg(app.theme.fg_muted),
        )));
        info_lines.push(Line::from(vec![
            Span::styled(
                format!("   ↑ {} out", node.out_degree),
                Style::default().fg(app.theme.accent),
            ),
            Span::styled("  ·  ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!("↓ {} in", node.in_degree),
                Style::default().fg(app.theme.accent_secondary),
            ),
            Span::styled(
                format!("  ({} total)", node.degree),
                Style::default().fg(app.theme.success),
            ),
        ]));
        info_lines.push(Line::from(""));

        if node.is_tag_node {
            let tag_name = node.label.trim_start_matches('#');
            info_lines.push(Line::from(Span::styled(
                " Tagged Notes:",
                Style::default()
                    .fg(app.theme.fg_dim)
                    .add_modifier(Modifier::BOLD),
            )));
            for (rel, n) in &app.vault.notes {
                if n.tags.iter().any(|t| t == tag_name) {
                    let line_idx = info_lines.len();
                    info_lines.push(Line::from(Span::styled(
                        format!("   ◈ {}", n.stem),
                        Style::default().fg(app.theme.wikilink),
                    )));
                    click_links.push((line_idx, ClickTarget::OpenFile(rel.clone())));
                }
            }
        } else {
            if let Some(note) = app.vault.notes.get(&node.rel_path) {
                if !note.tags.is_empty() {
                    info_lines.push(Line::from(Span::styled(
                        format!(" ♯{}", note.tags.join(" ♯")),
                        Style::default().fg(app.theme.tag_fg),
                    )));
                    info_lines.push(Line::from(""));
                }
                if !note.wikilinks.is_empty() {
                    info_lines.push(Line::from(Span::styled(
                        format!(" Outgoing Links ({}):", note.wikilinks.len()),
                        Style::default()
                            .fg(app.theme.fg_dim)
                            .add_modifier(Modifier::BOLD),
                    )));
                    for wl in note.wikilinks.iter().take(6) {
                        let line_idx = info_lines.len();
                        info_lines.push(Line::from(Span::styled(
                            format!("   → {}", wl.display_text()),
                            Style::default().fg(app.theme.wikilink),
                        )));
                        click_links.push((
                            line_idx,
                            ClickTarget::FollowWikiLink {
                                target: wl.target.clone(),
                                subpath: wl.subpath.clone(),
                            },
                        ));
                    }
                }
            }
            if let Some(bls) = app.vault.backlinks.get(&node.rel_path) {
                info_lines.push(Line::from(""));
                info_lines.push(Line::from(Span::styled(
                    format!(" Incoming Backlinks ({}):", bls.len()),
                    Style::default()
                        .fg(app.theme.fg_dim)
                        .add_modifier(Modifier::BOLD),
                )));
                for b in bls.iter().take(6) {
                    let line_idx = info_lines.len();
                    info_lines.push(Line::from(Span::styled(
                        format!("   ↩ {}", b.source_title),
                        Style::default().fg(app.theme.accent_secondary),
                    )));
                    click_links.push((line_idx, ClickTarget::OpenFile(b.source_rel_path.clone())));
                }
            }
        }

        // Folder Color Legend
        if !graph.folder_groups.is_empty() {
            info_lines.push(Line::from(""));
            info_lines.push(Line::from(Span::styled(
                " Folder Groups:",
                Style::default()
                    .fg(app.theme.fg_dim)
                    .add_modifier(Modifier::BOLD),
            )));
            for (g_idx, grp) in graph.folder_groups.iter().take(5).enumerate() {
                info_lines.push(Line::from(vec![
                    Span::styled("   ● ", Style::default().fg(branch_color(&app.theme, g_idx))),
                    Span::styled(grp.clone(), Style::default().fg(app.theme.fg_dim)),
                ]));
            }
        }
    }

    let inspector = Paragraph::new(info_lines)
        .wrap(Wrap { trim: false })
        .block(inspector_block);
    f.render_widget(inspector, chunks[1]);

    for (line_idx, target) in click_links {
        if (line_idx as u16) < insp_inner.height {
            app.register_click_region(
                Rect::new(insp_inner.x, insp_inner.y + line_idx as u16, insp_inner.width, 1),
                target,
            );
        }
    }
}

/// Edge indices of a breadth-first spanning forest: from the center note (then the most-linked
/// note of every other cluster), each note keeps just the link it was first reached by.
fn graph_skeleton(graph: &crate::mindmap::graph::KnowledgeGraph) -> std::collections::HashSet<usize> {
    let n = graph.nodes.len();
    let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (ei, e) in graph.edges.iter().enumerate() {
        adj[e.from_idx].push((e.to_idx, ei));
        adj[e.to_idx].push((e.from_idx, ei));
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (!graph.nodes[i].is_center, usize::MAX - graph.nodes[i].degree));
    let mut seen = vec![false; n];
    let mut keep = std::collections::HashSet::new();
    for start in order {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(u) = queue.pop_front() {
            for &(v, ei) in &adj[u] {
                if !seen[v] {
                    seen[v] = true;
                    keep.insert(ei);
                    queue.push_back(v);
                }
            }
        }
    }
    keep
}

// ============================================================================
// 3. OBSIDIAN .CANVAS SPATIAL BOARD (Crisp Box-Drawn Cards + Routed Edges)
// ============================================================================

fn draw_canvas_board(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let Some((rel, doc)) = &app.active_canvas else {
        let empty = Paragraph::new(
            "\n  No Obsidian .canvas file found in vault.\n  Press [N] to create an interactive spatial .canvas board!",
        )
        .style(Style::default().fg(app.theme.fg_muted))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(true))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(" Obsidian .canvas "),
        );
        f.render_widget(empty, area);
        return;
    };

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(73), Constraint::Percentage(27)])
        .split(area);

    let sel_idx = app
        .canvas_selected_node
        .min(doc.nodes.len().saturating_sub(1));

    let link_status = if let Some(src) = app.canvas_link_source {
        let src_name = doc
            .nodes
            .get(src)
            .map(|n| n.display_title())
            .unwrap_or_else(|| "card".to_string());
        format!(" · LINKING FROM '{}' (select target & press [c])", src_name)
    } else {
        String::new()
    };

    let board_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(
                " ❖ Canvas: {} ({} cards, {} edges){} ",
                rel,
                doc.nodes.len(),
                doc.edges.len(),
                link_status
            ),
            app.theme.title_style(true),
        ))
        .title_bottom(Span::styled(
            format!(
                " Zoom {:.0}% · [+/-] Zoom · [w/a/s/d] Pan · [0] Fit · [HJKL] Move Card · [A] Add Note ",
                app.canvas_zoom * 100.0
            ),
            Style::default().fg(app.theme.fg_muted),
        ));
    let inner = board_block.inner(chunks[0]);
    app.register_copy_pane(inner, true);
    f.render_widget(board_block, chunks[0]);

    if inner.width >= 10 && inner.height >= 6 && !doc.nodes.is_empty() {
        let (b_min_x, b_max_x, b_min_y, b_max_y) = doc.bounds();
        let world_cx = (b_min_x + b_max_x) / 2.0 + app.canvas_pan.0;
        let world_cy = (b_min_y + b_max_y) / 2.0 + app.canvas_pan.1;

        let span_x = (b_max_x - b_min_x).max(300.0);
        let span_y = (b_max_y - b_min_y).max(200.0);

        // Fit whole board preserving ~2:1 terminal cell aspect ratio
        let scale_x = (inner.width as f64 / span_x) * app.canvas_zoom;
        let scale_y = (inner.height as f64 / span_y) * app.canvas_zoom;
        let base_scale = scale_x.min(scale_y * 2.0).max(0.01);
        let sx = base_scale;
        let sy = base_scale * 0.52;

        let proj_x = |wx: f64| -> i32 {
            ((wx - world_cx) * sx + inner.width as f64 / 2.0).round() as i32
        };
        let proj_y = |wy: f64| -> i32 {
            ((wy - world_cy) * sy + inner.height as f64 / 2.0).round() as i32
        };

        // Precompute projected virtual rectangles for every card
        let mut card_rects: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(doc.nodes.len());
        for n in &doc.nodes {
            let x1 = proj_x(n.x as f64);
            let y1 = proj_y(n.y as f64);
            let raw_w = ((n.width.max(60) as f64) * sx).round() as i32;
            let raw_h = ((n.height.max(40) as f64) * sy).round() as i32;
            let w = if n.node_type == "group" {
                raw_w.max(18)
            } else {
                raw_w.clamp(14, (inner.width as i32).saturating_sub(2).max(14))
            };
            let h = if n.node_type == "group" {
                raw_h.max(6)
            } else {
                raw_h.clamp(4, (inner.height as i32).saturating_sub(2).max(4))
            };
            card_rects.push((x1, y1, w, h));
        }

        let node_by_id: HashMap<&str, usize> = doc
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();

        let buf = f.buffer_mut();
        let box_chars = app.config.border_style.table_chars();

        // Layer 1: Group background frames
        for (idx, n) in doc.nodes.iter().enumerate() {
            if n.node_type != "group" {
                continue;
            }
            let (rx, ry, rw, rh) = card_rects[idx];
            let is_sel = idx == sel_idx;
            let col = if is_sel {
                app.theme.warning
            } else {
                canvas_obsidian_color(&app.theme, n.color.as_deref(), "group")
            };
            draw_clipped_box(
                buf,
                inner,
                rx,
                ry,
                rw,
                rh,
                box_chars,
                Style::default().fg(col).bg(app.theme.bg_panel),
                Style::default().bg(app.theme.bg_panel),
            );
            put_clipped_str(
                buf,
                inner,
                rx + 2,
                ry,
                (rw - 4).max(0) as u16,
                &format!(" {} ", n.display_title()),
                Style::default()
                    .fg(col)
                    .bg(app.theme.bg_panel)
                    .add_modifier(Modifier::BOLD),
            );
        }

        // Layer 2: Crisp orthogonal routed edges with arrowheads & midpoint labels
        let mut edge_grid = ConnectorGrid::new();
        let mut edge_arrows: Vec<(i32, i32, char, Color)> = Vec::new();
        let mut edge_labels: Vec<(i32, i32, String, Color)> = Vec::new();

        for edge in &doc.edges {
            let (Some(&fi), Some(&ti)) = (
                node_by_id.get(edge.from_node.as_str()),
                node_by_id.get(edge.to_node.as_str()),
            ) else {
                continue;
            };
            let touches_sel = fi == sel_idx || ti == sel_idx;
            let col = if touches_sel {
                app.theme.accent
            } else {
                app.theme.accent_secondary
            };

            let (fx, fy, fw, fh) = card_rects[fi];
            let (tx, ty, tw, th) = card_rects[ti];

            let from_side = edge.from_side.as_deref().unwrap_or("right");
            let to_side = edge.to_side.as_deref().unwrap_or("left");

            let (ax1, ay1) = rect_anchor(fx, fy, fw, fh, from_side);
            let (ax2, ay2) = rect_anchor(tx, ty, tw, th, to_side);

            let (ex1, ey1) = step_outward(ax1, ay1, from_side);
            let (ex2, ey2) = step_outward(ax2, ay2, to_side);

            if matches!(from_side, "left" | "right") {
                let mid_x = (ex1 + ex2) / 2;
                edge_grid.add_h_seg(ex1, mid_x, ey1, col);
                edge_grid.add_v_seg(mid_x, ey1, ey2, col);
                edge_grid.add_h_seg(mid_x, ex2, ey2, col);
            } else {
                let mid_y = (ey1 + ey2) / 2;
                edge_grid.add_v_seg(ex1, ey1, mid_y, col);
                edge_grid.add_h_seg(ex1, ex2, mid_y, col);
                edge_grid.add_v_seg(ex2, mid_y, ey2, col);
            }

            let arrow = match to_side {
                "left" => '▶',
                "right" => '◀',
                "top" => '▼',
                "bottom" => '▲',
                _ => '▶',
            };
            edge_arrows.push((ex2, ey2, arrow, col));

            if let Some(lbl) = &edge.label {
                let trimmed = lbl.trim();
                if !trimmed.is_empty() {
                    edge_labels.push(((ex1 + ex2) / 2, (ey1 + ey2) / 2, trimmed.to_string(), col));
                }
            }
        }

        edge_grid.render(buf, inner, 0, 0);
        for (ex, ey, ch, col) in edge_arrows {
            if ex >= 0 && ey >= 0 && (ex as u16) < inner.width && (ey as u16) < inner.height {
                if let Some(cell) = buf.cell_mut((inner.x + ex as u16, inner.y + ey as u16)) {
                    cell.set_char(ch)
                        .set_style(Style::default().fg(col).add_modifier(Modifier::BOLD));
                }
            }
        }

        // Layer 2.5: Edge label pills rendered only if they fit cleanly in open space (never clipped by cards!)
        let non_group_rects: Vec<(i32, i32, i32, i32)> = doc
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.node_type != "group")
            .map(|(i, _)| card_rects[i])
            .collect();

        for (mx, my, lbl, col) in edge_labels {
            let pill = format!(" {} ", truncate_chars(&lbl, 14));
            let pw = UnicodeWidthStr::width(pill.as_str()) as i32;
            let lx = mx - pw / 2;
            let hits_card = non_group_rects.iter().any(|&(rx, ry, rw, rh)| {
                my >= ry && my < ry + rh && lx < rx + rw && lx + pw > rx
            });
            if !hits_card {
                put_clipped_str(
                    buf,
                    inner,
                    lx,
                    my,
                    pw as u16,
                    &pill,
                    Style::default()
                        .fg(col)
                        .bg(app.theme.bg_panel)
                        .add_modifier(Modifier::BOLD),
                );
            }
        }

        // Layer 3: Crisp Unicode Box-Drawn Cards with wrapped, cleanly clipped text!
        for (idx, n) in doc.nodes.iter().enumerate() {
            if n.node_type == "group" {
                continue;
            }
            let (rx, ry, rw, rh) = card_rects[idx];
            if rx + rw <= 0 || rx >= inner.width as i32 || ry + rh <= 0 || ry >= inner.height as i32 {
                continue;
            }

            let is_sel = idx == sel_idx;
            let is_link_src = app.canvas_link_source == Some(idx);
            let card_col = if is_link_src {
                app.theme.success
            } else if is_sel {
                app.theme.warning
            } else {
                canvas_obsidian_color(&app.theme, n.color.as_deref(), &n.node_type)
            };

            let fill_bg = if is_sel {
                app.theme.bg_selection
            } else {
                app.theme.bg_elevated
            };
            let border_st = Style::default()
                .fg(card_col)
                .bg(fill_bg)
                .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() });
            let fill_st = Style::default().fg(app.theme.fg).bg(fill_bg);

            draw_clipped_box(buf, inner, rx, ry, rw, rh, box_chars, border_st, fill_st);

            // Register exact visible click rect
            let vx1 = rx.max(0) as u16;
            let vy1 = ry.max(0) as u16;
            let vx2 = (rx + rw).min(inner.width as i32).max(0) as u16;
            let vy2 = (ry + rh).min(inner.height as i32).max(0) as u16;
            if vx2 > vx1 && vy2 > vy1 {
                app.register_click_region(
                    Rect::new(inner.x + vx1, inner.y + vy1, vx2 - vx1, vy2 - vy1),
                    ClickTarget::SelectCanvasNode(idx),
                );
            }

            // Card title header
            let icon = match n.node_type.as_str() {
                "file" => "◈ ",
                "link" => "⌘ ",
                _ => "▤ ",
            };
            let inner_w = (rw - 2).max(1) as usize;
            let title_text = truncate_chars(&format!("{}{}", icon, n.display_title()), inner_w);
            put_clipped_str(
                buf,
                inner,
                rx + 1,
                ry + 1,
                inner_w as u16,
                &title_text,
                Style::default()
                    .fg(card_col)
                    .bg(fill_bg)
                    .add_modifier(Modifier::BOLD),
            );

            // Body lines clipped strictly inside card bounds
            let body = canvas_preview_body(n, app);
            if rh >= 5 && !body.is_empty() {
                // Subtle horizontal divider under title
                for dx in 1..(rw - 1) {
                    let px = rx + dx;
                    let py = ry + 2;
                    if px >= 0
                        && py >= 0
                        && (px as u16) < inner.width
                        && (py as u16) < inner.height
                    {
                        if let Some(cell) = buf.cell_mut((inner.x + px as u16, inner.y + py as u16)) {
                            cell.set_char('─')
                                .set_style(Style::default().fg(app.theme.border).bg(fill_bg));
                        }
                    }
                }
                let max_body_rows = (rh - 4).max(0) as usize;
                let wrapped = wrap_lines(&body, inner_w, max_body_rows);
                for (row_off, line) in wrapped.into_iter().enumerate() {
                    put_clipped_str(
                        buf,
                        inner,
                        rx + 1,
                        ry + 3 + row_off as i32,
                        inner_w as u16,
                        &line,
                        Style::default().fg(app.theme.fg_dim).bg(fill_bg),
                    );
                }
            } else if rh >= 4 && !body.is_empty() {
                let first = truncate_chars(&body[0], inner_w);
                put_clipped_str(
                    buf,
                    inner,
                    rx + 1,
                    ry + 2,
                    inner_w as u16,
                    &first,
                    Style::default().fg(app.theme.fg_dim).bg(fill_bg),
                );
            }
        }
    }

    // Right Card Inspector
    let mut lines = Vec::new();
    if let Some(node) = doc.nodes.get(sel_idx) {
        lines.push(Line::from(Span::styled(
            format!(" [{}] {}", node.node_type.to_uppercase(), node.display_title()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            format!(" Pos: ({}, {})  {}×{}", node.x, node.y, node.width, node.height),
            Style::default().fg(app.theme.fg_muted),
        )));
        lines.push(Line::from(""));
        if let Some(txt) = &node.text {
            for l in txt.lines() {
                lines.push(Line::from(Span::styled(
                    format!(" {}", l),
                    Style::default().fg(app.theme.fg),
                )));
            }
        }
        if let Some(file) = &node.file {
            lines.push(Line::from(Span::styled(
                format!(" Linked File: {}", file),
                Style::default().fg(app.theme.wikilink),
            )));
            lines.push(Line::from(Span::styled(
                " Press Enter (or click again) to open!",
                Style::default().fg(app.theme.success),
            )));
        }
        if let Some(url) = &node.url {
            lines.push(Line::from(Span::styled(
                format!(" URL: {}", url),
                Style::default().fg(app.theme.wikilink),
            )));
        }

        // Show edges connected to this card
        let connected: Vec<String> = doc
            .edges
            .iter()
            .filter_map(|e| {
                if e.from_node == node.id {
                    let target = doc
                        .nodes
                        .iter()
                        .find(|n| n.id == e.to_node)
                        .map(|n| n.display_title())
                        .unwrap_or_else(|| e.to_node.clone());
                    let lbl = e
                        .label
                        .as_deref()
                        .map(|l| format!(" ({})", l))
                        .unwrap_or_default();
                    Some(format!("   → {}{}", target, lbl))
                } else if e.to_node == node.id {
                    let src = doc
                        .nodes
                        .iter()
                        .find(|n| n.id == e.from_node)
                        .map(|n| n.display_title())
                        .unwrap_or_else(|| e.from_node.clone());
                    let lbl = e
                        .label
                        .as_deref()
                        .map(|l| format!(" ({})", l))
                        .unwrap_or_default();
                    Some(format!("   ← {}{}", src, lbl))
                } else {
                    None
                }
            })
            .collect();

        if !connected.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                " Connections:",
                Style::default()
                    .fg(app.theme.fg_dim)
                    .add_modifier(Modifier::BOLD),
            )));
            for c in connected {
                lines.push(Line::from(Span::styled(
                    c,
                    Style::default().fg(app.theme.accent_secondary),
                )));
            }
        }
    }
    let inspector = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(false))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(" Card Inspector ", app.theme.title_style(false))),
        );
    f.render_widget(inspector, chunks[1]);
}

fn canvas_preview_body(n: &CanvasNode, app: &App) -> Vec<String> {
    if n.node_type == "file" {
        if let Some(f) = &n.file {
            if let Some(resolved) = app.vault.resolve_link_target(f) {
                if let Some(note) = app.vault.notes.get(&resolved) {
                    let mut out = Vec::new();
                    if !note.tags.is_empty() {
                        out.push(format!("#{}", note.tags.join(" #")));
                    }
                    out.push(format!("{} words · {} links", note.word_count, note.wikilinks.len()));
                    return out;
                }
            }
        }
    }
    n.body_lines()
}

fn rect_anchor(x: i32, y: i32, w: i32, h: i32, side: &str) -> (i32, i32) {
    match side {
        "top" => (x + w / 2, y),
        "bottom" => (x + w / 2, y + h - 1),
        "left" => (x, y + h / 2),
        _ => (x + w - 1, y + h / 2),
    }
}

fn step_outward(x: i32, y: i32, side: &str) -> (i32, i32) {
    match side {
        "top" => (x, y - 1),
        "bottom" => (x, y + 1),
        "left" => (x - 1, y),
        _ => (x + 1, y),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_clipped_box(
    buf: &mut Buffer,
    inner: Rect,
    rx: i32,
    ry: i32,
    rw: i32,
    rh: i32,
    chars: crate::theme::TableBoxChars,
    border_style: Style,
    fill_style: Style,
) {
    let view_w = inner.width as i32;
    let view_h = inner.height as i32;
    for dy in 0..rh {
        let py = ry + dy;
        if py < 0 || py >= view_h {
            continue;
        }
        for dx in 0..rw {
            let px = rx + dx;
            if px < 0 || px >= view_w {
                continue;
            }
            let (ch, st) = if dy == 0 {
                if dx == 0 {
                    (chars.top_left, border_style)
                } else if dx == rw - 1 {
                    (chars.top_right, border_style)
                } else {
                    (chars.horiz, border_style)
                }
            } else if dy == rh - 1 {
                if dx == 0 {
                    (chars.bot_left, border_style)
                } else if dx == rw - 1 {
                    (chars.bot_right, border_style)
                } else {
                    (chars.horiz, border_style)
                }
            } else if dx == 0 || dx == rw - 1 {
                (chars.vert, border_style)
            } else {
                (' ', fill_style)
            };
            if let Some(cell) = buf.cell_mut((inner.x + px as u16, inner.y + py as u16)) {
                cell.set_char(ch).set_style(st);
            }
        }
    }
}

fn put_clipped_str(
    buf: &mut Buffer,
    inner: Rect,
    start_rx: i32,
    ry: i32,
    max_width: u16,
    text: &str,
    style: Style,
) {
    if ry < 0 || ry >= inner.height as i32 || max_width == 0 {
        return;
    }
    let view_w = inner.width as i32;
    let mut col = 0i32;
    for ch in text.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1) as i32;
        if col + cw > max_width as i32 {
            break;
        }
        let rx = start_rx + col;
        if rx >= 0 && rx < view_w {
            if let Some(cell) = buf.cell_mut((inner.x + rx as u16, inner.y + ry as u16)) {
                cell.set_char(ch).set_style(style);
            }
        }
        col += cw;
    }
}

fn wrap_lines(lines: &[String], max_w: usize, max_rows: usize) -> Vec<String> {
    let mut out = Vec::new();
    if max_w == 0 || max_rows == 0 {
        return out;
    }
    for raw in lines {
        let mut current = String::new();
        for word in raw.split_whitespace() {
            if current.is_empty() {
                current = truncate_chars(word, max_w);
            } else if current.chars().count() + 1 + word.chars().count() <= max_w {
                current.push(' ');
                current.push_str(word);
            } else {
                out.push(current);
                if out.len() >= max_rows {
                    return out;
                }
                current = truncate_chars(word, max_w);
            }
        }
        if !current.is_empty() {
            out.push(current);
            if out.len() >= max_rows {
                return out;
            }
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else if max_chars == 1 {
        "…".to_string()
    } else {
        let mut out: String = chars[..max_chars - 1].iter().collect();
        out.push('…');
        out
    }
}

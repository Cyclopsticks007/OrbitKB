use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};

use crate::app::{App, ClickTarget};
use crate::base::{BaseViewKind, EvaluatedBaseView};
use unicode_width::UnicodeWidthStr;

pub fn draw_bases_tab(f: &mut Frame, area: Rect, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(24), Constraint::Percentage(76)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();
    let base_files = app.vault.base_files();

    // Left Sidebar: `.base` files in vault
    let items: Vec<ListItem> = if base_files.is_empty() {
        vec![ListItem::new(" No .base files yet.\n Press [n] to create one!")]
    } else {
        base_files
            .iter()
            .map(|bf| {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!(" {} ", icons.base_db),
                        Style::default().fg(app.theme.accent_secondary),
                    ),
                    Span::styled(bf.stem.clone(), Style::default().fg(app.theme.fg)),
                ]))
            })
            .collect()
    };

    let mut list_state = ListState::default();
    if !base_files.is_empty() {
        list_state.select(Some(app.selected_base_idx.min(base_files.len() - 1)));
    }

    let sidebar_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " Obsidian Bases (Click / [ ]) ",
            app.theme.title_style(false),
        ));
    let sb_inner = sidebar_block.inner(chunks[0]);
    app.register_copy_pane(sb_inner, false);
    if chunks[1].width > 2 && chunks[1].height > 4 {
        app.register_copy_pane(
            Rect::new(
                chunks[1].x + 1,
                chunks[1].y + 3,
                chunks[1].width.saturating_sub(2),
                chunks[1].height.saturating_sub(4),
            ),
            true,
        );
    }

    let sidebar = List::new(items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .block(sidebar_block);
    f.render_stateful_widget(sidebar, chunks[0], &mut list_state);

    let sb_off = list_state.offset();
    for vis_y in 0..sb_inner.height as usize {
        let idx = sb_off + vis_y;
        if idx < base_files.len() {
            app.register_click_region(
                Rect::new(sb_inner.x, sb_inner.y + vis_y as u16, sb_inner.width, 1),
                ClickTarget::SelectBaseFile(idx),
            );
        }
    }

    // Main Pane: Evaluated Base View
    let Some(ev) = &app.evaluated_base else {
        let empty = Paragraph::new(
            "\n  No Obsidian .base file selected.\n  Press [n] to create a new .base database over your YAML note properties!",
        )
        .style(Style::default().fg(app.theme.fg_muted))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(true))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(" Base View "),
        );
        f.render_widget(empty, chunks[1]);
        return;
    };

    let right_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(chunks[1]);

    // Top View Switcher Header (with clickable View tabs & Layout pill!)
    let mut view_pills: Vec<Span<'static>> = vec![Span::raw(" ")];
    let mut cur_x = right_split[0].x + 2;
    let bar_y = right_split[0].y + 1;

    if let Some((_, spec)) = &app.active_base_spec {
        for (idx, v) in spec.views.iter().enumerate() {
            let active = idx == app.base_view_idx;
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
            let lbl = format!(" {} ", v.name);
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            app.register_click_region(
                Rect::new(cur_x, bar_y, w, 1),
                ClickTarget::SelectBaseView(idx),
            );
            cur_x = cur_x.saturating_add(w + 1);
            view_pills.push(Span::styled(lbl, st));
            view_pills.push(Span::raw(" "));
        }
    }
    let layout_lbl = format!(" Layout [v]: {} ", ev.kind.label());
    let lw = UnicodeWidthStr::width(layout_lbl.as_str()) as u16;
    app.register_click_region(
        Rect::new(cur_x + 2, bar_y, lw, 1),
        ClickTarget::CycleBaseLayout,
    );
    view_pills.push(Span::styled(" │", Style::default().fg(app.theme.fg_muted)));
    view_pills.push(Span::styled(
        layout_lbl,
        Style::default()
            .fg(app.theme.accent)
            .bg(app.theme.bg_elevated),
    ));
    view_pills.push(Span::styled(
        format!(" │ {} rows · Click row to open note", ev.rows.len()),
        Style::default().fg(app.theme.fg_muted),
    ));

    let view_bar = Paragraph::new(Line::from(view_pills)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel)),
    );
    f.render_widget(view_bar, right_split[0]);

    match ev.kind {
        BaseViewKind::Table => draw_base_table_mode(f, right_split[1], app, ev),
        BaseViewKind::Cards => draw_base_cards_mode(f, right_split[1], app, ev),
        BaseViewKind::Kanban => draw_base_kanban_mode(f, right_split[1], app, ev),
        BaseViewKind::List => draw_base_list_mode(f, right_split[1], app, ev),
    }
}

fn draw_base_table_mode(f: &mut Frame, area: Rect, app: &App, ev: &EvaluatedBaseView) {
    let border_type = app.config.border_style.to_border_type();
    let cols = ev.headers.len().max(1);
    let constraints: Vec<Constraint> = (0..cols)
        .map(|i| {
            if i == 0 {
                Constraint::Percentage((34 / cols.max(1) as u16).max(24))
            } else {
                Constraint::Percentage((66 / cols.saturating_sub(1).max(1) as u16).max(12))
            }
        })
        .collect();

    let header_cells = ev.headers.iter().map(|h| {
        Cell::from(format!(" {} ", h)).style(
            Style::default()
                .fg(app.theme.table_header_fg)
                .bg(app.theme.table_header_bg)
                .add_modifier(Modifier::BOLD),
        )
    });
    let header = Row::new(header_cells).height(1);

    let mut rows: Vec<Row> = ev
        .rows
        .iter()
        .enumerate()
        .map(|(idx, r)| {
            let bg = if idx % 2 == 1 {
                app.theme.table_alt_bg
            } else {
                app.theme.bg_panel
            };
            let cells = r.cells.iter().enumerate().map(|(c_idx, val)| {
                let fg = if c_idx == 0 {
                    app.theme.wikilink
                } else {
                    app.theme.fg
                };
                Cell::from(format!(" {} ", val)).style(Style::default().fg(fg).bg(bg))
            });
            Row::new(cells).height(1)
        })
        .collect();

    if let Some(summary) = &ev.summary_row {
        let scells = summary.iter().map(|s| {
            Cell::from(format!(" {} ", s)).style(
                Style::default()
                    .fg(app.theme.success)
                    .bg(app.theme.bg_elevated)
                    .add_modifier(Modifier::BOLD),
            )
        });
        rows.push(Row::new(scells).height(1));
    }

    let mut tstate = TableState::default();
    if !ev.rows.is_empty() {
        tstate.select(Some(app.base_row_cursor.min(ev.rows.len() - 1)));
    }

    let tbl_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" {} — Table View ", ev.view_name),
            app.theme.title_style(true),
        ));
    let tbl_inner = tbl_block.inner(area);

    let table = Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .block(tbl_block);
    f.render_stateful_widget(table, area, &mut tstate);

    // Row 0 of `tbl_inner` is the header; data rows start at `tbl_inner.y + 1`
    let row_off = tstate.offset();
    for vis_r in 0..tbl_inner.height.saturating_sub(1) as usize {
        let idx = row_off + vis_r;
        if idx < ev.rows.len() {
            app.register_click_region(
                Rect::new(
                    tbl_inner.x,
                    tbl_inner.y + 1 + vis_r as u16,
                    tbl_inner.width,
                    1,
                ),
                ClickTarget::OpenBaseRow(idx),
            );
        }
    }
}

fn draw_base_cards_mode(f: &mut Frame, area: Rect, app: &App, ev: &EvaluatedBaseView) {
    let border_type = app.config.border_style.to_border_type();
    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" {} — Cards Gallery ", ev.view_name),
            app.theme.title_style(true),
        ));
    let inner = outer.inner(area);
    f.render_widget(outer, area);

    if ev.rows.is_empty() {
        return;
    }

    let cols = if inner.width >= 96 { 3usize } else { 2usize };
    let card_h = 6u16;
    let max_visible_rows = (inner.height / card_h).max(1) as usize;
    let selected_row_band = app.base_row_cursor / cols;
    let start_band = selected_row_band.saturating_sub(max_visible_rows.saturating_sub(1));

    let v_constraints: Vec<Constraint> = (0..max_visible_rows)
        .map(|_| Constraint::Length(card_h))
        .collect();
    let row_rects = Layout::default()
        .direction(Direction::Vertical)
        .constraints(v_constraints)
        .split(inner);

    for (band_offset, row_rect) in row_rects.iter().enumerate() {
        let band = start_band + band_offset;
        let h_constraints: Vec<Constraint> = (0..cols)
            .map(|_| Constraint::Percentage((100 / cols) as u16))
            .collect();
        let col_rects = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(h_constraints)
            .split(*row_rect);

        for c in 0..cols {
            let item_idx = band * cols + c;
            let Some(row) = ev.rows.get(item_idx) else {
                continue;
            };
            let is_sel = item_idx == app.base_row_cursor;
            let mut card_lines = Vec::new();
            for (h_idx, header_name) in ev.headers.iter().enumerate().skip(1).take(3) {
                let val = row.cells.get(h_idx).map(|s| s.as_str()).unwrap_or("");
                card_lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {}: ", header_name),
                        Style::default().fg(app.theme.fg_muted),
                    ),
                    Span::styled(val.to_string(), Style::default().fg(app.theme.fg)),
                ]));
            }
            let card = Paragraph::new(card_lines)
                .wrap(Wrap { trim: true })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(if is_sel {
                            Style::default().fg(app.theme.accent)
                        } else {
                            Style::default().fg(app.theme.border)
                        })
                        .style(Style::default().bg(if is_sel {
                            app.theme.bg_selection
                        } else {
                            app.theme.bg_elevated
                        }))
                        .title(Span::styled(
                            format!(" ◈ {} ", row.title),
                            Style::default()
                                .fg(if is_sel {
                                    app.theme.accent
                                } else {
                                    app.theme.wikilink
                                })
                                .add_modifier(Modifier::BOLD),
                        )),
                );
            app.register_click_region(col_rects[c], ClickTarget::OpenBaseRow(item_idx));
            f.render_widget(card, col_rects[c]);
        }
    }
}

fn draw_base_kanban_mode(f: &mut Frame, area: Rect, app: &App, ev: &EvaluatedBaseView) {
    let border_type = app.config.border_style.to_border_type();
    if ev.groups.is_empty() {
        return;
    }

    let lane_count = ev.groups.len().min(5);
    let constraints: Vec<Constraint> = (0..lane_count)
        .map(|_| Constraint::Percentage((100 / lane_count) as u16))
        .collect();
    let lanes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(constraints)
        .split(area);

    for (l_idx, (group_name, row_indices)) in ev.groups.iter().take(lane_count).enumerate() {
        let mut lines: Vec<Line<'static>> = Vec::new();
        for &r_idx in row_indices {
            let row = &ev.rows[r_idx];
            let is_sel = r_idx == app.base_row_cursor;
            let title_style = if is_sel {
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(app.theme.wikilink)
                    .add_modifier(Modifier::BOLD)
            };
            lines.push(Line::from(vec![
                Span::styled(if is_sel { " ▸ " } else { " • " }, Style::default().fg(app.theme.accent)),
                Span::styled(format!(" {} ", row.title), title_style),
            ]));
            if let Some(sub) = row.cells.get(1).filter(|s| !s.is_empty()) {
                lines.push(Line::from(Span::styled(
                    format!("     {}", sub),
                    Style::default().fg(app.theme.fg_dim),
                )));
            }
            lines.push(Line::from(""));
        }

        let lane_block = Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(true))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    format!(" {} ({}) ", group_name, row_indices.len()),
                    Style::default()
                        .fg(app.theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                )),
        );
        f.render_widget(lane_block, lanes[l_idx]);
    }
}

fn draw_base_list_mode(f: &mut Frame, area: Rect, app: &App, ev: &EvaluatedBaseView) {
    let border_type = app.config.border_style.to_border_type();
    let mut lines = Vec::new();
    for (group_name, indices) in &ev.groups {
        lines.push(Line::from(Span::styled(
            format!(" ▾ {} ({})", group_name, indices.len()),
            Style::default()
                .fg(app.theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        )));
        for &idx in indices {
            let r = &ev.rows[idx];
            let is_sel = idx == app.base_row_cursor;
            let meta = r
                .cells
                .iter()
                .skip(1)
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join("  ·  ");
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    format!(" {} ", r.title),
                    if is_sel {
                        Style::default()
                            .fg(app.theme.bg)
                            .bg(app.theme.accent)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(app.theme.wikilink)
                    },
                ),
                Span::styled(
                    format!("   {}", meta),
                    Style::default().fg(app.theme.fg_muted),
                ),
            ]));
        }
        lines.push(Line::from(""));
    }

    let p = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(true))
            .style(Style::default().bg(app.theme.bg_panel))
            .title(Span::styled(
                format!(" {} — Grouped List ", ev.view_name),
                app.theme.title_style(true),
            )),
    );
    f.render_widget(p, area);
}

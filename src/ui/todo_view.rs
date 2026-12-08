use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ClickTarget};
use crate::todo::{TodoAction, TodoDoc, TodoFilter, format_todo_timestamp};

pub fn draw_todos_tab(f: &mut Frame, area: Rect, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(25), Constraint::Percentage(75)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();

    // Left Sidebar: All Vault Todos + individual `.todo` lists
    let (all_done, all_total) = app.todo_docs.iter().fold((0, 0), |(d, t), (_, doc)| {
        let (dd, tt) = doc.counts();
        (d + dd, t + tt)
    });

    let mut sidebar_items: Vec<ListItem> = Vec::with_capacity(app.todo_docs.len() + 1);
    sidebar_items.push(ListItem::new(Line::from(vec![
        Span::styled(" ★ ", Style::default().fg(app.theme.warning)),
        Span::styled(
            "All Vault Todos",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" ({}/{})", all_done, all_total),
            Style::default().fg(app.theme.fg_muted),
        ),
    ])));

    for (_, doc) in &app.todo_docs {
        let (done, total) = doc.counts();
        let all_complete = total > 0 && done == total;
        let icon_color = if all_complete {
            app.theme.success
        } else {
            app.theme.accent
        };
        let ratio_color = if all_complete {
            app.theme.success
        } else {
            app.theme.fg_muted
        };
        sidebar_items.push(ListItem::new(Line::from(vec![
            Span::styled(format!(" {} ", icons.todo_file), Style::default().fg(icon_color)),
            Span::styled(doc.title.clone(), Style::default().fg(app.theme.fg)),
            Span::styled(format!(" ({}/{})", done, total), Style::default().fg(ratio_color)),
        ])));
    }

    let mut sb_state = ListState::default();
    sb_state.select(Some(
        app.selected_todo_list_idx
            .min(sidebar_items.len().saturating_sub(1)),
    ));

    let sidebar_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" {} ToDo Lists ([ ]) ", icons.todo_file),
            app.theme.title_style(false),
        ))
        .title_bottom(Span::styled(
            " [n] New List · [a] Add Task ",
            Style::default().fg(app.theme.fg_muted),
        ));
    let sb_inner = sidebar_block.inner(chunks[0]);
    app.register_copy_pane(sb_inner, false);

    let sidebar = List::new(sidebar_items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .block(sidebar_block);
    f.render_stateful_widget(sidebar, chunks[0], &mut sb_state);

    let sb_off = sb_state.offset();
    let total_sidebar = app.todo_docs.len() + 1;
    for vis_y in 0..sb_inner.height as usize {
        let idx = sb_off + vis_y;
        if idx < total_sidebar {
            app.register_click_region(
                Rect::new(sb_inner.x, sb_inner.y + vis_y as u16, sb_inner.width, 1),
                ClickTarget::SelectTodoList(idx),
            );
        }
    }

    // Empty state if vault has no `.todo` files yet
    if app.todo_docs.is_empty() {
        let empty_block = Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(true))
            .style(Style::default().bg(app.theme.bg_panel))
            .title(Span::styled(
                format!(" {} Orbit ToDos ", icons.todo_file),
                app.theme.title_style(true),
            ));
        let inner = empty_block.inner(chunks[1]);
        app.register_copy_pane(inner, true);
        f.render_widget(empty_block, chunks[1]);

        let btn_text = " [n] Create Your First .todo Checklist ";
        let btn_w = UnicodeWidthStr::width(btn_text) as u16;
        let btn_x = inner.x + 2;
        let btn_y = inner.y + 5;
        if btn_y < inner.y + inner.height && btn_x < inner.x + inner.width {
            app.register_click_region(
                Rect::new(
                    btn_x,
                    btn_y,
                    btn_w.min(inner.width.saturating_sub(2)),
                    1,
                ),
                ClickTarget::CreateNewTodo,
            );
        }

        let lines = vec![
            Line::from(""),
            Line::from(Span::styled(
                "  No .todo checklists in this vault yet.",
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "  Each .todo file tracks checkboxes, creation times, completion timestamps, and full check/uncheck history.",
                Style::default().fg(app.theme.fg_dim),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "  Tip: Press [O] in 1 Vault, [n] here, or run :todo <name> from anywhere.",
                Style::default().fg(app.theme.fg_muted),
            )),
            Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    btn_text,
                    Style::default()
                        .fg(app.theme.bg)
                        .bg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
        ];
        f.render_widget(Paragraph::new(lines), inner);
        return;
    }

    // Right Pane: Header bar + Checklist + optional Activity Log
    let show_log = app.todo_show_log && chunks[1].height >= 16;
    let right_chunks = if show_log {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(7),
                Constraint::Percentage(32),
            ])
            .split(chunks[1])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(6)])
            .split(chunks[1])
    };

    // 1. Header Bar (Progress + Filter Pills + Action Pills)
    draw_todo_header_bar(f, right_chunks[0], app);

    // 2. Interactive Checklist Pane
    draw_todo_checklist(f, right_chunks[1], app);

    // 3. Activity Log Pane
    if show_log && right_chunks.len() > 2 {
        draw_todo_activity_log(f, right_chunks[2], app);
    }
}

fn draw_todo_header_bar(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let (done, total) = app.active_todo_counts();
    let pct = if total == 0 { 0 } else { (done * 100) / total };

    let bar_w = 10usize;
    let filled = if total == 0 {
        0
    } else {
        (done * bar_w + total / 2) / total
    }
    .min(bar_w);
    let empty = bar_w.saturating_sub(filled);

    let mut spans: Vec<Span<'static>> = vec![
        Span::raw(" "),
        Span::styled("█".repeat(filled), Style::default().fg(app.theme.success)),
        Span::styled("░".repeat(empty), Style::default().fg(app.theme.fg_muted)),
        Span::styled(
            format!(" {}/{} ({}%) ", done, total, pct),
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", Style::default().fg(app.theme.fg_muted)),
    ];

    let bar_y = area.y + 1;
    let mut cur_x = area.x + 1;
    for sp in &spans {
        cur_x = cur_x.saturating_add(UnicodeWidthStr::width(sp.content.as_ref()) as u16);
    }

    for filter in TodoFilter::ALL {
        let active = app.todo_filter == filter;
        let lbl = format!(" {} ", filter.label());
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if cur_x + w < area.x + area.width {
            app.register_click_region(
                Rect::new(cur_x, bar_y, w, 1),
                ClickTarget::SetTodoFilter(filter),
            );
        }
        cur_x = cur_x.saturating_add(w + 1);
        let style = if active {
            Style::default()
                .fg(app.theme.bg)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_dim)
                .bg(app.theme.bg_elevated)
        };
        spans.push(Span::styled(lbl, style));
        spans.push(Span::raw(" "));
    }

    spans.push(Span::styled("│ ", Style::default().fg(app.theme.fg_muted)));
    cur_x = cur_x.saturating_add(2);

    let add_lbl = " [a] +Task ";
    let add_w = UnicodeWidthStr::width(add_lbl) as u16;
    if cur_x + add_w < area.x + area.width {
        app.register_click_region(
            Rect::new(cur_x, bar_y, add_w, 1),
            ClickTarget::AddTodoItem,
        );
    }
    cur_x = cur_x.saturating_add(add_w + 1);
    spans.push(Span::styled(
        add_lbl,
        Style::default()
            .fg(app.theme.success)
            .bg(app.theme.bg_elevated)
            .add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(" "));

    let log_lbl = if app.todo_show_log {
        " [h] Log:ON "
    } else {
        " [h] Log:OFF "
    };
    let log_w = UnicodeWidthStr::width(log_lbl) as u16;
    if cur_x + log_w < area.x + area.width {
        app.register_click_region(
            Rect::new(cur_x, bar_y, log_w, 1),
            ClickTarget::ToggleTodoLog,
        );
    }
    spans.push(Span::styled(
        log_lbl,
        Style::default()
            .fg(if app.todo_show_log {
                app.theme.accent_secondary
            } else {
                app.theme.fg_muted
            })
            .bg(app.theme.bg_elevated),
    ));

    let header = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel)),
    );
    f.render_widget(header, area);
}

fn draw_todo_checklist(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();
    let rows = app.visible_todo_rows();
    let is_all_mode = app.selected_todo_list_idx == 0;

    let title = if is_all_mode {
        " ★ All Vault Todos ".to_string()
    } else if let Some((rel, doc)) = app.todo_docs.get(app.selected_todo_list_idx - 1) {
        format!(" {} {} ({}) ", icons.todo_file, doc.title, rel)
    } else {
        " ToDo Checklist ".to_string()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(title, app.theme.title_style(true)))
        .title_bottom(Span::styled(
            " [Space/Click] Check Off · [a] Add · [e] Edit · [J/K] Move · [x] Delete · [f] Filter ",
            Style::default().fg(app.theme.fg_muted),
        ));
    let inner = block.inner(area);
    app.register_copy_pane(inner, true);

    if rows.is_empty() {
        f.render_widget(block, area);
        let msg = match app.todo_filter {
            TodoFilter::All => "  This checklist is empty. Press [a] to add your first task!",
            TodoFilter::Open => "  All tasks are checked off! Press [f] to view completed items or [a] to add more.",
            TodoFilter::Done => "  No completed tasks yet. Press [Space] or click a checkbox to check one off!",
        };
        let p = Paragraph::new(vec![Line::from(""), Line::from(Span::styled(msg, Style::default().fg(app.theme.fg_muted)))]);
        f.render_widget(p, inner);
        return;
    }

    let inner_w = inner.width as usize;
    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| {
            let checkbox = if row.item.done {
                icons.checkbox_on
            } else {
                icons.checkbox_off
            };
            let cb_style = if row.item.done {
                Style::default()
                    .fg(app.theme.success)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.accent)
            };
            let text_style = if row.item.done {
                Style::default()
                    .fg(app.theme.fg_muted)
                    .add_modifier(Modifier::CROSSED_OUT)
            } else {
                Style::default().fg(app.theme.fg)
            };

            let ts_badge = if let Some(done_at) = &row.item.completed_at {
                (
                    format!("✓ {}", format_todo_timestamp(done_at)),
                    Style::default().fg(app.theme.success),
                )
            } else {
                (
                    format!("+ {}", format_todo_timestamp(&row.item.created_at)),
                    Style::default().fg(app.theme.fg_muted),
                )
            };

            let list_tag = if is_all_mode {
                format!(" [{}]", row.list_title)
            } else {
                String::new()
            };

            let prefix = format!(" {} ", checkbox);
            let prefix_w = UnicodeWidthStr::width(prefix.as_str());
            let list_w = UnicodeWidthStr::width(list_tag.as_str());
            let right_w = UnicodeWidthStr::width(ts_badge.0.as_str()) + 1;
            let max_text_w = inner_w.saturating_sub(prefix_w + list_w + right_w + 3).max(8);
            let display_text = truncate_display(&row.item.text, max_text_w);
            let left_w = prefix_w + UnicodeWidthStr::width(display_text.as_str()) + list_w;
            let pad = inner_w.saturating_sub(left_w + right_w).max(2);

            let mut spans = vec![
                Span::styled(prefix, cb_style),
                Span::styled(display_text, text_style),
            ];
            if !list_tag.is_empty() {
                spans.push(Span::styled(
                    list_tag,
                    Style::default().fg(app.theme.accent_secondary),
                ));
            }
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(ts_badge.0, ts_badge.1));
            ListItem::new(Line::from(spans))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(app.todo_item_cursor.min(rows.len() - 1)));

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .add_modifier(Modifier::BOLD),
        )
        .block(block);
    f.render_stateful_widget(list, area, &mut list_state);

    // Register clickable checkbox + row click regions
    let offset = list_state.offset();
    let cb_hit_w = (UnicodeWidthStr::width(icons.checkbox_off) as u16 + 3).min(inner.width);
    for vis_y in 0..inner.height as usize {
        let idx = offset + vis_y;
        if let Some(row) = rows.get(idx) {
            let y = inner.y + vis_y as u16;
            // Clicking anywhere on the row selects (and second click toggles)
            if inner.width > cb_hit_w {
                app.register_click_region(
                    Rect::new(inner.x + cb_hit_w, y, inner.width - cb_hit_w, 1),
                    ClickTarget::SelectTodoRow(idx),
                );
            }
            // Clicking directly on the checkbox toggles immediately!
            app.register_click_region(
                Rect::new(inner.x, y, cb_hit_w, 1),
                ClickTarget::ToggleTodoItem {
                    file_rel: row.file_rel.clone(),
                    item_idx: row.item_idx,
                },
            );
        }
    }
}

fn draw_todo_activity_log(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let events = app.active_todo_activity();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" Activity Log ({} recorded events) — [h] toggle ", events.len()),
            app.theme.title_style(false),
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if events.is_empty() {
        let p = Paragraph::new(Span::styled(
            "  No recorded events yet. Add or check off a task to log timestamps here.",
            Style::default().fg(app.theme.fg_muted),
        ));
        f.render_widget(p, inner);
        return;
    }

    let max_rows = inner.height as usize;
    let inner_w = inner.width as usize;
    let lines: Vec<Line<'static>> = events
        .into_iter()
        .take(max_rows)
        .map(|ev| {
            let action_color = match ev.action {
                TodoAction::Checked => app.theme.success,
                TodoAction::Unchecked => app.theme.warning,
                TodoAction::Created => app.theme.accent,
                TodoAction::Edited => app.theme.accent_secondary,
            };
            let ts = format_todo_timestamp(&ev.at);
            let ts_col = format!(" {:<13}", ts);
            let act_col = format!(" {} {:<9} ", ev.action.symbol(), ev.action.label());
            let src_col = ev
                .source_list
                .map(|src| format!("  [{}]", src))
                .unwrap_or_default();
            let used_w = UnicodeWidthStr::width(ts_col.as_str())
                + UnicodeWidthStr::width(act_col.as_str())
                + UnicodeWidthStr::width(src_col.as_str())
                + 1;
            let max_text_w = inner_w.saturating_sub(used_w).max(8);
            let text_col = truncate_display(&ev.item_text, max_text_w);

            let mut spans = vec![
                Span::styled(ts_col, Style::default().fg(app.theme.fg_muted)),
                Span::styled(
                    act_col,
                    Style::default()
                        .fg(action_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(text_col, Style::default().fg(app.theme.fg)),
            ];
            if !src_col.is_empty() {
                spans.push(Span::styled(src_col, Style::default().fg(app.theme.fg_dim)));
            }
            Line::from(spans)
        })
        .collect();

    f.render_widget(Paragraph::new(lines), inner);
}

fn truncate_display(s: &str, max_w: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_w {
        return s.to_string();
    }
    let target = max_w.saturating_sub(1);
    let mut out = String::new();
    let mut cur_w = 0usize;
    for ch in s.chars() {
        let mut buf = [0u8; 4];
        let cw = UnicodeWidthStr::width(ch.encode_utf8(&mut buf));
        if cur_w + cw > target {
            break;
        }
        out.push(ch);
        cur_w += cw;
    }
    out.push('…');
    out
}

/// Rich interactive preview rendered inside `1 Vault` when a `.todo` file is highlighted.
pub fn render_todo_preview(
    f: &mut Frame,
    inner: Rect,
    rel_path: &str,
    doc: &TodoDoc,
    app: &App,
) {
    let icons = app.icons();
    let (done, total) = doc.counts();
    let pct = doc.completion_pct();
    let bar_w = 14usize;
    let filled = if total == 0 {
        0
    } else {
        (done * bar_w + total / 2) / total
    }
    .min(bar_w);
    let empty = bar_w.saturating_sub(filled);

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} {} ", icons.todo_file, doc.title),
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("· Press Enter to manage in 3 Todos", Style::default().fg(app.theme.fg_muted)),
        ]),
        Line::from(vec![
            Span::raw(" "),
            Span::styled("█".repeat(filled), Style::default().fg(app.theme.success)),
            Span::styled("░".repeat(empty), Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!(" {}/{} completed ({}%)", done, total, pct),
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
        Line::from(""),
    ];

    let scroll = app.preview_scroll as usize;
    let visible_h = inner.height as usize;

    if doc.items.is_empty() {
        lines.push(Line::from(Span::styled(
            "  Empty checklist — press Enter to open in 3 Todos and press [a] to add tasks.",
            Style::default().fg(app.theme.fg_muted),
        )));
    } else {
        for (item_idx, item) in doc.items.iter().enumerate() {
            let line_idx = lines.len();
            let cb = if item.done {
                icons.checkbox_on
            } else {
                icons.checkbox_off
            };
            let cb_style = if item.done {
                Style::default()
                    .fg(app.theme.success)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.accent)
            };
            let txt_style = if item.done {
                Style::default()
                    .fg(app.theme.fg_muted)
                    .add_modifier(Modifier::CROSSED_OUT)
            } else {
                Style::default().fg(app.theme.fg)
            };

            let mut spans = vec![
                Span::styled(format!(" {} ", cb), cb_style),
                Span::styled(item.text.clone(), txt_style),
            ];
            if let Some(done_at) = &item.completed_at {
                spans.push(Span::styled(
                    format!("   ✓ {}", format_todo_timestamp(done_at)),
                    Style::default().fg(app.theme.success),
                ));
            }
            lines.push(Line::from(spans));

            // Register clickable checkbox directly inside `1 Vault` preview!
            if line_idx >= scroll && line_idx < scroll + visible_h {
                let y = inner.y + (line_idx - scroll) as u16;
                let cb_w = (UnicodeWidthStr::width(cb) as u16 + 3).min(inner.width);
                app.register_click_region(
                    Rect::new(inner.x, y, cb_w, 1),
                    ClickTarget::ToggleTodoItem {
                        file_rel: rel_path.to_string(),
                        item_idx,
                    },
                );
            }
        }
    }

    let events = doc.activity_entries(None);
    if !events.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            " Recent Activity",
            Style::default()
                .fg(app.theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        )));
        for ev in events.into_iter().take(6) {
            let color = match ev.action {
                TodoAction::Checked => app.theme.success,
                TodoAction::Unchecked => app.theme.warning,
                TodoAction::Created => app.theme.accent,
                TodoAction::Edited => app.theme.accent_secondary,
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:<15} ", format_todo_timestamp(&ev.at)),
                    Style::default().fg(app.theme.fg_muted),
                ),
                Span::styled(
                    format!("{} {:<9} ", ev.action.symbol(), ev.action.label()),
                    Style::default().fg(color),
                ),
                Span::styled(ev.item_text, Style::default().fg(app.theme.fg_dim)),
            ]));
        }
    }

    f.render_widget(Paragraph::new(lines).scroll((app.preview_scroll, 0)), inner);
}

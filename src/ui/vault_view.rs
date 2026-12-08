use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};

use crate::app::{App, ClickTarget};
use crate::ui::note_view::{draw_editor_mode, render_box_table, render_clickable_document};
use crate::ui::todo_view::render_todo_preview;
use crate::vault::FileKind;
use crate::vault::preview::{
    FilePreview, format_human_size, load_non_md_preview, render_binary_inspector_lines,
    render_image_halfblocks_themed,
};

pub fn draw_vault_tab(f: &mut Frame, area: Rect, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(32), Constraint::Percentage(68)])
        .split(area);

    let left_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(6)])
        .split(chunks[0]);

    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();
    let rows = app.vault.build_tree_rows(&app.tree_filter);

    let filter_badge = if app.filtering_tree {
        format!(" [Filter: {}▌] ", app.tree_filter)
    } else if !app.tree_filter.is_empty() {
        format!(" [Filter: {} (Esc clear)] ", app.tree_filter)
    } else {
        String::new()
    };

    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| {
            let indent = "  ".repeat(row.depth);
            if row.is_dir {
                let icon = if row.is_expanded {
                    icons.folder_open
                } else {
                    icons.folder_closed
                };
                ListItem::new(Line::from(vec![
                    Span::raw(format!(" {}", indent)),
                    Span::styled(format!("{} ", icon), Style::default().fg(app.theme.accent)),
                    Span::styled(
                        row.name.clone(),
                        Style::default()
                            .fg(app.theme.fg)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]))
            } else {
                let kind = row.kind.unwrap_or(FileKind::Binary);
                let icon_color = match kind {
                    FileKind::Markdown => app.theme.wikilink,
                    FileKind::Todo => app.theme.success,
                    FileKind::Base => app.theme.accent_secondary,
                    FileKind::Canvas => app.theme.h3,
                    FileKind::Image => app.theme.h4,
                    _ => app.theme.fg_dim,
                };
                ListItem::new(Line::from(vec![
                    Span::raw(format!(" {}", indent)),
                    Span::styled(
                        format!("{} ", kind.icon(&icons)),
                        Style::default().fg(icon_color),
                    ),
                    Span::styled(row.name.clone(), Style::default().fg(app.theme.fg)),
                ]))
            }
        })
        .collect();

    let mut list_state = ListState::default();
    if !rows.is_empty() {
        list_state.select(Some(app.tree_cursor.min(rows.len() - 1)));
    }

    let tree_focused = app.editor.is_none();
    let tree_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(tree_focused))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" {} Explorer ({} files){} ", icons.orbit_logo, app.vault.files.len(), filter_badge),
            app.theme.title_style(tree_focused),
        ));
    let tree_inner = tree_block.inner(left_split[0]);
    app.register_copy_pane(tree_inner, false);

    let tree_list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .block(tree_block);
    f.render_stateful_widget(tree_list, left_split[0], &mut list_state);

    // Register exact click regions for visible Explorer tree rows using `list_state.offset()`!
    let tree_offset = list_state.offset();
    for vis_y in 0..tree_inner.height as usize {
        let row_idx = tree_offset + vis_y;
        if row_idx < rows.len() {
            app.register_click_region(
                Rect::new(tree_inner.x, tree_inner.y + vis_y as u16, tree_inner.width, 1),
                ClickTarget::TreeRow(row_idx),
            );
        }
    }

    // Bottom-left: Vault Stats & Top Tags Cloud
    let total_bytes: u64 = app.vault.files.iter().map(|vf| vf.size_bytes).sum();
    let top_tags: Vec<String> = app
        .vault
        .tag_index
        .iter()
        .take(5)
        .map(|(t, v)| format!("♯{}({})", t, v.len()))
        .collect();
    let stats_lines = vec![
        Line::from(vec![
            Span::styled(" Notes: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!("{}", app.vault.notes.len()),
                Style::default().fg(app.theme.accent),
            ),
            Span::styled("  Todos: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!("{}", app.vault.todo_files().len()),
                Style::default().fg(app.theme.success),
            ),
            Span::styled("  Bases: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!("{}", app.vault.base_files().len()),
                Style::default().fg(app.theme.accent_secondary),
            ),
            Span::styled("  ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format_human_size(total_bytes),
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
        Line::from(vec![
            Span::styled(" Tags:  ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                if top_tags.is_empty() {
                    "none".to_string()
                } else {
                    top_tags.join(" ")
                },
                Style::default().fg(app.theme.tag_fg),
            ),
        ]),
        Line::from(Span::styled(
            " [n]Note [O]Todo [N]Dir [e]Edit [r]Ren [x]Trash",
            Style::default().fg(app.theme.fg_muted),
        )),
    ];
    let stats_box = Paragraph::new(stats_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel))
            .title(Span::styled(" Second Brain Index ", app.theme.title_style(false))),
    );
    f.render_widget(stats_box, left_split[1]);

    // Right Pane: Inline Editor when editing, otherwise Rich Multi-Format Preview!
    if let Some(ed) = &app.editor {
        draw_editor_mode(f, chunks[1], app, ed);
    } else {
        draw_vault_right_preview(f, chunks[1], app);
    }
}

fn draw_vault_right_preview(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let Some(rel) = &app.active_file else {
        let blk = Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel))
            .title(" Preview ");
        f.render_widget(blk, area);
        return;
    };

    let vf = app.vault.files.iter().find(|x| &x.rel_path == rel);
    let kind = vf.map(|x| x.kind).unwrap_or(FileKind::Binary);
    let size_label = vf
        .map(|x| format_human_size(x.size_bytes))
        .unwrap_or_default();

    let preview_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel).fg(app.theme.fg))
        .title(Span::styled(
            format!(
                " Preview: {} ({}) — Enter open · [e] edit · [d] download ",
                rel, size_label
            ),
            app.theme.title_style(false),
        ));
    let inner = preview_block.inner(area);
    app.register_copy_pane(inner, true);
    f.render_widget(preview_block, area);

    match kind {
        FileKind::Markdown => {
            if let Some(doc) = &app.parsed_note {
                render_clickable_document(f, inner, app.preview_scroll, doc, app, None);
            }
        }
        FileKind::Todo => {
            if let Some(doc) = app.todo_doc_for(rel) {
                render_todo_preview(f, inner, rel, doc, app);
            } else if let Ok(raw) = std::fs::read_to_string(app.vault.root.join(rel)) {
                if let Ok(doc) = crate::todo::TodoDoc::parse_json(&raw) {
                    render_todo_preview(f, inner, rel, &doc, app);
                }
            }
        }
        FileKind::Base => {
            if let Some(ev) = &app.evaluated_base {
                let tbl = crate::markdown::tables::ParsedTable {
                    alignments: vec![crate::markdown::tables::ColumnAlign::Left; ev.headers.len()],
                    headers: ev.headers.clone(),
                    rows: ev.rows.iter().map(|r| r.cells.clone()).collect(),
                    start_line: 0,
                    end_line: 0,
                };
                let mut lc = 0usize;
                let mut lines = vec![Line::from(Span::styled(
                    format!(
                        " Obsidian Base — View: {} ({} matching notes) · Press Enter for interactive Base view",
                        ev.view_name,
                        ev.rows.len()
                    ),
                    Style::default().fg(app.theme.accent_secondary),
                )), Line::from("")];
                lines.extend(render_box_table(
                    &tbl,
                    inner.width.saturating_sub(2) as usize,
                    &app.theme,
                    app.config.border_style,
                    &app.icons(),
                    &app.vault,
                    None,
                    &mut lc,
                ));
                f.render_widget(Paragraph::new(lines).scroll((app.preview_scroll, 0)), inner);
            }
        }
        FileKind::Image => {
            let abs = app.vault.root.join(rel);
            if let Some(FilePreview::ImageHalfBlocks {
                width_px,
                height_px,
                mut lines,
            }) = render_image_halfblocks_themed(
                &abs,
                inner.width.saturating_sub(2),
                inner.height.saturating_sub(3),
                app.theme.bg_panel,
            ) {
                lines.insert(
                    0,
                    Line::from(Span::styled(
                        format!(
                            " Truecolor Half-Block Image ({}×{} px) — [d] download · [I]/Ctrl+G embed in note ",
                            width_px, height_px
                        ),
                        Style::default().fg(app.theme.accent),
                    )),
                );
                f.render_widget(Paragraph::new(lines), inner);
            }
        }
        _ => {
            let preview = app
                .cached_non_md_preview
                .as_ref()
                .filter(|(p, _)| p == rel)
                .map(|(_, pr)| pr.clone())
                .unwrap_or_else(|| {
                    load_non_md_preview(&app.vault.root.join(rel), inner.width, inner.height)
                });

            match preview {
                FilePreview::ImageHalfBlocks {
                    width_px,
                    height_px,
                    mut lines,
                } => {
                    lines.insert(
                        0,
                        Line::from(Span::styled(
                            format!(
                                " Truecolor Half-Block Image ({}×{} px) — Press [d] to download original ",
                                width_px, height_px
                            ),
                            Style::default().fg(app.theme.accent),
                        )),
                    );
                    f.render_widget(Paragraph::new(lines), inner);
                }
                FilePreview::Table { table, row_count } => {
                    let mut lc = 0usize;
                    let mut lines = vec![Line::from(Span::styled(
                        format!(" Formatted Delimited Table ({} rows) ", row_count),
                        Style::default().fg(app.theme.success),
                    ))];
                    lines.extend(render_box_table(
                        &table,
                        inner.width.saturating_sub(2) as usize,
                        &app.theme,
                        app.config.border_style,
                        &app.icons(),
                        &app.vault,
                        None,
                        &mut lc,
                    ));
                    f.render_widget(Paragraph::new(lines).scroll((app.preview_scroll, 0)), inner);
                }
                FilePreview::TextLines { language, lines } => {
                    let styled: Vec<Line<'static>> = lines
                        .into_iter()
                        .enumerate()
                        .map(|(i, l)| {
                            Line::from(vec![
                                Span::styled(
                                    format!("{:>4} │ ", i + 1),
                                    Style::default().fg(app.theme.fg_muted),
                                ),
                                Span::styled(l, Style::default().fg(app.theme.code_fg)),
                            ])
                        })
                        .collect();
                    let _ = language;
                    f.render_widget(
                        Paragraph::new(styled).scroll((app.preview_scroll, 0)),
                        inner,
                    );
                }
                FilePreview::BinaryInfo {
                    mime,
                    size_bytes,
                    sha256,
                    magic_summary,
                } => {
                    let lines = render_binary_inspector_lines(
                        rel,
                        &mime,
                        size_bytes,
                        &sha256,
                        &magic_summary,
                        &app.theme,
                    );
                    f.render_widget(Paragraph::new(lines), inner);
                }
            }
        }
    }
}

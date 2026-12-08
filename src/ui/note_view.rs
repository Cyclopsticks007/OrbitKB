use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ClickTarget};
use crate::base::{evaluate_base_view, parse_base_yaml};
use crate::editor::EditorMode;
use crate::markdown::tables::{ColumnAlign, ParsedTable, pad_str};
use crate::markdown::{
    DocBlock, InlineSpan, ParsedDocument, parse_markdown_document, rendered_inline_width,
};
use crate::theme::{BorderKind, IconSet, Theme};
use crate::vault::VaultIndex;
use crate::vault::preview::{FilePreview, render_image_halfblocks_themed};

#[derive(Debug, Clone)]
pub struct AnnotatedSpan {
    pub span: Span<'static>,
    pub click: Option<ClickTarget>,
}

#[derive(Debug, Clone)]
pub struct AnnotatedLine {
    pub spans: Vec<AnnotatedSpan>,
    pub no_wrap: bool,
}

impl AnnotatedLine {
    fn plain(span: Span<'static>, no_wrap: bool) -> Self {
        Self {
            spans: vec![AnnotatedSpan { span, click: None }],
            no_wrap,
        }
    }

    fn empty() -> Self {
        Self {
            spans: Vec::new(),
            no_wrap: false,
        }
    }
}

pub fn draw_note_tab(f: &mut Frame, area: Rect, app: &App) {
    if let Some(ed) = &app.editor {
        draw_editor_mode(f, area, app, ed);
        return;
    }

    let chunks = if app.config.show_backlinks_panel && area.width >= 95 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(72), Constraint::Percentage(28)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(area)
    };

    let border_type = app.config.border_style.to_border_type();
    let title = app
        .active_file
        .as_deref()
        .unwrap_or("No Note Selected — Press 1 or / to open a note");

    let note_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel).fg(app.theme.fg))
        .title(Span::styled(
            format!(" {} {} ", app.icons().note_md, title),
            app.theme.title_style(true),
        ));

    let inner = note_block.inner(chunks[0]);
    app.register_copy_pane(inner, true);
    f.render_widget(note_block, chunks[0]);

    if let Some(doc) = &app.parsed_note {
        render_clickable_document(
            f,
            inner,
            app.note_scroll,
            doc,
            app,
            Some(app.selected_link_idx),
        );
    } else {
        let empty = Paragraph::new("Select or create a Markdown note ([n] new note, [/] search).")
            .style(Style::default().fg(app.theme.fg_muted));
        f.render_widget(empty, inner);
    }

    if chunks.len() > 1 {
        draw_backlinks_drawer(f, chunks[1], app);
    }
}

/// Render a `ParsedDocument` inside `inner` with exact visual wrapping AND register
/// cell-accurate `ClickRegion`s for every visible `[[Wikilink]]`, `![[Embed]]`, and task checkbox!
pub fn render_clickable_document(
    f: &mut Frame,
    inner: Rect,
    scroll: u16,
    doc: &ParsedDocument,
    app: &App,
    selected_link: Option<usize>,
) {
    let mut link_counter = 0usize;
    let note_folder = app
        .active_file
        .as_deref()
        .and_then(|p| p.rsplit_once('/').map(|(folder, _)| folder));
    let annotated = build_annotated_document_with_folder(
        doc,
        inner.width.saturating_sub(1) as usize,
        &app.theme,
        app.config.border_style,
        &app.icons(),
        &app.vault,
        selected_link,
        &mut link_counter,
        0,
        note_folder,
    );

    let wrapped = wrap_annotated_lines(annotated, inner.width.max(8) as usize);
    let scroll_usize = scroll as usize;
    let visible_h = inner.height as usize;

    let mut plain_lines: Vec<Line<'static>> = Vec::with_capacity(wrapped.len());
    for (vis_row, aline) in wrapped.into_iter().enumerate() {
        let mut line_spans = Vec::with_capacity(aline.spans.len());
        let is_visible = vis_row >= scroll_usize && vis_row < scroll_usize + visible_h;
        let screen_y = inner.y + vis_row.saturating_sub(scroll_usize) as u16;
        let mut col_x = 0u16;

        for aspan in aline.spans {
            let w = UnicodeWidthStr::width(aspan.span.content.as_ref()) as u16;
            if is_visible {
                if let Some(target) = aspan.click {
                    if col_x < inner.width && w > 0 {
                        let clipped_w = w.min(inner.width.saturating_sub(col_x));
                        app.register_click_region(
                            Rect::new(inner.x + col_x, screen_y, clipped_w, 1),
                            target,
                        );
                    }
                }
            }
            col_x = col_x.saturating_add(w);
            line_spans.push(aspan.span);
        }
        plain_lines.push(Line::from(line_spans));
    }

    let para = Paragraph::new(plain_lines).scroll((scroll, 0));
    f.render_widget(para, inner);
}

fn wrap_annotated_lines(lines: Vec<AnnotatedLine>, max_width: usize) -> Vec<AnnotatedLine> {
    let max_w = max_width.max(8);
    let mut out = Vec::with_capacity(lines.len());

    for line in lines {
        if line.no_wrap || line.spans.is_empty() {
            out.push(line);
            continue;
        }

        let total_w: usize = line
            .spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.span.content.as_ref()))
            .sum();
        if total_w <= max_w {
            out.push(line);
            continue;
        }

        // Word-wrap spans while preserving exact `ClickTarget` ownership on every wrapped piece!
        let mut cur_spans: Vec<AnnotatedSpan> = Vec::new();
        let mut cur_w = 0usize;

        for aspan in line.spans {
            let style = aspan.span.style;
            let click = aspan.click;
            let text = aspan.span.content.into_owned();

            // Keep clickable wikilinks / tags intact on one line when possible!
            if click.is_some() {
                let tw = UnicodeWidthStr::width(text.as_str());
                if cur_w > 0 && cur_w + tw > max_w {
                    out.push(AnnotatedLine {
                        spans: std::mem::take(&mut cur_spans),
                        no_wrap: false,
                    });
                    cur_w = 0;
                }
                cur_spans.push(AnnotatedSpan {
                    span: Span::styled(text, style),
                    click,
                });
                cur_w += tw;
                continue;
            }

            // Split plain text by whitespace runs so prose wraps cleanly at word boundaries
            let mut token = String::new();
            let mut in_space = false;
            let mut tokens: Vec<String> = Vec::new();
            for ch in text.chars() {
                let is_sp = ch == ' ';
                if !token.is_empty() && is_sp != in_space {
                    tokens.push(std::mem::take(&mut token));
                }
                in_space = is_sp;
                token.push(ch);
            }
            if !token.is_empty() {
                tokens.push(token);
            }

            for tok in tokens {
                let tw = UnicodeWidthStr::width(tok.as_str());
                if cur_w > 0 && cur_w + tw > max_w {
                    out.push(AnnotatedLine {
                        spans: std::mem::take(&mut cur_spans),
                        no_wrap: false,
                    });
                    cur_w = 0;
                    if tok.trim().is_empty() {
                        continue;
                    }
                }
                cur_spans.push(AnnotatedSpan {
                    span: Span::styled(tok, style),
                    click: None,
                });
                cur_w += tw;
            }
        }

        if !cur_spans.is_empty() {
            out.push(AnnotatedLine {
                spans: cur_spans,
                no_wrap: false,
            });
        }
    }

    out
}

pub fn draw_editor_mode(f: &mut Frame, area: Rect, app: &App, ed: &crate::editor::TextEditor) {
    let chunks = if ed.split_preview && area.width >= 100 && ed.rel_path.ends_with(".md") {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(area)
    };

    let border_type = app.config.border_style.to_border_type();
    let dirty_mark = if ed.dirty { " ●" } else { "" };
    let ed_title = format!(
        " ✎ {} [{}]{}  (Ctrl+S save · Ctrl+G image · Ctrl+T tables · Ctrl+P split) ",
        ed.rel_path,
        ed.mode.label(),
        dirty_mark
    );

    let ed_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(Style::default().fg(if ed.mode == EditorMode::Insert {
            app.theme.success
        } else {
            app.theme.accent
        }))
        .style(Style::default().bg(app.theme.bg_panel).fg(app.theme.fg))
        .title(Span::styled(ed_title, app.theme.title_style(true)));

    let inner = ed_block.inner(chunks[0]);
    app.register_copy_pane(inner, true);
    f.render_widget(ed_block, chunks[0]);

    let vh = inner.height.max(1) as usize;
    let scroll_row = if ed.cursor_row < ed.scroll_row {
        ed.cursor_row
    } else if ed.cursor_row >= ed.scroll_row + vh {
        ed.cursor_row + 1 - vh
    } else {
        ed.scroll_row
    };

    let gutter_w = if app.config.show_line_numbers { 5usize } else { 0usize };
    let mut visible_lines: Vec<Line<'static>> = Vec::with_capacity(vh);

    for (vis_idx, row_idx) in (scroll_row..(scroll_row + vh).min(ed.lines.len())).enumerate() {
        let is_cur = row_idx == ed.cursor_row;
        let mut spans = Vec::new();
        if app.config.show_line_numbers {
            let num_style = if is_cur {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_muted)
            };
            spans.push(Span::styled(format!("{:>4} ", row_idx + 1), num_style));
        }

        let line_str = &ed.lines[row_idx];
        let base_style = if is_cur {
            Style::default().fg(app.theme.fg).bg(app.theme.bg_elevated)
        } else if line_str.trim_start().starts_with('#') {
            Style::default()
                .fg(app.theme.h1)
                .add_modifier(Modifier::BOLD)
        } else if line_str.trim_start().starts_with('|') {
            Style::default().fg(app.theme.wikilink)
        } else {
            Style::default().fg(app.theme.fg)
        };
        spans.push(Span::styled(line_str.clone(), base_style));
        visible_lines.push(Line::from(spans));

        // Register clickable character regions on this editor line
        let screen_y = inner.y + vis_idx as u16;
        let text_start_x = inner.x + gutter_w as u16;
        let max_cols = inner.width.saturating_sub(gutter_w as u16);
        for c_off in 0..max_cols {
            app.register_click_region(
                Rect::new(text_start_x + c_off, screen_y, 1, 1),
                ClickTarget::EditorPosition {
                    row: row_idx,
                    col: c_off as usize,
                },
            );
        }
    }

    f.render_widget(Paragraph::new(visible_lines), inner);

    // Position terminal hardware cursor accurately!
    let cur_y = inner.y + (ed.cursor_row.saturating_sub(scroll_row)) as u16;
    let prefix_display_w: usize = ed
        .lines
        .get(ed.cursor_row)
        .map(|l| {
            let s: String = l.chars().take(ed.cursor_col).collect();
            UnicodeWidthStr::width(s.as_str())
        })
        .unwrap_or(0);
    let cur_x = (inner.x + gutter_w as u16 + prefix_display_w as u16)
        .min(inner.x + inner.width.saturating_sub(1));
    if cur_y < inner.y + inner.height {
        f.set_cursor_position((cur_x, cur_y));
    }

    // Live Split Preview on right!
    if chunks.len() > 1 {
        let prev_block = Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg).fg(app.theme.fg))
            .title(Span::styled(
                " Live Orbit Preview ",
                app.theme.title_style(false),
            ));
        let prev_inner = prev_block.inner(chunks[1]);
        app.register_copy_pane(prev_inner, false);
        f.render_widget(prev_block, chunks[1]);

        let live_doc = parse_markdown_document(&ed.text());
        let approx_scroll = (scroll_row as u16).saturating_sub(2);
        render_clickable_document(f, prev_inner, approx_scroll, &live_doc, app, None);
    }

    // Floating `[[Wikilink]]` Autocomplete Popup!
    let candidates = app.editor_wikilink_candidates();
    if !candidates.is_empty() {
        let popup_w = 38u16.min(inner.width.saturating_sub(2));
        let popup_h = (candidates.len() as u16 + 2).min(10);
        let px = cur_x.min(inner.x + inner.width.saturating_sub(popup_w));
        let py = if cur_y + 1 + popup_h <= inner.y + inner.height {
            cur_y + 1
        } else {
            cur_y.saturating_sub(popup_h)
        };
        let popup_rect = Rect::new(px, py, popup_w, popup_h);
        f.render_widget(Clear, popup_rect);

        let items: Vec<ListItem> = candidates
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let is_sel = idx == ed.autocomplete_idx.min(candidates.len() - 1);
                let style = if is_sel {
                    Style::default()
                        .fg(app.theme.bg)
                        .bg(app.theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg)
                };
                ListItem::new(format!(" [[{}]] ", c)).style(style)
            })
            .collect();

        let list = List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(Style::default().fg(app.theme.accent_secondary))
                .style(Style::default().bg(app.theme.bg_elevated))
                .title(Span::styled(
                    " [[Wikilink]] (Tab/Enter) ",
                    Style::default().fg(app.theme.accent_secondary),
                )),
        );
        f.render_widget(list, popup_rect);
    }
}

fn draw_backlinks_drawer(f: &mut Frame, area: Rect, app: &App) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();

    // Top: Incoming Backlinks & Unlinked Mentions
    let backlinks = app
        .active_file
        .as_ref()
        .and_then(|r| app.vault.backlinks.get(r))
        .cloned()
        .unwrap_or_default();
    let mentions = app
        .active_file
        .as_ref()
        .map(|r| app.vault.unlinked_mentions(r))
        .unwrap_or_default();

    let bl_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(
                " {} Backlinks ({}) — Click to open ",
                icons.backlink,
                backlinks.len()
            ),
            app.theme.title_style(false),
        ));
    let bl_inner = bl_block.inner(split[0]);
    f.render_widget(bl_block, split[0]);

    let mut bl_lines: Vec<Line<'static>> = Vec::new();
    if backlinks.is_empty() {
        bl_lines.push(Line::from(Span::styled(
            " No incoming [[wikilinks]] yet.",
            Style::default().fg(app.theme.fg_muted),
        )));
    } else {
        for (idx, hit) in backlinks.iter().enumerate() {
            let row_y = bl_lines.len() as u16;
            if row_y < bl_inner.height {
                let h = if row_y + 1 < bl_inner.height { 2 } else { 1 };
                app.register_click_region(
                    Rect::new(bl_inner.x, bl_inner.y + row_y, bl_inner.width, h),
                    ClickTarget::OpenFile(hit.source_rel_path.clone()),
                );
            }
            let is_sel = idx == app.selected_backlink_idx;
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
            bl_lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ▸ " } else { "   " },
                    Style::default().fg(app.theme.accent),
                ),
                Span::styled(format!("{} ", hit.source_title), title_style),
                Span::styled(
                    format!(":{}", hit.line + 1),
                    Style::default().fg(app.theme.fg_muted),
                ),
            ]));
            bl_lines.push(Line::from(Span::styled(
                format!("     {}", truncate_str(&hit.snippet, 34)),
                Style::default().fg(app.theme.fg_dim),
            )));
        }
    }

    if !mentions.is_empty() {
        bl_lines.push(Line::from(""));
        bl_lines.push(Line::from(Span::styled(
            format!(" Unlinked Mentions ({})", mentions.len()),
            Style::default()
                .fg(app.theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        )));
        for m in mentions.iter().take(4) {
            let row_y = bl_lines.len() as u16;
            if row_y < bl_inner.height {
                app.register_click_region(
                    Rect::new(bl_inner.x, bl_inner.y + row_y, bl_inner.width, 1),
                    ClickTarget::OpenFile(m.source_rel_path.clone()),
                );
            }
            bl_lines.push(Line::from(vec![
                Span::styled("   ◦ ", Style::default().fg(app.theme.fg_muted)),
                Span::styled(m.source_title.clone(), Style::default().fg(app.theme.fg)),
            ]));
        }
    }
    f.render_widget(Paragraph::new(bl_lines), bl_inner);

    // Bottom: Clickable Note Outline (Headings)
    let outline_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" {} Outline — Click heading ", icons.mindmap),
            app.theme.title_style(false),
        ));
    let out_inner = outline_block.inner(split[1]);
    f.render_widget(outline_block, split[1]);

    let mut outline_lines: Vec<Line<'static>> = Vec::new();
    if let Some(doc) = &app.parsed_note {
        if doc.headings.is_empty() {
            outline_lines.push(Line::from(Span::styled(
                " No headings",
                Style::default().fg(app.theme.fg_muted),
            )));
        } else {
            for (idx, h) in doc.headings.iter().enumerate() {
                if (idx as u16) < out_inner.height {
                    app.register_click_region(
                        Rect::new(out_inner.x, out_inner.y + idx as u16, out_inner.width, 1),
                        ClickTarget::JumpToNoteLine(h.line),
                    );
                }
                let indent = "  ".repeat(h.level.saturating_sub(1) as usize);
                let color = match h.level {
                    1 => app.theme.h1,
                    2 => app.theme.h2,
                    3 => app.theme.h3,
                    _ => app.theme.h4,
                };
                outline_lines.push(Line::from(vec![
                    Span::raw(format!(" {}", indent)),
                    Span::styled("• ", Style::default().fg(color)),
                    Span::styled(h.text.clone(), Style::default().fg(app.theme.fg_dim)),
                ]));
            }
        }
    }
    f.render_widget(Paragraph::new(outline_lines), out_inner);
}

/// Legacy plain-lines helper (used by fuzzy search preview modal).
#[allow(clippy::too_many_arguments)]
pub fn render_parsed_document(
    doc: &ParsedDocument,
    width: usize,
    theme: &Theme,
    border_kind: BorderKind,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
    embed_depth: usize,
) -> Vec<Line<'static>> {
    build_annotated_document(
        doc,
        width,
        theme,
        border_kind,
        icons,
        vault,
        selected_link,
        link_counter,
        embed_depth,
    )
    .into_iter()
    .map(|al| Line::from(al.spans.into_iter().map(|s| s.span).collect::<Vec<_>>()))
    .collect()
}

/// Build an annotated document carrying click targets on every `[[Wikilink]]`,
/// `![[Embed]]`, inline image, table cell link, YAML frontmatter link, and task checkbox!
#[allow(clippy::too_many_arguments)]
pub fn build_annotated_document(
    doc: &ParsedDocument,
    width: usize,
    theme: &Theme,
    border_kind: BorderKind,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
    embed_depth: usize,
) -> Vec<AnnotatedLine> {
    build_annotated_document_with_folder(
        doc,
        width,
        theme,
        border_kind,
        icons,
        vault,
        selected_link,
        link_counter,
        embed_depth,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_annotated_document_with_folder(
    doc: &ParsedDocument,
    width: usize,
    theme: &Theme,
    border_kind: BorderKind,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
    embed_depth: usize,
    note_folder: Option<&str>,
) -> Vec<AnnotatedLine> {
    let mut out: Vec<AnnotatedLine> = Vec::new();
    let safe_w = width.max(24);

    // 1. YAML Frontmatter Properties Card!
    if let Some(fm) = &doc.frontmatter {
        if let Some(entries) = fm.as_mapping() {
            if !entries.is_empty() {
                let bc = border_kind.table_chars();
                let inner_w = safe_w.saturating_sub(4).min(74);
                let title_label = " Properties (YAML) · [p] edit ";
                let dash_count = inner_w.saturating_sub(title_label.chars().count());
                out.push(AnnotatedLine::plain(
                    Span::styled(
                        format!(
                            "{}{}{}{}",
                            bc.top_left,
                            title_label,
                            bc.horiz.to_string().repeat(dash_count),
                            bc.top_right
                        ),
                        Style::default().fg(theme.border),
                    ),
                    true,
                ));

                for (k, v) in entries {
                    let key_padded = format!(" {:<13} ", truncate_str(k, 13));
                    let mut row_spans = vec![
                        AnnotatedSpan {
                            span: Span::styled(bc.vert.to_string(), Style::default().fg(theme.border)),
                            click: None,
                        },
                        AnnotatedSpan {
                            span: Span::styled(key_padded, Style::default().fg(theme.fg_muted)),
                            click: None,
                        },
                    ];

                    if k.eq_ignore_ascii_case("tags") || k.eq_ignore_ascii_case("tag") {
                        for tag in v.to_string_list() {
                            row_spans.push(AnnotatedSpan {
                                span: Span::styled(
                                    format!(" ♯{} ", tag.trim_start_matches('#')),
                                    Style::default().fg(theme.tag_fg).bg(theme.tag_bg),
                                ),
                                click: None,
                            });
                            row_spans.push(AnnotatedSpan {
                                span: Span::raw(" "),
                                click: None,
                            });
                        }
                    } else if let Some(b) = v.as_bool() {
                        row_spans.push(AnnotatedSpan {
                            span: Span::styled(
                                if b {
                                    format!("{} true", icons.checkbox_on)
                                } else {
                                    format!("{} false", icons.checkbox_off)
                                },
                                Style::default().fg(if b { theme.success } else { theme.fg_dim }),
                            ),
                            click: None,
                        });
                    } else {
                        let val_str = v.to_display_string();
                        let val_spans = render_inline_annotated(
                            &crate::markdown::parse_inline_spans(&val_str, 0),
                            theme,
                            icons,
                            vault,
                            selected_link,
                            link_counter,
                        );
                        row_spans.extend(val_spans);
                    }
                    out.push(AnnotatedLine {
                        spans: row_spans,
                        no_wrap: true,
                    });
                }

                out.push(AnnotatedLine::plain(
                    Span::styled(
                        format!(
                            "{}{}{}",
                            bc.bot_left,
                            bc.horiz.to_string().repeat(inner_w),
                            bc.bot_right
                        ),
                        Style::default().fg(theme.border),
                    ),
                    true,
                ));
                out.push(AnnotatedLine::empty());
            }
        }
    }

    // 2. Document Blocks
    for block in &doc.blocks {
        match block {
            DocBlock::Blank => out.push(AnnotatedLine::empty()),
            DocBlock::HorizontalRule { .. } => {
                out.push(AnnotatedLine::plain(
                    Span::styled("─".repeat(safe_w.min(76)), Style::default().fg(theme.border)),
                    true,
                ));
            }
            DocBlock::Heading { level, spans, .. } => {
                let (bar, color) = match level {
                    1 => ("▍ ", theme.h1),
                    2 => ("▎ ", theme.h2),
                    3 => ("▏ ", theme.h3),
                    _ => ("• ", theme.h4),
                };
                let mut line_spans = vec![AnnotatedSpan {
                    span: Span::styled(
                        bar,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    click: None,
                }];
                let rendered = render_inline_annotated(
                    spans,
                    theme,
                    icons,
                    vault,
                    selected_link,
                    link_counter,
                );
                for sp in rendered {
                    line_spans.push(AnnotatedSpan {
                        span: Span::styled(
                            sp.span.content.into_owned(),
                            sp.span.style.fg(color).add_modifier(Modifier::BOLD),
                        ),
                        click: sp.click,
                    });
                }
                out.push(AnnotatedLine {
                    spans: line_spans,
                    no_wrap: false,
                });
            }
            DocBlock::Paragraph { spans, .. } => {
                out.push(AnnotatedLine {
                    spans: render_inline_annotated(
                        spans,
                        theme,
                        icons,
                        vault,
                        selected_link,
                        link_counter,
                    ),
                    no_wrap: false,
                });
            }
            DocBlock::Bullet {
                indent,
                ordered_num,
                spans,
                ..
            } => {
                let pad = " ".repeat(*indent);
                let marker = match ordered_num {
                    Some(n) => format!("{}{}. ", pad, n),
                    None => format!("{}• ", pad),
                };
                let mut line_spans = vec![AnnotatedSpan {
                    span: Span::styled(marker, Style::default().fg(theme.accent)),
                    click: None,
                }];
                line_spans.extend(render_inline_annotated(
                    spans,
                    theme,
                    icons,
                    vault,
                    selected_link,
                    link_counter,
                ));
                out.push(AnnotatedLine {
                    spans: line_spans,
                    no_wrap: false,
                });
            }
            DocBlock::Task {
                indent,
                checked,
                spans,
                line,
                ..
            } => {
                let pad = " ".repeat(*indent);
                let box_icon = if *checked {
                    icons.checkbox_on
                } else {
                    icons.checkbox_off
                };
                let box_color = if *checked { theme.success } else { theme.warning };
                let mut line_spans = vec![
                    AnnotatedSpan {
                        span: Span::raw(pad),
                        click: None,
                    },
                    AnnotatedSpan {
                        span: Span::styled(format!("{} ", box_icon), Style::default().fg(box_color)),
                        click: Some(ClickTarget::ToggleTaskLine(*line)),
                    },
                ];
                let inner_spans = render_inline_annotated(
                    spans,
                    theme,
                    icons,
                    vault,
                    selected_link,
                    link_counter,
                );
                for sp in inner_spans {
                    let st = if *checked {
                        sp.span
                            .style
                            .fg(theme.fg_muted)
                            .add_modifier(Modifier::CROSSED_OUT)
                    } else {
                        sp.span.style
                    };
                    line_spans.push(AnnotatedSpan {
                        span: Span::styled(sp.span.content.into_owned(), st),
                        click: sp.click,
                    });
                }
                out.push(AnnotatedLine {
                    spans: line_spans,
                    no_wrap: false,
                });
            }
            DocBlock::Callout {
                kind, title, body, ..
            } => {
                let (icon, color) = match kind.as_str() {
                    "TIP" | "HINT" | "SUCCESS" => (icons.callout_tip, theme.success),
                    "WARNING" | "CAUTION" | "DANGER" | "BUG" => (icons.callout_warn, theme.warning),
                    "IMPORTANT" => (icons.mindmap, theme.accent_secondary),
                    _ => (icons.callout_note, theme.accent),
                };
                out.push(AnnotatedLine {
                    spans: vec![
                        AnnotatedSpan {
                            span: Span::styled("┃ ", Style::default().fg(color)),
                            click: None,
                        },
                        AnnotatedSpan {
                            span: Span::styled(
                                format!("{} {} ", icon, title),
                                Style::default().fg(color).add_modifier(Modifier::BOLD),
                            ),
                            click: None,
                        },
                    ],
                    no_wrap: false,
                });
                for bline in body {
                    let mut ls = vec![AnnotatedSpan {
                        span: Span::styled("┃ ", Style::default().fg(color)),
                        click: None,
                    }];
                    ls.extend(render_inline_annotated(
                        bline,
                        theme,
                        icons,
                        vault,
                        selected_link,
                        link_counter,
                    ));
                    out.push(AnnotatedLine {
                        spans: ls,
                        no_wrap: false,
                    });
                }
            }
            DocBlock::Blockquote { lines, .. } => {
                for qline in lines {
                    let mut ls = vec![AnnotatedSpan {
                        span: Span::styled("│ ", Style::default().fg(theme.fg_muted)),
                        click: None,
                    }];
                    for sp in render_inline_annotated(
                        qline,
                        theme,
                        icons,
                        vault,
                        selected_link,
                        link_counter,
                    ) {
                        ls.push(AnnotatedSpan {
                            span: Span::styled(
                                sp.span.content.into_owned(),
                                sp.span
                                    .style
                                    .fg(theme.fg_dim)
                                    .add_modifier(Modifier::ITALIC),
                            ),
                            click: sp.click,
                        });
                    }
                    out.push(AnnotatedLine {
                        spans: ls,
                        no_wrap: false,
                    });
                }
            }
            DocBlock::Table(table) => {
                out.extend(render_box_table_annotated(
                    table,
                    safe_w,
                    theme,
                    border_kind,
                    icons,
                    vault,
                    selected_link,
                    link_counter,
                ));
            }
            DocBlock::CodeBlock { lang, code, .. } => {
                // Live-render embedded ```base blocks inside Markdown notes!
                if lang.eq_ignore_ascii_case("base") {
                    if let Ok(spec) = parse_base_yaml(code) {
                        let ev = evaluate_base_view(&spec, 0, None, vault);
                        out.push(AnnotatedLine::plain(
                            Span::styled(
                                format!(" {} Embedded Base: {} ", icons.base_db, ev.view_name),
                                Style::default()
                                    .fg(theme.accent_secondary)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            true,
                        ));
                        let as_table = ParsedTable {
                            alignments: vec![ColumnAlign::Left; ev.headers.len()],
                            headers: ev.headers,
                            rows: ev.rows.into_iter().map(|r| r.cells).collect(),
                            start_line: 0,
                            end_line: 0,
                        };
                        out.extend(render_box_table_annotated(
                            &as_table,
                            safe_w,
                            theme,
                            border_kind,
                            icons,
                            vault,
                            None,
                            link_counter,
                        ));
                        continue;
                    }
                }

                let label = if lang.is_empty() { "code" } else { lang.as_str() };
                out.push(AnnotatedLine::plain(
                    Span::styled(format!("╭─ {} ", label), Style::default().fg(theme.fg_muted)),
                    true,
                ));
                for cline in code.lines() {
                    out.push(AnnotatedLine {
                        spans: vec![
                            AnnotatedSpan {
                                span: Span::styled("│ ", Style::default().fg(theme.fg_muted)),
                                click: None,
                            },
                            AnnotatedSpan {
                                span: Span::styled(
                                    cline.to_string(),
                                    Style::default().fg(theme.code_fg).bg(theme.code_bg),
                                ),
                                click: None,
                            },
                        ],
                        no_wrap: true,
                    });
                }
                out.push(AnnotatedLine::plain(
                    Span::styled("╰──────", Style::default().fg(theme.fg_muted)),
                    true,
                ));
            }
            DocBlock::EmbedBlock { link, .. } => {
                let cur_idx = *link_counter;
                *link_counter += 1;
                let is_sel = selected_link == Some(cur_idx);

                let resolved = vault.resolve_link_target(&link.target);
                let header_style = if is_sel {
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD)
                };
                out.push(AnnotatedLine {
                    spans: vec![AnnotatedSpan {
                        span: Span::styled(
                            format!("╭─ ❖ Embedded: {} ", link.display_text()),
                            header_style,
                        ),
                        click: Some(ClickTarget::FollowWikiLink {
                            target: link.target.clone(),
                            subpath: link.subpath.clone(),
                        }),
                    }],
                    no_wrap: true,
                });

                if embed_depth < 1 {
                    if let Some(rel) = resolved {
                        if let Some(embedded_note) = vault.notes.get(&rel) {
                            let sub_doc = parse_markdown_document(&embedded_note.raw_content);
                            let mut dummy = 9999usize;
                            let sub_lines = build_annotated_document(
                                &sub_doc,
                                safe_w.saturating_sub(4),
                                theme,
                                border_kind,
                                icons,
                                vault,
                                None,
                                &mut dummy,
                                embed_depth + 1,
                            );
                            for sl in sub_lines.into_iter().take(12) {
                                let mut row = vec![AnnotatedSpan {
                                    span: Span::styled(
                                        "│ ",
                                        Style::default().fg(theme.accent_secondary),
                                    ),
                                    click: None,
                                }];
                                row.extend(sl.spans);
                                out.push(AnnotatedLine {
                                    spans: row,
                                    no_wrap: sl.no_wrap,
                                });
                            }
                        } else {
                            let abs = vault.root.join(&rel);
                            if let Some(FilePreview::ImageHalfBlocks { lines, .. }) =
                                render_image_halfblocks_themed(
                                    &abs,
                                    (safe_w.saturating_sub(4) as u16).min(64),
                                    20,
                                    theme.bg_panel,
                                )
                            {
                                for img_line in lines {
                                    let mut row = vec![AnnotatedSpan {
                                        span: Span::styled(
                                            "│ ",
                                            Style::default().fg(theme.accent_secondary),
                                        ),
                                        click: None,
                                    }];
                                    row.extend(img_line.spans.into_iter().map(|s| AnnotatedSpan {
                                        span: s,
                                        click: None,
                                    }));
                                    out.push(AnnotatedLine {
                                        spans: row,
                                        no_wrap: true,
                                    });
                                }
                            } else {
                                out.push(AnnotatedLine {
                                    spans: vec![
                                        AnnotatedSpan {
                                            span: Span::styled(
                                                "│ ",
                                                Style::default().fg(theme.accent_secondary),
                                            ),
                                            click: None,
                                        },
                                        AnnotatedSpan {
                                            span: Span::styled(
                                                format!("Attachment: {} (Click to open / [d] download)", rel),
                                                Style::default().fg(theme.fg_dim),
                                            ),
                                            click: Some(ClickTarget::OpenFile(rel)),
                                        },
                                    ],
                                    no_wrap: true,
                                });
                            }
                        }
                    } else {
                        out.push(AnnotatedLine {
                            spans: vec![
                                AnnotatedSpan {
                                    span: Span::styled("│ ", Style::default().fg(theme.wikilink_missing)),
                                    click: None,
                                },
                                AnnotatedSpan {
                                    span: Span::styled(
                                        format!("Missing embed '{}' (Click to create)", link.target),
                                        Style::default().fg(theme.wikilink_missing),
                                    ),
                                    click: Some(ClickTarget::FollowWikiLink {
                                        target: link.target.clone(),
                                        subpath: link.subpath.clone(),
                                    }),
                                },
                            ],
                            no_wrap: true,
                        });
                    }
                }
                out.push(AnnotatedLine::plain(
                    Span::styled("╰────────────", Style::default().fg(theme.accent_secondary)),
                    true,
                ));
            }
            DocBlock::ImageBlock {
                target,
                caption,
                size_hint,
                ..
            } => {
                let resolved = vault.resolve_image_target(target, note_folder);
                let (max_cols, max_rows) = match size_hint {
                    Some(hint) => hint.resolve_bounds(safe_w),
                    None => ((safe_w.saturating_sub(2) as u16).clamp(16, 68), 20),
                };

                if let Some(rel) = resolved {
                    let abs = vault.root.join(&rel);
                    if let Some(FilePreview::ImageHalfBlocks {
                        width_px,
                        height_px,
                        lines,
                    }) = render_image_halfblocks_themed(&abs, max_cols, max_rows, theme.bg_panel)
                    {
                        for img_line in lines {
                            let mut row = vec![AnnotatedSpan {
                                span: Span::raw(" "),
                                click: None,
                            }];
                            row.extend(img_line.spans.into_iter().map(|s| AnnotatedSpan {
                                span: s,
                                click: Some(ClickTarget::OpenFile(rel.clone())),
                            }));
                            out.push(AnnotatedLine {
                                spans: row,
                                no_wrap: true,
                            });
                        }
                        let cap_label = caption
                            .as_deref()
                            .filter(|c| !c.trim().is_empty())
                            .unwrap_or_else(|| {
                                rel.rsplit_once('/').map(|(_, n)| n).unwrap_or(&rel)
                            });
                        let size_badge = size_hint
                            .map(|h| format!(" · {}", h.label()))
                            .unwrap_or_default();
                        out.push(AnnotatedLine {
                            spans: vec![
                                AnnotatedSpan {
                                    span: Span::styled(
                                        format!(" {} ", icons.image_file),
                                        Style::default().fg(theme.h4),
                                    ),
                                    click: Some(ClickTarget::OpenFile(rel.clone())),
                                },
                                AnnotatedSpan {
                                    span: Span::styled(
                                        cap_label.to_string(),
                                        Style::default()
                                            .fg(theme.fg_dim)
                                            .add_modifier(Modifier::ITALIC),
                                    ),
                                    click: Some(ClickTarget::OpenFile(rel.clone())),
                                },
                                AnnotatedSpan {
                                    span: Span::styled(
                                        format!("  ({}×{} px{})", width_px, height_px, size_badge),
                                        Style::default().fg(theme.fg_muted),
                                    ),
                                    click: Some(ClickTarget::OpenFile(rel)),
                                },
                            ],
                            no_wrap: true,
                        });
                    } else {
                        out.push(AnnotatedLine {
                            spans: vec![AnnotatedSpan {
                                span: Span::styled(
                                    format!(
                                        " {} Image '{}' (unable to decode — click to inspect)",
                                        icons.image_file, rel
                                    ),
                                    Style::default().fg(theme.warning),
                                ),
                                click: Some(ClickTarget::OpenFile(rel)),
                            }],
                            no_wrap: true,
                        });
                    }
                } else {
                    let is_remote =
                        target.starts_with("http://") || target.starts_with("https://");
                    let msg = if is_remote {
                        format!(
                            " {} Remote image: {} (use :fetch to save locally into Attachments/)",
                            icons.image_file, target
                        )
                    } else {
                        format!(
                            " {} Missing image '{}' — press [I] or Ctrl+G to embed a vault image",
                            icons.image_file, target
                        )
                    };
                    out.push(AnnotatedLine::plain(
                        Span::styled(msg, Style::default().fg(theme.wikilink_missing)),
                        false,
                    ));
                }
            }
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
pub fn render_box_table(
    table: &ParsedTable,
    available_width: usize,
    theme: &Theme,
    border_kind: BorderKind,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
) -> Vec<Line<'static>> {
    render_box_table_annotated(
        table,
        available_width,
        theme,
        border_kind,
        icons,
        vault,
        selected_link,
        link_counter,
    )
    .into_iter()
    .map(|al| Line::from(al.spans.into_iter().map(|s| s.span).collect::<Vec<_>>()))
    .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn render_box_table_annotated(
    table: &ParsedTable,
    available_width: usize,
    theme: &Theme,
    border_kind: BorderKind,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
) -> Vec<AnnotatedLine> {
    let cols = table.col_count();
    if cols == 0 {
        return Vec::new();
    }

    let widths = table.compute_render_widths(available_width, rendered_inline_width);
    let bc = border_kind.table_chars();
    let bstyle = Style::default().fg(theme.table_border);

    let build_rule = |left: char, mid: char, right: char, fill: char| -> AnnotatedLine {
        let mut s = String::new();
        s.push(left);
        for (i, &w) in widths.iter().enumerate() {
            s.push_str(&fill.to_string().repeat(w + 2));
            if i + 1 < cols {
                s.push(mid);
            }
        }
        s.push(right);
        AnnotatedLine::plain(Span::styled(s, bstyle), true)
    };

    let mut out = Vec::with_capacity(table.rows.len() + 4);
    out.push(build_rule(bc.top_left, bc.top_mid, bc.top_right, bc.horiz));

    // Header Row
    let mut h_spans = Vec::new();
    h_spans.push(AnnotatedSpan {
        span: Span::styled(bc.vert.to_string(), bstyle),
        click: None,
    });
    for c in 0..cols {
        let cell_text = fit_plain_cell(&clean_cell_text(&table.headers[c]), widths[c]);
        let padded = pad_str(&cell_text, widths[c], table.alignments[c]);
        h_spans.push(AnnotatedSpan {
            span: Span::styled(
                format!(" {} ", padded),
                Style::default()
                    .fg(theme.table_header_fg)
                    .bg(theme.table_header_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            click: None,
        });
        h_spans.push(AnnotatedSpan {
            span: Span::styled(bc.vert.to_string(), bstyle),
            click: None,
        });
    }
    out.push(AnnotatedLine {
        spans: h_spans,
        no_wrap: true,
    });
    out.push(build_rule(bc.mid_left, bc.mid_mid, bc.mid_right, bc.horiz));

    // Data Rows (with clickable `[[Wikilinks]]` preserved right inside table cells!)
    for (r_idx, row) in table.rows.iter().enumerate() {
        let row_bg = if r_idx % 2 == 1 {
            theme.table_alt_bg
        } else {
            theme.bg_panel
        };
        let mut r_spans = Vec::new();
        r_spans.push(AnnotatedSpan {
            span: Span::styled(bc.vert.to_string(), bstyle),
            click: None,
        });

        for c in 0..cols {
            let raw = row.get(c).map(|s| s.as_str()).unwrap_or("");
            let parsed_spans = crate::markdown::parse_inline_spans(raw, 0);
            let natural_w: usize = parsed_spans.iter().map(|s| s.rendered_width()).sum();

            r_spans.push(AnnotatedSpan {
                span: Span::styled(" ", Style::default().bg(row_bg)),
                click: None,
            });
            if natural_w <= widths[c] {
                let diff = widths[c] - natural_w;
                let (pad_l, pad_r) = match table.alignments[c] {
                    ColumnAlign::Left => (0, diff),
                    ColumnAlign::Right => (diff, 0),
                    ColumnAlign::Center => (diff / 2, diff - diff / 2),
                };
                if pad_l > 0 {
                    r_spans.push(AnnotatedSpan {
                        span: Span::styled(" ".repeat(pad_l), Style::default().bg(row_bg)),
                        click: None,
                    });
                }
                for sp in render_inline_annotated(
                    &parsed_spans,
                    theme,
                    icons,
                    vault,
                    selected_link,
                    link_counter,
                ) {
                    r_spans.push(AnnotatedSpan {
                        span: Span::styled(sp.span.content.into_owned(), sp.span.style.bg(row_bg)),
                        click: sp.click,
                    });
                }
                if pad_r > 0 {
                    r_spans.push(AnnotatedSpan {
                        span: Span::styled(" ".repeat(pad_r), Style::default().bg(row_bg)),
                        click: None,
                    });
                }
            } else {
                // Even if truncated, preserve clickability if this cell contains a wikilink!
                let cell_link = parsed_spans.iter().find_map(|sp| match sp {
                    InlineSpan::WikiLink(wl) => Some(ClickTarget::FollowWikiLink {
                        target: wl.target.clone(),
                        subpath: wl.subpath.clone(),
                    }),
                    _ => None,
                });
                let fitted = fit_plain_cell(&clean_cell_text(raw), widths[c]);
                let padded = pad_str(&fitted, widths[c], table.alignments[c]);
                r_spans.push(AnnotatedSpan {
                    span: Span::styled(
                        padded,
                        Style::default()
                            .fg(if cell_link.is_some() {
                                theme.wikilink
                            } else {
                                theme.fg
                            })
                            .bg(row_bg),
                    ),
                    click: cell_link,
                });
            }
            r_spans.push(AnnotatedSpan {
                span: Span::styled(" ", Style::default().bg(row_bg)),
                click: None,
            });
            r_spans.push(AnnotatedSpan {
                span: Span::styled(bc.vert.to_string(), bstyle),
                click: None,
            });
        }
        out.push(AnnotatedLine {
            spans: r_spans,
            no_wrap: true,
        });
    }

    out.push(build_rule(bc.bot_left, bc.bot_mid, bc.bot_right, bc.horiz));
    out
}

fn render_inline_annotated(
    spans: &[InlineSpan],
    theme: &Theme,
    icons: &IconSet,
    vault: &VaultIndex,
    selected_link: Option<usize>,
    link_counter: &mut usize,
) -> Vec<AnnotatedSpan> {
    let mut out = Vec::with_capacity(spans.len());
    for sp in spans {
        match sp {
            InlineSpan::Text(s) => out.push(AnnotatedSpan {
                span: Span::styled(s.clone(), Style::default().fg(theme.fg)),
                click: None,
            }),
            InlineSpan::Bold(s) => out.push(AnnotatedSpan {
                span: Span::styled(
                    s.clone(),
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                ),
                click: None,
            }),
            InlineSpan::Italic(s) => out.push(AnnotatedSpan {
                span: Span::styled(
                    s.clone(),
                    Style::default()
                        .fg(theme.fg_dim)
                        .add_modifier(Modifier::ITALIC),
                ),
                click: None,
            }),
            InlineSpan::Strike(s) => out.push(AnnotatedSpan {
                span: Span::styled(
                    s.clone(),
                    Style::default()
                        .fg(theme.fg_muted)
                        .add_modifier(Modifier::CROSSED_OUT),
                ),
                click: None,
            }),
            InlineSpan::Highlight(s) => out.push(AnnotatedSpan {
                span: Span::styled(
                    s.clone(),
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.warning)
                        .add_modifier(Modifier::BOLD),
                ),
                click: None,
            }),
            InlineSpan::Code(s) => out.push(AnnotatedSpan {
                span: Span::styled(
                    format!("`{}`", s),
                    Style::default().fg(theme.code_fg).bg(theme.code_bg),
                ),
                click: None,
            }),
            InlineSpan::WikiLink(wl) => {
                let idx = *link_counter;
                *link_counter += 1;
                let exists = wl.target.is_empty() || vault.resolve_link_target(&wl.target).is_some();
                let is_sel = selected_link == Some(idx);
                let base_fg = if exists {
                    theme.wikilink
                } else {
                    theme.wikilink_missing
                };
                let style = if is_sel {
                    Style::default()
                        .fg(theme.bg)
                        .bg(base_fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(base_fg)
                        .add_modifier(Modifier::UNDERLINED)
                };
                out.push(AnnotatedSpan {
                    span: Span::styled(format!("‹{}›", wl.display_text()), style),
                    click: Some(ClickTarget::FollowWikiLink {
                        target: wl.target.clone(),
                        subpath: wl.subpath.clone(),
                    }),
                });
            }
            InlineSpan::Image { alt, target } => {
                let lbl = if alt.trim().is_empty() {
                    target.as_str()
                } else {
                    alt.as_str()
                };
                let resolved = vault.resolve_image_target(target, None);
                let style = if resolved.is_some() {
                    Style::default()
                        .fg(theme.h4)
                        .add_modifier(Modifier::UNDERLINED)
                } else {
                    Style::default().fg(theme.wikilink_missing)
                };
                out.push(AnnotatedSpan {
                    span: Span::styled(format!("{} {}", icons.image_file, lbl), style),
                    click: resolved.map(ClickTarget::OpenFile),
                });
            }
            InlineSpan::ExternalLink { label, .. } => out.push(AnnotatedSpan {
                span: Span::styled(
                    format!("{}↗", label),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::UNDERLINED),
                ),
                click: None,
            }),
            InlineSpan::Tag(t) => out.push(AnnotatedSpan {
                span: Span::styled(
                    format!("♯{}", t),
                    Style::default().fg(theme.tag_fg).bg(theme.tag_bg),
                ),
                click: None,
            }),
        }
    }
    out
}

fn clean_cell_text(raw: &str) -> String {
    let spans = crate::markdown::parse_inline_spans(raw, 0);
    let mut s = String::new();
    for sp in spans {
        match sp {
            InlineSpan::Text(t)
            | InlineSpan::Bold(t)
            | InlineSpan::Italic(t)
            | InlineSpan::Strike(t)
            | InlineSpan::Highlight(t)
            | InlineSpan::Code(t) => s.push_str(&t),
            InlineSpan::WikiLink(wl) => s.push_str(&wl.display_text()),
            InlineSpan::Image { alt, target } => {
                if alt.trim().is_empty() {
                    s.push_str(&target);
                } else {
                    s.push_str(&alt);
                }
            }
            InlineSpan::ExternalLink { label, .. } => s.push_str(&label),
            InlineSpan::Tag(t) => {
                s.push('#');
                s.push_str(&t);
            }
        }
    }
    s
}

fn fit_plain_cell(s: &str, max_w: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut cur_w = 0usize;
    let limit = max_w.saturating_sub(1);
    for ch in s.chars() {
        let cw = UnicodeWidthStr::width(ch.to_string().as_str());
        if cur_w + cw > limit {
            break;
        }
        out.push(ch);
        cur_w += cw;
    }
    out.push('…');
    out
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let mut t: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        t.push('…');
        t
    }
}

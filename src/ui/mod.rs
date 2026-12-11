pub mod base_view;
pub mod mindmap_view;
pub mod note_view;
pub mod settings_view;
pub mod todo_view;
pub mod transfer_view;
pub mod vault_view;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{
    ActiveTab, App, BrowsePurpose, ClickTarget, ModalOverlay, VaultHubMode, VaultHubState,
    format_path_with_tilde,
};
use crate::markdown::parse_markdown_document;
use crate::seed::VaultTemplate;
use crate::vault::preview::{
    FilePreview, format_human_size, render_image_halfblocks_themed,
};
use note_view::render_parsed_document;
use unicode_width::UnicodeWidthStr;

pub fn draw(f: &mut Frame, app: &App) {
    app.clear_click_regions();
    let size = f.area();
    let bg_block = Block::default().style(Style::default().bg(app.theme.bg).fg(app.theme.fg));
    f.render_widget(bg_block, size);

    let header_h = if app.config.compact_mode { 1 } else { 3 };
    let footer_h = if app.config.compact_mode { 1 } else { 2 };

    let root_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_h),
            Constraint::Min(6),
            Constraint::Length(footer_h),
        ])
        .split(size);

    draw_top_bar(f, root_chunks[0], app);

    match app.tab {
        ActiveTab::Vault => vault_view::draw_vault_tab(f, root_chunks[1], app),
        ActiveTab::Note => note_view::draw_note_tab(f, root_chunks[1], app),
        ActiveTab::Todos => todo_view::draw_todos_tab(f, root_chunks[1], app),
        ActiveTab::Bases => base_view::draw_bases_tab(f, root_chunks[1], app),
        ActiveTab::MindMap => mindmap_view::draw_mindmap_tab(f, root_chunks[1], app),
        ActiveTab::Transfers => transfer_view::draw_transfers_tab(f, root_chunks[1], app),
        ActiveTab::Settings => settings_view::draw_settings_tab(f, root_chunks[1], app),
    }

    draw_status_deck(f, root_chunks[2], app);
    draw_modal_overlay(f, size, app);

    // Capture exact rendered screen text BEFORE painting drag-selection highlight!
    app.capture_screen_buffer(f.buffer_mut());
    draw_selection_overlay(f, app);
}

fn draw_selection_overlay(f: &mut Frame, app: &App) {
    let Some(sel) = app.selection else {
        return;
    };
    if !sel.is_non_empty() {
        return;
    }
    let buf = f.buffer_mut();
    let area = *buf.area();
    let ((_, sr), (_, er)) = sel.normalized();
    let y_start = sr.max(area.y);
    let y_end = er.min(area.y.saturating_add(area.height).saturating_sub(1));
    let x_start = area.x;
    let x_end = area.x.saturating_add(area.width).saturating_sub(1);

    for y in y_start..=y_end {
        for x in x_start..=x_end {
            if sel.contains_cell(x, y) {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_style(
                        Style::default()
                            .fg(app.theme.bg)
                            .bg(app.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    );
                }
            }
        }
    }
}

fn draw_top_bar(f: &mut Frame, area: Rect, app: &App) {
    let icons = app.icons();
    let content_x = if app.config.compact_mode {
        area.x
    } else {
        area.x + 1
    };
    let content_y = if app.config.compact_mode {
        area.y
    } else {
        area.y + 1
    };

    let mut cur_x = content_x;
    let logo_text = format!(" {} ORBIT KB ", icons.orbit_logo);
    cur_x = cur_x.saturating_add(UnicodeWidthStr::width(logo_text.as_str()) as u16 + 2);

    let mut spans = vec![
        Span::styled(
            logo_text,
            Style::default()
                .fg(app.theme.bg)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
    ];

    // Clickable Back / Forward history buttons (`◀` / `▶`)!
    if !app.nav_back_stack.is_empty() || !app.nav_forward_stack.is_empty() {
        let back_txt = " ◀ ";
        let back_w = UnicodeWidthStr::width(back_txt) as u16;
        let back_style = if !app.nav_back_stack.is_empty() {
            app.register_click_region(
                Rect::new(cur_x, content_y, back_w, 1),
                ClickTarget::NavigateBack,
            );
            Style::default()
                .fg(app.theme.accent)
                .bg(app.theme.bg_elevated)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_muted)
                .bg(app.theme.bg_panel)
        };
        spans.push(Span::styled(back_txt, back_style));
        cur_x = cur_x.saturating_add(back_w);

        let fwd_txt = " ▶ ";
        let fwd_w = UnicodeWidthStr::width(fwd_txt) as u16;
        let fwd_style = if !app.nav_forward_stack.is_empty() {
            app.register_click_region(
                Rect::new(cur_x, content_y, fwd_w, 1),
                ClickTarget::NavigateForward,
            );
            Style::default()
                .fg(app.theme.accent)
                .bg(app.theme.bg_elevated)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_muted)
                .bg(app.theme.bg_panel)
        };
        spans.push(Span::styled(fwd_txt, fwd_style));
        spans.push(Span::raw(" "));
        cur_x = cur_x.saturating_add(fwd_w + 1);
    }

    for tab in ActiveTab::ALL {
        let is_active = app.tab == tab;
        let style = if is_active {
            Style::default()
                .fg(app.theme.bg)
                .bg(app.theme.accent_secondary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_dim)
                .bg(app.theme.bg_elevated)
        };
        let pill = format!(" {} ", tab.label());
        let pw = UnicodeWidthStr::width(pill.as_str()) as u16;
        app.register_click_region(
            Rect::new(cur_x, content_y, pw, 1),
            ClickTarget::SwitchTab(tab),
        );
        cur_x = cur_x.saturating_add(pw + 1);
        spans.push(Span::styled(pill, style));
        spans.push(Span::raw(" "));
    }

    let dl_status = if app.config.server.enabled {
        if let Some(addr) = app.transfer_reg.actual_addr() {
            format!(" {} {} ", icons.server_on, addr)
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let vault_name = app
        .vault
        .root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Vault");
    spans.push(Span::styled(
        format!(" │ {} · {}{}", vault_name, app.theme.name, dl_status),
        Style::default().fg(app.theme.fg_muted),
    ));

    if app.config.compact_mode {
        f.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::default().bg(app.theme.bg_panel)),
            area,
        );
    } else {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(app.config.border_style.to_border_type())
            .border_style(Style::default().fg(app.theme.border))
            .style(Style::default().bg(app.theme.bg_panel));
        f.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
    }
}

fn draw_status_deck(f: &mut Frame, area: Rect, app: &App) {
    let mode_badge = if let Some(ed) = &app.editor {
        (
            format!(" {} ", ed.mode.label()),
            if ed.mode == crate::editor::EditorMode::Insert {
                app.theme.success
            } else {
                app.theme.warning
            },
        )
    } else {
        (" VIEW ".to_string(), app.theme.accent)
    };

    let active_meta = if let Some(rel) = &app.active_file {
        if let Some(note) = app.vault.notes.get(rel) {
            let bl = app
                .vault
                .backlinks
                .get(rel)
                .map(|b| b.len())
                .unwrap_or(0);
            format!(
                " {}  ·  {}w  ·  {} links  ·  {} backlinks ",
                rel,
                note.word_count,
                note.wikilinks.len(),
                bl
            )
        } else if let Some(todo) = app.todo_doc_for(rel) {
            let (done, total) = todo.counts();
            format!(" {}  ·  {}/{} done ({}%) ", rel, done, total, todo.completion_pct())
        } else {
            format!(" {} ", rel)
        }
    } else {
        " Vault Ready ".to_string()
    };

    let line1 = Line::from(vec![
        Span::styled(
            mode_badge.0,
            Style::default()
                .fg(app.theme.bg)
                .bg(mode_badge.1)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            active_meta,
            Style::default()
                .fg(app.theme.fg)
                .bg(app.theme.bg_elevated),
        ),
        Span::styled(
            "  [/] Search  [y] Copy  [Y] Copy All  Drag: Select  [e] Edit  [V] Vault  [?] Help ",
            Style::default().fg(app.theme.fg_muted),
        ),
    ]);

    if app.config.compact_mode {
        f.render_widget(
            Paragraph::new(line1).style(Style::default().bg(app.theme.bg_panel)),
            area,
        );
    } else {
        let line2 = Line::from(Span::styled(
            format!(" {}", app.status_msg),
            Style::default().fg(app.theme.accent),
        ));
        f.render_widget(
            Paragraph::new(vec![line1, line2]).style(Style::default().bg(app.theme.bg_panel)),
            area,
        );
    }
}

fn draw_modal_overlay(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    match &app.modal {
        ModalOverlay::None => {}
        ModalOverlay::Help => {
            let rect = centered_rect(76, 80, area);
            f.render_widget(Clear, rect);
            let help_lines = vec![
                Line::from(Span::styled(
                    " ◎ Orbit Knowledge Base — Keybindings & Commands",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                section_header("Global Navigation", &app.theme),
                key_row("1..7", "Switch tabs: Vault · Note · Todos · Bases · Mind Map · Settings · Remote", &app.theme),
                key_row("V / :vault", "Point Orbit KB to any Obsidian vault or create a starter vault", &app.theme),
                key_row("Drag / y / Y", "Mouse drag-select text · [y] Copy selection/view · [Y] Copy All as displayed", &app.theme),
                key_row("/", "Fuzzy finder across titles, YAML aliases, #tags, .todo tasks, and full text", &app.theme),
                key_row(":", "Command prompt (:vault, :todo, :image, :daily, :update, :fmt, :remote, :w, :q!, :q)", &app.theme),
                key_row(":doctor", "Editing check: every file that can't be opened, typed in or saved — and why", &app.theme),
                key_row("t / T / i", "Cycle Orbit themes (forward / backward) & icon sets (Unicode/Nerd/ASCII)", &app.theme),
                key_row("Alt+D", "Open or create today's Daily Note", &app.theme),
                key_row("Alt+← / Backspace", "Navigate backward in [[Wikilink]] history", &app.theme),
                Line::from(""),
                section_header("Vault Explorer, Notes & .todo Checklists (Tabs 1, 2 & 3)", &app.theme),
                key_row("n / O / N", "New Note · New .todo Checklist · New Folder (in 1 Vault)", &app.theme),
                key_row("e / E", "Edit in right-side pane (Tab 1) or full Note editor (Tab 2) / External $EDITOR", &app.theme),
                key_row("I / Ctrl+G", "Embed image inline via interactive Image Picker (Obsidian ![[img]] & Markdown)", &app.theme),
                key_row("F / Ctrl+T", "Smart Table Finder & Formatter — aligns jagged Markdown tables!", &app.theme),
                key_row("p / b / [ ]", "YAML Frontmatter Property Editor · Backlinks drawer & cycle", &app.theme),
                key_row("Tab / Enter", "Select & follow [[Wikilinks]] (auto-creates missing notes!)", &app.theme),
                key_row("Space / a / e / x", "Todos (Tab 3): Check off (logs timestamp) · Add · Edit · Delete task", &app.theme),
                key_row("J / K / f / h", "Todos (Tab 3): Reorder task · Filter (All/Open/Done) · Toggle Activity Log", &app.theme),
                Line::from(""),
                section_header("Obsidian .base & Mind Map / Graph / .canvas (Tabs 4 & 5)", &app.theme),
                key_row("v / Tab (Tab 4)", "Switch .base layout (Table · Cards · Kanban · List) & views", &app.theme),
                key_row("m (Tab 5)", "Cycle Heading Mind Map · [[Wikilink]] Graph · Obsidian .canvas", &app.theme),
                key_row("a / A / r / x", "Mind Map: Add idea · Add sibling · Rename · Tick task (saved to the note)", &app.theme),
                key_row("z / ⌫ / o / p", "Mind Map: Focus branch · Zoom out · Dive into linked note · Inspector", &app.theme),
                key_row("L / c / Space / e", "Mind Map: Auto/Radial/Tree · Organic/Cards · Fold branch · Fold/Expand all", &app.theme),
                key_row("↵ / ⌫ / o / [ ]", "Link Map: Travel to note · Back · Open note · Fewer/more hops", &app.theme),
                key_row("g / L / # / O / f", "Graph: Local/Global · Link Map/Force/Radial · Tags · Orphans · Filter", &app.theme),
                key_row("a / A / e / c / x", "Canvas: Add card · Add file · Edit · Connect edge · Delete · HJKL move", &app.theme),
                Line::from(""),
                section_header("Optional: SSH & Remote Access (Tab 7)", &app.theme),
                key_row("E", "Enable or disable the optional SSH / HTTP File Transfer Server", &app.theme),
                key_row("d / Z / P", "Share expiring download link · Vault .zip · Web Upload/Download Portal", &app.theme),
                key_row("U / O / B / u", "Cloudflare Tunnel URL · OSC 52 SSH Clipboard · Bind Addr · Fetch URL", &app.theme),
            ];
            let p = Paragraph::new(help_lines)
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(Style::default().fg(app.theme.accent))
                        .style(Style::default().bg(app.theme.bg_elevated))
                        .title(" Help — Press Esc or ? to close "),
                );
            f.render_widget(p, rect);
        }
        ModalOverlay::Report {
            title,
            lines,
            scroll,
        } => {
            use crate::vault::editability::Severity;
            let rect = centered_rect(84, 80, area);
            f.render_widget(Clear, rect);
            let width = rect.width.saturating_sub(4).max(20) as usize;
            let mut body: Vec<Line> = Vec::new();
            for (i, (sev, text)) in lines.iter().enumerate() {
                let color = match sev {
                    Severity::Error => app.theme.error,
                    Severity::Warning => app.theme.warning,
                    Severity::Info if i == 0 => app.theme.success,
                    Severity::Info => app.theme.fg_dim,
                };
                let mut style = Style::default().fg(color);
                if i == 0 || !text.starts_with(' ') {
                    style = style.add_modifier(Modifier::BOLD);
                }
                for row in wrap_hanging(text, width) {
                    body.push(Line::from(Span::styled(format!(" {row}"), style)));
                }
            }
            let p = Paragraph::new(body)
                .scroll((*scroll as u16, 0))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(Style::default().fg(app.theme.accent))
                        .style(Style::default().bg(app.theme.bg_elevated))
                        .title(title.as_str()),
                );
            f.render_widget(p, rect);
        }
        ModalOverlay::FuzzySearch {
            query,
            selected,
            results,
        } => {
            let rect = centered_rect(84, 76, area);
            f.render_widget(Clear, rect);
            let outer = Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(Style::default().fg(app.theme.accent))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    " ⌕ Orbit Fuzzy Search (Titles · Aliases · #Tags · Full Text) ",
                    app.theme.title_style(true),
                ));
            let inner = outer.inner(rect);
            f.render_widget(outer, rect);

            let v_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(2), Constraint::Min(4)])
                .split(inner);

            let input_line = Paragraph::new(Line::from(vec![
                Span::styled(
                    " > ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(query.clone(), Style::default().fg(app.theme.fg)),
                Span::styled("▌", Style::default().fg(app.theme.accent)),
            ]));
            f.render_widget(input_line, v_chunks[0]);

            let h_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
                .split(v_chunks[1]);

            let items: Vec<ListItem> = results
                .iter()
                .map(|r| {
                    ListItem::new(vec![
                        Line::from(Span::styled(
                            format!(" ◈ {}", r.title),
                            Style::default()
                                .fg(app.theme.wikilink)
                                .add_modifier(Modifier::BOLD),
                        )),
                        Line::from(Span::styled(
                            format!("   {}", r.subtitle),
                            Style::default().fg(app.theme.fg_muted),
                        )),
                    ])
                })
                .collect();
            let mut lstate = ListState::default();
            if !results.is_empty() {
                lstate.select(Some(*selected));
            }
            let list = List::new(items)
                .highlight_style(Style::default().bg(app.theme.bg_selection))
                .block(
                    Block::default()
                        .borders(Borders::RIGHT)
                        .border_style(Style::default().fg(app.theme.border)),
                );
            f.render_stateful_widget(list, h_chunks[0], &mut lstate);

            // Live Preview of highlighted search result!
            if let Some(hit) = results.get(*selected) {
                if let Some(note) = app.vault.notes.get(&hit.rel_path) {
                    let doc = parse_markdown_document(&note.raw_content);
                    let mut lc = 0usize;
                    let lines = render_parsed_document(
                        &doc,
                        h_chunks[1].width.saturating_sub(2) as usize,
                        &app.theme,
                        app.config.border_style,
                        &app.icons(),
                        &app.vault,
                        None,
                        &mut lc,
                        0,
                    );
                    let scroll = hit.line.unwrap_or(0) as u16;
                    f.render_widget(
                        Paragraph::new(lines)
                            .scroll((scroll, 0))
                            .wrap(Wrap { trim: false }),
                        h_chunks[1],
                    );
                }
            }
        }
        ModalOverlay::ImagePicker {
            query,
            selected,
            size,
            use_markdown_syntax,
        } => {
            let rect = centered_rect(84, 78, area);
            f.render_widget(Clear, rect);
            let icons = app.icons();
            let imgs = app.filtered_vault_images(query);
            let outer = Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(Style::default().fg(app.theme.accent))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    format!(
                        " {} Embed Image Inline ({} vault image{}) ",
                        icons.image_file,
                        imgs.len(),
                        if imgs.len() == 1 { "" } else { "s" }
                    ),
                    app.theme.title_style(true),
                ))
                .title_bottom(Span::styled(
                    " [↑/↓] Select · [Enter] Embed · [←/→] Size · [Tab] Syntax · [Esc] Cancel ",
                    Style::default().fg(app.theme.fg_muted),
                ));
            let inner = outer.inner(rect);
            f.render_widget(outer, rect);

            let v_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(2), Constraint::Min(6), Constraint::Length(2)])
                .split(inner);

            let size_label = size.map(|s| s.label()).unwrap_or("Auto");
            let syntax_label = if *use_markdown_syntax {
                "Markdown ![alt](path)"
            } else {
                "Obsidian ![[file]]"
            };

            let filter_bar = Paragraph::new(Line::from(vec![
                Span::styled(
                    " Filter > ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(query.clone(), Style::default().fg(app.theme.fg)),
                Span::styled("▌", Style::default().fg(app.theme.accent)),
                Span::styled("   │ Size [←/→]: ", Style::default().fg(app.theme.fg_muted)),
                Span::styled(
                    format!(" {} ", size_label),
                    Style::default()
                        .fg(app.theme.bg)
                        .bg(app.theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  Syntax [Tab]: ", Style::default().fg(app.theme.fg_muted)),
                Span::styled(
                    format!(" {} ", syntax_label),
                    Style::default()
                        .fg(app.theme.accent)
                        .bg(app.theme.bg_elevated),
                ),
            ]));
            f.render_widget(filter_bar, v_chunks[0]);

            let h_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
                .split(v_chunks[1]);

            if imgs.is_empty() {
                let empty = Paragraph::new(vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        "  No matching images found in this vault.",
                        Style::default().fg(app.theme.fg_dim),
                    )),
                    Line::from(Span::styled(
                        "  Add .png/.jpg/.webp/.gif files to Attachments/ or use :fetch <url>.",
                        Style::default().fg(app.theme.fg_muted),
                    )),
                ]);
                f.render_widget(empty, h_chunks[0]);
            } else {
                let items: Vec<ListItem> = imgs
                    .iter()
                    .map(|img| {
                        ListItem::new(vec![
                            Line::from(vec![
                                Span::styled(
                                    format!(" {} ", icons.image_file),
                                    Style::default().fg(app.theme.h4),
                                ),
                                Span::styled(
                                    img.name.clone(),
                                    Style::default()
                                        .fg(app.theme.fg)
                                        .add_modifier(Modifier::BOLD),
                                ),
                            ]),
                            Line::from(Span::styled(
                                format!(
                                    "   {}  ({})",
                                    img.rel_path,
                                    format_human_size(img.size_bytes)
                                ),
                                Style::default().fg(app.theme.fg_muted),
                            )),
                        ])
                    })
                    .collect();
                let mut lstate = ListState::default();
                lstate.select(Some((*selected).min(imgs.len() - 1)));
                let list = List::new(items)
                    .highlight_style(Style::default().bg(app.theme.bg_selection))
                    .block(
                        Block::default()
                            .borders(Borders::RIGHT)
                            .border_style(Style::default().fg(app.theme.border)),
                    );
                f.render_stateful_widget(list, h_chunks[0], &mut lstate);

                // Live Truecolor Half-Block Preview on right!
                let sel_idx = (*selected).min(imgs.len() - 1);
                if let Some(img) = imgs.get(sel_idx) {
                    let prev_area = Rect::new(
                        h_chunks[1].x + 1,
                        h_chunks[1].y,
                        h_chunks[1].width.saturating_sub(2),
                        h_chunks[1].height,
                    );
                    let (req_cols, req_rows) = match size {
                        Some(hint) => {
                            let (c, r) = hint.resolve_bounds(prev_area.width as usize);
                            (c.min(prev_area.width), r.min(prev_area.height.saturating_sub(2)))
                        }
                        None => (
                            prev_area.width.min(64),
                            prev_area.height.saturating_sub(2).min(20),
                        ),
                    };
                    if let Some(FilePreview::ImageHalfBlocks {
                        width_px,
                        height_px,
                        mut lines,
                    }) = render_image_halfblocks_themed(
                        &img.abs_path,
                        req_cols.max(8),
                        req_rows.max(4),
                        app.theme.bg_panel,
                    ) {
                        lines.insert(
                            0,
                            Line::from(Span::styled(
                                format!(
                                    " Live Preview — {} ({}×{} px)",
                                    img.name, width_px, height_px
                                ),
                                Style::default().fg(app.theme.fg_dim),
                            )),
                        );
                        f.render_widget(Paragraph::new(lines), prev_area);
                    }

                    let snippet = app.format_image_embed(img, *size, *use_markdown_syntax);
                    let snippet_bar = Paragraph::new(Line::from(vec![
                        Span::styled(" Will insert: ", Style::default().fg(app.theme.fg_muted)),
                        Span::styled(
                            snippet,
                            Style::default()
                                .fg(app.theme.success)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]))
                    .block(
                        Block::default()
                            .borders(Borders::TOP)
                            .border_style(Style::default().fg(app.theme.border)),
                    );
                    f.render_widget(snippet_bar, v_chunks[2]);
                }
            }
        }
        ModalOverlay::CommandPrompt { input } => {
            let rect = Rect::new(
                area.x + 2,
                area.height.saturating_sub(4),
                area.width.saturating_sub(4),
                3,
            );
            f.render_widget(Clear, rect);
            let p = Paragraph::new(Line::from(vec![
                Span::styled(
                    " :",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(input.clone(), Style::default().fg(app.theme.fg)),
                Span::styled("▌", Style::default().fg(app.theme.accent)),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(Style::default().fg(app.theme.accent))
                    .style(Style::default().bg(app.theme.bg_elevated))
                    .title(" Command (:vault :daily :update :install :new :fmt :fmt-all :theme :remote :w :q) "),
            );
            f.render_widget(p, rect);
        }
        ModalOverlay::InputDialog {
            title,
            prompt,
            value,
            ..
        } => {
            let rect = centered_rect(64, 24, area);
            f.render_widget(Clear, rect);
            let lines = vec![
                Line::from(Span::styled(
                    format!(" {}", prompt),
                    Style::default().fg(app.theme.fg_dim),
                )),
                Line::from(""),
                Line::from(vec![
                    Span::styled(" > ", Style::default().fg(app.theme.accent)),
                    Span::styled(
                        value.clone(),
                        Style::default()
                            .fg(app.theme.fg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("▌", Style::default().fg(app.theme.accent)),
                ]),
                Line::from(""),
                Line::from(Span::styled(
                    " Enter confirm · Esc cancel",
                    Style::default().fg(app.theme.fg_muted),
                )),
            ];
            let p = Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(Style::default().fg(app.theme.accent))
                    .style(Style::default().bg(app.theme.bg_elevated))
                    .title(format!(" {} ", title)),
            );
            f.render_widget(p, rect);
        }
        ModalOverlay::PropertyEditor {
            entries,
            selected,
            editing_key,
            editing_active,
        } => {
            let rect = centered_rect(68, 56, area);
            f.render_widget(Clear, rect);
            let mut lines = vec![
                Line::from(Span::styled(
                    " j/k select · Enter edit · Tab key/val · [a] add property · [x] delete · Esc save & close",
                    Style::default().fg(app.theme.fg_muted),
                )),
                Line::from(""),
            ];
            for (idx, (k, v)) in entries.iter().enumerate() {
                let is_sel = idx == *selected;
                let k_cur = if is_sel && *editing_active && *editing_key {
                    "▌"
                } else {
                    ""
                };
                let v_cur = if is_sel && *editing_active && !*editing_key {
                    "▌"
                } else {
                    ""
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        if is_sel { " ▸ " } else { "   " },
                        Style::default().fg(app.theme.accent),
                    ),
                    Span::styled(
                        format!("{}{:<16}", k, k_cur),
                        Style::default()
                            .fg(app.theme.accent_secondary)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" : ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        format!("{}{}", v, v_cur),
                        Style::default().fg(if is_sel {
                            app.theme.warning
                        } else {
                            app.theme.fg
                        }),
                    ),
                ]));
            }
            let p = Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(Style::default().fg(app.theme.accent_secondary))
                    .style(Style::default().bg(app.theme.bg_elevated))
                    .title(" YAML Frontmatter Property Editor "),
            );
            f.render_widget(p, rect);
        }
        ModalOverlay::SharePopup {
            entry,
            direct_url,
            portal_url,
            copied_osc52,
        } => {
            let rect = centered_rect(76, 44, area);
            f.render_widget(Clear, rect);
            let clip_msg = if *copied_osc52 {
                "✓ Copied download link to your local laptop clipboard via SSH OSC 52!"
            } else {
                "Press [c] to copy download link via OSC 52"
            };
            let lines = vec![
                Line::from(""),
                Line::from(vec![
                    Span::styled("  File:        ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        entry.download_name.clone(),
                        Style::default()
                            .fg(app.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("  Direct URL:  ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        direct_url.clone(),
                        Style::default()
                            .fg(app.theme.wikilink)
                            .add_modifier(Modifier::UNDERLINED),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("  Web Portal:  ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(portal_url.clone(), Style::default().fg(app.theme.fg_dim)),
                ]),
                Line::from(vec![
                    Span::styled("  CLI Fetch:   ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        format!("curl -fLO \"{}\"", direct_url),
                        Style::default().fg(app.theme.code_fg),
                    ),
                ]),
                Line::from(""),
                Line::from(Span::styled(
                    format!("  {}", clip_msg),
                    Style::default().fg(app.theme.success),
                )),
                Line::from(Span::styled(
                    "  [c] Copy Direct URL · [p] Copy Web Portal URL · Enter/Esc Close",
                    Style::default().fg(app.theme.fg_muted),
                )),
            ];
            let p = Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(Style::default().fg(app.theme.success))
                        .style(Style::default().bg(app.theme.bg_elevated))
                        .title(" ⇩ Signed Download Link Ready (Cloudflare Tunnel Compatible) "),
                );
            f.render_widget(p, rect);
        }
        ModalOverlay::VaultPicker(state) => {
            draw_vault_hub_modal(f, app, area, state, border_type);
        }
        ModalOverlay::UpdateDialog {
            current,
            latest,
            release_url,
            release_notes,
        } => {
            let rect = centered_rect(72, 58, area);
            f.render_widget(Clear, rect);
            let outer = Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(Style::default().fg(app.theme.warning))
                .style(Style::default().bg(app.theme.bg_elevated))
                .title(Span::styled(
                    " ✦ Orbit KB Update Available ",
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD),
                ));
            let inner = outer.inner(rect);
            f.render_widget(outer, rect);

            let v_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Min(4),
                    Constraint::Length(3),
                ])
                .split(inner);

            let header = Paragraph::new(vec![
                Line::from(vec![
                    Span::styled("  Version:  ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        format!("v{}", current),
                        Style::default().fg(app.theme.fg_dim),
                    ),
                    Span::styled("  →  ", Style::default().fg(app.theme.warning)),
                    Span::styled(
                        format!("v{}", latest),
                        Style::default()
                            .fg(app.theme.success)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("  Release:  ", Style::default().fg(app.theme.fg_muted)),
                    Span::styled(
                        release_url.clone(),
                        Style::default()
                            .fg(app.theme.wikilink)
                            .add_modifier(Modifier::UNDERLINED),
                    ),
                ]),
                Line::from(Span::styled(
                    "  Verified via HTTPS + SHA-256 checksum before replacing binary.",
                    Style::default().fg(app.theme.fg_muted),
                )),
            ]);
            f.render_widget(header, v_chunks[0]);

            let mut note_lines: Vec<Line<'static>> = Vec::new();
            if release_notes.trim().is_empty() {
                note_lines.push(Line::from(Span::styled(
                    "  A newer release of Orbit KB is ready to install.",
                    Style::default().fg(app.theme.fg),
                )));
            } else {
                for l in release_notes.lines().take(12) {
                    note_lines.push(Line::from(Span::styled(
                        format!("  {}", l),
                        Style::default().fg(app.theme.fg),
                    )));
                }
            }
            let notes_box = Paragraph::new(note_lines)
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(Style::default().fg(app.theme.border))
                        .style(Style::default().bg(app.theme.bg_panel))
                        .title(" What's New "),
                );
            f.render_widget(notes_box, v_chunks[1]);

            let actions = Paragraph::new(vec![
                Line::from(""),
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        " [Enter / u] Update Now ",
                        Style::default()
                            .fg(app.theme.bg)
                            .bg(app.theme.success)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("   "),
                    Span::styled(
                        " [s / Esc] Later ",
                        Style::default()
                            .fg(app.theme.fg)
                            .bg(app.theme.bg_selection),
                    ),
                    Span::raw("   "),
                    Span::styled(
                        " [d] Disable Auto-Check ",
                        Style::default()
                            .fg(app.theme.fg_dim)
                            .bg(app.theme.bg_panel),
                    ),
                ]),
            ]);
            f.render_widget(actions, v_chunks[2]);
        }
    }
}

fn section_header(title: &str, theme: &crate::theme::Theme) -> Line<'static> {
    Line::from(Span::styled(
        format!(" ── {} ──", title),
        Style::default()
            .fg(theme.accent_secondary)
            .add_modifier(Modifier::BOLD),
    ))
}

fn key_row(keys: &str, desc: &str, theme: &crate::theme::Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("   {:<20}", keys),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(desc.to_string(), Style::default().fg(theme.fg)),
    ])
}

/// Word-wrap `text` to `width` columns; continuation rows line up under the text that follows
/// the leading indent and icon ("    ✗ message…").
fn wrap_hanging(text: &str, width: usize) -> Vec<String> {
    if text.trim().is_empty() {
        return vec![String::new()];
    }
    let lead = text.len() - text.trim_start().len();
    let rest = &text[lead..];
    // Hang under the word after a one-character icon such as ✗ ⚠ ℹ ✓.
    let icon = rest
        .split_once(' ')
        .filter(|(first, _)| first.chars().count() == 1)
        .map(|(first, _)| UnicodeWidthStr::width(first) + 1)
        .unwrap_or(0);
    let hang = " ".repeat((lead + icon).min(width / 2));
    let mut rows: Vec<String> = Vec::new();
    let mut cur = text[..lead].to_string();
    let mut cur_w = lead;
    let mut fresh = true;
    for word in rest.split(' ') {
        let w = UnicodeWidthStr::width(word);
        if !fresh && cur_w + 1 + w > width {
            rows.push(std::mem::take(&mut cur));
            cur.push_str(&hang);
            cur_w = hang.len();
            fresh = true;
        }
        if !fresh {
            cur.push(' ');
            cur_w += 1;
        }
        cur.push_str(word);
        cur_w += w;
        fresh = false;
    }
    rows.push(cur);
    rows
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(v[1])[1]
}

fn draw_vault_hub_modal(
    f: &mut Frame,
    app: &App,
    area: Rect,
    state: &VaultHubState,
    border_type: ratatui::widgets::BorderType,
) {
    let rect = centered_rect(82, 78, area);
    f.render_widget(Clear, rect);

    let title = match state.mode {
        VaultHubMode::Library if state.is_first_run => {
            " ◎ Welcome to Orbit KB — Set Up Your Knowledge Base "
        }
        VaultHubMode::Library => " ◎ Orbit Vault Hub — Switch, Add, Import & Create Vaults ",
        VaultHubMode::CreateNew => " ✦ Create New Standalone Orbit Vault ",
        VaultHubMode::AddOrImport => {
            if state.import_into_orbit {
                " ⇩ Bring Existing Vault Into Orbit (Copy) "
            } else {
                " ⊕ Add Existing Folder / Vault (Link In-Place) "
            }
        }
        VaultHubMode::BrowseDir => match state.browse_purpose {
            BrowsePurpose::AddOrImportSource => " ▸ Browse Folders — Choose Vault Location ",
            BrowsePurpose::CreateNewParent => " ▸ Browse Folders — Choose Parent Directory ",
        },
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(Style::default().fg(app.theme.accent))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(title, app.theme.title_style(true)));
    let inner = outer.inner(rect);
    f.render_widget(outer, rect);

    match state.mode {
        VaultHubMode::Library => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Min(6),
                    Constraint::Length(2),
                    Constraint::Length(2),
                ])
                .split(inner);

            // Top onboarding header & action cards
            let intro_line = if state.is_first_run {
                "  Create a standalone Orbit vault, link any folder in-place, or bring a vault into Orbit."
            } else {
                "  Manage multiple vaults: standalone Orbit vaults, linked folders, or Obsidian vaults."
            };
            let action_bar = Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    " [n] New Orbit Vault ",
                    Style::default()
                        .bg(app.theme.accent)
                        .fg(app.theme.bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [a] Add Folder (Link) ",
                    Style::default()
                        .bg(app.theme.bg_elevated)
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [i] Bring Into Orbit ",
                    Style::default()
                        .bg(app.theme.bg_elevated)
                        .fg(app.theme.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [b] Browse ",
                    Style::default()
                        .bg(app.theme.bg_elevated)
                        .fg(app.theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            let header = Paragraph::new(vec![
                Line::from(Span::styled(intro_line, Style::default().fg(app.theme.fg))),
                Line::from(""),
                action_bar,
            ]);
            f.render_widget(header, chunks[0]);

            // Vault Library + Detected Vaults list
            let active_canon = app
                .vault
                .root
                .canonicalize()
                .unwrap_or_else(|_| app.vault.root.clone());

            if state.detected.is_empty() {
                let empty = Paragraph::new(vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        "  No vaults in your Orbit Library or auto-detected yet.",
                        Style::default().fg(app.theme.fg_dim),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled(
                            "  • Press [n] ",
                            Style::default()
                                .fg(app.theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            "to create a brand-new standalone Orbit vault (no Obsidian required)",
                            Style::default().fg(app.theme.fg),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled(
                            "  • Press [a] or [b] ",
                            Style::default()
                                .fg(app.theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            "to browse and add an existing folder from any location",
                            Style::default().fg(app.theme.fg),
                        ),
                    ]),
                    Line::from(vec![
                        Span::styled(
                            "  • Press [i] ",
                            Style::default()
                                .fg(app.theme.success)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            "to copy an existing Obsidian vault or folder into ~/Orbit Vaults",
                            Style::default().fg(app.theme.fg),
                        ),
                    ]),
                ])
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(app.theme.border_style(true))
                        .title(" Your Vault Library & Auto-Detected Vaults "),
                );
                f.render_widget(empty, chunks[1]);
            } else {
                let items: Vec<ListItem> = state
                    .detected
                    .iter()
                    .map(|v| {
                        let is_active = !state.is_first_run && v.path == active_canon;
                        let count_str = match v.note_count {
                            Some(n) if n >= 500 => " (500+ notes)".to_string(),
                            Some(1) => " (1 note)".to_string(),
                            Some(n) => format!(" ({} notes)", n),
                            None => String::new(),
                        };
                        let badge_color = if v.source.contains("Orbit") || v.source.contains("Import")
                        {
                            app.theme.success
                        } else if v.source.contains("Obsidian") {
                            app.theme.accent_secondary
                        } else {
                            app.theme.accent
                        };
                        let mut first_spans = vec![
                            Span::styled(
                                if is_active { "  ● " } else { "  ◈ " },
                                Style::default().fg(if is_active {
                                    app.theme.success
                                } else {
                                    app.theme.wikilink
                                }),
                            ),
                            Span::styled(
                                format!("{} ", v.name),
                                Style::default()
                                    .fg(app.theme.wikilink)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!("[{}]", v.source),
                                Style::default().fg(badge_color),
                            ),
                            Span::styled(count_str, Style::default().fg(app.theme.fg_muted)),
                        ];
                        if is_active {
                            first_spans.push(Span::styled(
                                "  ACTIVE",
                                Style::default()
                                    .fg(app.theme.success)
                                    .add_modifier(Modifier::BOLD),
                            ));
                        }
                        ListItem::new(vec![
                            Line::from(first_spans),
                            Line::from(Span::styled(
                                format!("     {}", format_path_with_tilde(&v.path)),
                                Style::default().fg(app.theme.fg_muted),
                            )),
                        ])
                    })
                    .collect();

                let mut lstate = ListState::default();
                lstate.select(Some(
                    state.selected.min(state.detected.len().saturating_sub(1)),
                ));
                let list = List::new(items)
                    .highlight_style(
                        Style::default()
                            .bg(app.theme.bg_selection)
                            .add_modifier(Modifier::BOLD),
                    )
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_type(border_type)
                            .border_style(app.theme.border_style(true))
                            .title(format!(
                                " Your Orbit Library & Detected Vaults ({}) — j/k + Enter ",
                                state.detected.len()
                            )),
                    );
                f.render_stateful_widget(list, chunks[1], &mut lstate);
            }

            // Inline feedback / managed vaults location
            let info_line = if let Some((msg, is_err)) = &state.feedback {
                Line::from(Span::styled(
                    format!("  {}", msg),
                    Style::default()
                        .fg(if *is_err {
                            app.theme.error
                        } else {
                            app.theme.success
                        })
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(Span::styled(
                    format!(
                        "  Orbit folder: {}  ·  Tip: highlight any vault + [i] to copy into Orbit",
                        format_path_with_tilde(&app.config.effective_vaults_home())
                    ),
                    Style::default().fg(app.theme.fg_muted),
                ))
            };
            f.render_widget(Paragraph::new(info_line).wrap(Wrap { trim: false }), chunks[2]);

            let footer = Paragraph::new(Line::from(Span::styled(
                "  Enter: Open · [n] New · [a] Link · [i] Import · [b] Browse · [x] Remove · [r] Refresh · Esc",
                Style::default().fg(app.theme.success),
            )))
            .wrap(Wrap { trim: false });
            f.render_widget(footer, chunks[3]);
        }

        VaultHubMode::CreateNew => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(5),
                    Constraint::Min(3),
                    Constraint::Length(2),
                ])
                .split(inner);

            let intro = Paragraph::new(vec![
                Line::from(Span::styled(
                    "  Create a standalone Orbit KB vault — 100% independent of Obsidian (plain local Markdown).",
                    Style::default().fg(app.theme.fg),
                )),
                Line::from(Span::styled(
                    "  Create as many vaults as you like (Work, Personal, Research, Engineering...).",
                    Style::default().fg(app.theme.fg_muted),
                )),
            ])
            .wrap(Wrap { trim: false });
            f.render_widget(intro, chunks[0]);

            // Field 0: Vault Name
            let name_active = state.new_field == 0;
            let name_display = if state.new_name.is_empty() && !name_active {
                "My Orbit Vault (default)".to_string()
            } else if name_active {
                format!("{}▌", state.new_name)
            } else {
                state.new_name.clone()
            };
            let name_box = Paragraph::new(Line::from(vec![
                Span::styled(
                    "  Name: ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    name_display,
                    Style::default().fg(if state.new_name.is_empty() && !name_active {
                        app.theme.fg_muted
                    } else {
                        app.theme.fg
                    }),
                ),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(name_active))
                    .title(" 1. Vault Name "),
            );
            f.render_widget(name_box, chunks[1]);

            // Field 1: Parent Folder
            let loc_active = state.new_field == 1;
            let loc_display = if loc_active {
                format!("{}▌", state.new_parent)
            } else {
                state.new_parent.clone()
            };
            let loc_box = Paragraph::new(Line::from(vec![
                Span::styled(
                    "  Folder: ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(loc_display, Style::default().fg(app.theme.fg)),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(loc_active))
                    .title(" 2. Parent Location (Ctrl+B: Browse Folders · →: Autocomplete) "),
            );
            f.render_widget(loc_box, chunks[2]);

            // Field 2: Starter Template
            let tpl_active = state.new_field == 2;
            let tpl_pill = |t: VaultTemplate| -> Span<'static> {
                let selected = state.new_template == t;
                if selected {
                    Span::styled(
                        format!(" ● {} ", t.label()),
                        Style::default()
                            .bg(app.theme.accent)
                            .fg(app.theme.bg)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        format!(" ○ {} ", t.label()),
                        Style::default().fg(app.theme.fg_muted),
                    )
                }
            };
            let tpl_box = Paragraph::new(vec![
                Line::from(vec![
                    Span::raw("  "),
                    tpl_pill(VaultTemplate::Clean),
                    Span::raw("   "),
                    tpl_pill(VaultTemplate::Blank),
                    Span::raw("   "),
                    tpl_pill(VaultTemplate::Demo),
                ]),
                Line::from(Span::styled(
                    format!("  {}", state.new_template.description()),
                    Style::default().fg(app.theme.fg_muted),
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(tpl_active))
                    .title(" 3. Starter Template (←/→ or Space to switch) "),
            );
            f.render_widget(tpl_box, chunks[3]);

            // Preview + feedback
            let preview_path = state.resolved_new_vault_path();
            let mut preview_lines = vec![Line::from(vec![
                Span::styled(
                    "  Will create: ",
                    Style::default()
                        .fg(app.theme.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format_path_with_tilde(&preview_path),
                    Style::default().fg(app.theme.fg),
                ),
            ])];
            if let Some((msg, is_err)) = &state.feedback {
                preview_lines.push(Line::from(Span::styled(
                    format!("  {}", msg),
                    Style::default()
                        .fg(if *is_err {
                            app.theme.error
                        } else {
                            app.theme.success
                        })
                        .add_modifier(Modifier::BOLD),
                )));
            }
            f.render_widget(Paragraph::new(preview_lines), chunks[4]);

            let footer = Paragraph::new(Line::from(Span::styled(
                "  Enter: Create & Open · Tab/↑↓: Field · ←/→/Space: Template · Ctrl+B: Browse · Esc: Back",
                Style::default().fg(app.theme.success),
            )))
            .wrap(Wrap { trim: false });
            f.render_widget(footer, chunks[5]);
        }

        VaultHubMode::AddOrImport => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(if state.import_into_orbit { 3 } else { 0 }),
                    Constraint::Min(3),
                    Constraint::Length(2),
                ])
                .split(inner);

            // Field 0: Link In-Place vs Bring Into Orbit (Copy)
            let mode_active = state.add_field == 0;
            let link_span = if !state.import_into_orbit {
                Span::styled(
                    " ● Link In-Place (Stay in Original Folder) ",
                    Style::default()
                        .bg(app.theme.accent)
                        .fg(app.theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled(
                    " ○ Link In-Place ",
                    Style::default().fg(app.theme.fg_muted),
                )
            };
            let import_span = if state.import_into_orbit {
                Span::styled(
                    " ● Bring Into Orbit (Copy to ~/Orbit Vaults) ",
                    Style::default()
                        .bg(app.theme.success)
                        .fg(app.theme.bg)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled(
                    " ○ Bring Into Orbit (Copy) ",
                    Style::default().fg(app.theme.fg_muted),
                )
            };
            let mode_desc = if state.import_into_orbit {
                "  Copies notes & attachments into ~/Orbit Vaults so the vault lives natively inside Orbit."
            } else {
                "  Opens the folder directly in place (zero duplication — great for iCloud, Git, or Obsidian)."
            };
            let mode_box = Paragraph::new(vec![
                Line::from(vec![Span::raw("  "), link_span, Span::raw("   "), import_span]),
                Line::from(Span::styled(mode_desc, Style::default().fg(app.theme.fg_muted))),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(mode_active))
                    .title(" 1. How to Add This Vault (←/→ or Space to toggle) "),
            );
            f.render_widget(mode_box, chunks[0]);

            // Field 1: Source Folder Path
            let src_active = state.add_field == 1;
            let src_display = if state.source_path.is_empty() && !src_active {
                "e.g. ~/Documents/WorkNotes  (or press Ctrl+B to browse folders)".to_string()
            } else if src_active {
                format!("{}▌", state.source_path)
            } else {
                state.source_path.clone()
            };
            let src_box = Paragraph::new(Line::from(vec![
                Span::styled(
                    "  Path: ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    src_display,
                    Style::default().fg(if state.source_path.is_empty() && !src_active {
                        app.theme.fg_muted
                    } else {
                        app.theme.fg
                    }),
                ),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(src_active))
                    .title(" 2. Existing Folder Path (supports ~ · drag-and-drop · Ctrl+B: Browse · →: Autocomplete) "),
            );
            f.render_widget(src_box, chunks[1]);

            // Field 2: Display Name
            let name_active = state.add_field == 2;
            let name_display = if state.display_name.is_empty() && !name_active {
                "(auto-filled from folder name)".to_string()
            } else if name_active {
                format!("{}▌", state.display_name)
            } else {
                state.display_name.clone()
            };
            let name_box = Paragraph::new(Line::from(vec![
                Span::styled(
                    "  Name: ",
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    name_display,
                    Style::default().fg(if state.display_name.is_empty() && !name_active {
                        app.theme.fg_muted
                    } else {
                        app.theme.fg
                    }),
                ),
            ]))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(name_active))
                    .title(" 3. Display Name in Orbit Library (optional) "),
            );
            f.render_widget(name_box, chunks[2]);

            // Field 3 (Import only): Keep .obsidian settings?
            if state.import_into_orbit {
                let obs_active = state.add_field == 3;
                let obs_box = Paragraph::new(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        if !state.keep_obsidian_meta {
                            " ● Clean Standalone Orbit (skip .obsidian/) "
                        } else {
                            " ○ Clean Standalone Orbit "
                        },
                        if !state.keep_obsidian_meta {
                            Style::default()
                                .bg(app.theme.accent)
                                .fg(app.theme.bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(app.theme.fg_muted)
                        },
                    ),
                    Span::raw("   "),
                    Span::styled(
                        if state.keep_obsidian_meta {
                            " ● Keep .obsidian/ Metadata "
                        } else {
                            " ○ Keep .obsidian/ Metadata "
                        },
                        if state.keep_obsidian_meta {
                            Style::default()
                                .bg(app.theme.accent_secondary)
                                .fg(app.theme.bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(app.theme.fg_muted)
                        },
                    ),
                ]))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(app.theme.border_style(obs_active))
                        .title(" 4. Obsidian Metadata (←/→ or Space) "),
                );
                f.render_widget(obs_box, chunks[3]);
            }

            // Destination preview + inline validation feedback
            let mut info_lines = Vec::new();
            if state.import_into_orbit && !state.source_path.trim().is_empty() {
                let dest = state.resolved_import_dest_path(&app.config.effective_vaults_home());
                info_lines.push(Line::from(vec![
                    Span::styled(
                        "  Import destination: ",
                        Style::default()
                            .fg(app.theme.success)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format_path_with_tilde(&dest),
                        Style::default().fg(app.theme.fg),
                    ),
                ]));
            }
            if let Some((msg, is_err)) = &state.feedback {
                info_lines.push(Line::from(Span::styled(
                    format!("  {}", msg),
                    Style::default()
                        .fg(if *is_err {
                            app.theme.error
                        } else {
                            app.theme.success
                        })
                        .add_modifier(Modifier::BOLD),
                )));
            }
            f.render_widget(Paragraph::new(info_lines), chunks[4]);

            let enter_label = if state.import_into_orbit {
                "Enter: Import & Open"
            } else {
                "Enter: Add & Open"
            };
            let footer = Paragraph::new(Line::from(Span::styled(
                format!(
                    "  {} · Tab/↑↓: Field · Ctrl+B: Browse · →: Autocomplete · Esc: Back",
                    enter_label
                ),
                Style::default().fg(app.theme.success),
            )))
            .wrap(Wrap { trim: false });
            f.render_widget(footer, chunks[5]);
        }

        VaultHubMode::BrowseDir => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(6),
                    Constraint::Length(2),
                ])
                .split(inner);

            let has_icloud = dirs::home_dir()
                .map(|h| {
                    h.join("Library")
                        .join("Mobile Documents")
                        .join("iCloud~md~obsidian")
                        .join("Documents")
                        .is_dir()
                })
                .unwrap_or(false);
            let jump_5 = if has_icloud {
                "[5] iCloud Obsidian"
            } else {
                "[5] Downloads"
            };

            let top = Paragraph::new(vec![
                Line::from(vec![
                    Span::styled(
                        "  Current: ",
                        Style::default()
                            .fg(app.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format_path_with_tilde(&state.browse_dir),
                        Style::default().fg(app.theme.fg),
                    ),
                ]),
                Line::from(Span::styled(
                    format!(
                        "  Quick jump: [1] ~ Home  ·  [2] Documents  ·  [3] Desktop  ·  [4] Orbit Vaults  ·  {}",
                        jump_5
                    ),
                    Style::default().fg(app.theme.fg_muted),
                )),
            ]);
            f.render_widget(top, chunks[0]);

            if state.browse_entries.is_empty() {
                let empty = Paragraph::new(vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        "  (No subfolders here — press [Space] to select this folder, or [Backspace] to go up)",
                        Style::default().fg(app.theme.fg_dim),
                    )),
                ])
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(app.theme.border_style(true))
                        .title(" Subfolders "),
                );
                f.render_widget(empty, chunks[1]);
            } else {
                let items: Vec<ListItem> = state
                    .browse_entries
                    .iter()
                    .map(|ent| {
                        let mut spans = vec![
                            Span::styled("  ▸ ", Style::default().fg(app.theme.accent)),
                            Span::styled(
                                format!("{}/", ent.name),
                                Style::default().fg(app.theme.fg),
                            ),
                        ];
                        if ent.has_orbit {
                            spans.push(Span::styled(
                                "  [Orbit Vault]",
                                Style::default()
                                    .fg(app.theme.success)
                                    .add_modifier(Modifier::BOLD),
                            ));
                        }
                        if ent.has_obsidian {
                            spans.push(Span::styled(
                                "  [Obsidian]",
                                Style::default().fg(app.theme.accent_secondary),
                            ));
                        }
                        if !ent.has_orbit && !ent.has_obsidian && ent.has_markdown {
                            spans.push(Span::styled(
                                "  [.md notes]",
                                Style::default().fg(app.theme.fg_muted),
                            ));
                        }
                        ListItem::new(Line::from(spans))
                    })
                    .collect();

                let mut lstate = ListState::default();
                lstate.select(Some(
                    state
                        .browse_selected
                        .min(state.browse_entries.len().saturating_sub(1)),
                ));
                let list = List::new(items)
                    .highlight_style(
                        Style::default()
                            .bg(app.theme.bg_selection)
                            .add_modifier(Modifier::BOLD),
                    )
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_type(border_type)
                            .border_style(app.theme.border_style(true))
                            .title(format!(" Subfolders ({}) ", state.browse_entries.len())),
                    );
                f.render_stateful_widget(list, chunks[1], &mut lstate);
            }

            let footer = Paragraph::new(Line::from(Span::styled(
                "  Enter/→: Open · Bksp/←: Up · Space: Select Current · [s]: Select Highlighted · Esc: Back",
                Style::default().fg(app.theme.success),
            )))
            .wrap(Wrap { trim: false });
            f.render_widget(footer, chunks[2]);
        }
    }
}

pub mod base_view;
pub mod mindmap_view;
pub mod note_view;
pub mod settings_view;
pub mod transfer_view;
pub mod vault_view;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{ActiveTab, App, ClickTarget, ModalOverlay};
use crate::markdown::parse_markdown_document;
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
                key_row("1..6", "Switch tabs: Vault · Note · Bases · Mind Map · Settings · Remote (SSH)", &app.theme),
                key_row("V / :vault", "Point Orbit KB to any Obsidian vault or create a starter vault", &app.theme),
                key_row("Drag / y / Y", "Mouse drag-select text · [y] Copy selection/view · [Y] Copy All as displayed", &app.theme),
                key_row("/", "Fuzzy finder across titles, YAML aliases, #tags, and full text", &app.theme),
                key_row(":", "Command prompt (:vault, :daily, :update, :install, :fmt, :remote, :q)", &app.theme),
                key_row("t / T / i", "Cycle Orbit themes (forward / backward) & icon sets (Unicode/Nerd/ASCII)", &app.theme),
                key_row("Alt+D", "Open or create today's Daily Note", &app.theme),
                key_row("Alt+← / Backspace", "Navigate backward in [[Wikilink]] history", &app.theme),
                Line::from(""),
                section_header("Vault Explorer & Right-Pane Editor (Tabs 1 & 2)", &app.theme),
                key_row("n / N", "New Note in selected folder (opens editor in right pane!) / New Folder", &app.theme),
                key_row("e / E", "Edit in right-side pane (Tab 1) or full Note editor (Tab 2) / External $EDITOR", &app.theme),
                key_row("F / Ctrl+T", "Smart Table Finder & Formatter — aligns jagged Markdown tables!", &app.theme),
                key_row("p", "Interactive YAML Frontmatter Property Editor", &app.theme),
                key_row("Tab / Enter", "Select & follow [[Wikilinks]] (auto-creates missing notes!)", &app.theme),
                key_row("Space", "Toggle task checkboxes (- [ ] <-> - [x]) directly in note", &app.theme),
                key_row("b / [ / ] / o", "Toggle Backlinks drawer, select incoming backlink, & open source", &app.theme),
                Line::from(""),
                section_header("Obsidian .base & Mind Map / Graph / .canvas (Tabs 3 & 4)", &app.theme),
                key_row("v / Tab (Tab 3)", "Switch .base layout (Table · Cards · Kanban · List) & views", &app.theme),
                key_row("m (Tab 4)", "Cycle Heading Mind Map · [[Wikilink]] Graph · Obsidian .canvas", &app.theme),
                key_row("L / c / Space / e", "Mind Map: Radial/Tree · Compact · Fold branch · Fold/Expand all", &app.theme),
                key_row("g / L / # / O / f", "Graph: Local/Global · Force/Radial · Tag nodes · Orphans · Live filter", &app.theme),
                key_row("a / A / e / c / x", "Canvas: Add card · Add file · Edit · Connect edge · Delete · HJKL move", &app.theme),
                Line::from(""),
                section_header("Optional: SSH & Remote Access (Tab 6)", &app.theme),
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
        ModalOverlay::VaultPicker {
            detected,
            selected,
            custom_path,
            typing_path,
            is_first_run,
        } => {
            let rect = centered_rect(76, 68, area);
            f.render_widget(Clear, rect);
            let title = if *is_first_run {
                " ◎ Welcome to Orbit KB — Point to Your Obsidian Vault "
            } else {
                " ◎ Switch / Point to Vault "
            };
            let outer = Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(Style::default().fg(app.theme.accent))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(title, app.theme.title_style(true)));
            let inner = outer.inner(rect);
            f.render_widget(outer, rect);

            let v_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(6),
                    Constraint::Length(4),
                    Constraint::Length(3),
                ])
                .split(inner);

            let intro = Paragraph::new(vec![
                Line::from(Span::styled(
                    "  Point Orbit KB at any existing Obsidian vault or folder of Markdown notes (zero lock-in).",
                    Style::default().fg(app.theme.fg),
                )),
                Line::from(Span::styled(
                    "  SSH & remote file transfers are optional and OFF by default (press 6 anytime to configure).",
                    Style::default().fg(app.theme.fg_muted),
                )),
            ]);
            f.render_widget(intro, v_chunks[0]);

            // Detected / recent vaults list
            if detected.is_empty() {
                let none = Paragraph::new(vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        "  No existing Obsidian vaults auto-detected yet.",
                        Style::default().fg(app.theme.fg_dim),
                    )),
                    Line::from(Span::styled(
                        "  Enter a vault folder path below (e.g. ~/Documents/MyVault), or press [s] for a starter vault.",
                        Style::default().fg(app.theme.accent),
                    )),
                ])
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(border_type)
                        .border_style(app.theme.border_style(!*typing_path))
                        .title(" Detected Obsidian & Recent Vaults "),
                );
                f.render_widget(none, v_chunks[1]);
            } else {
                let items: Vec<ListItem> = detected
                    .iter()
                    .map(|v| {
                        ListItem::new(vec![
                            Line::from(vec![
                                Span::styled(
                                    format!("  ◈ {} ", v.name),
                                    Style::default()
                                        .fg(app.theme.wikilink)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(
                                    format!("[{}]", v.source),
                                    Style::default().fg(app.theme.accent_secondary),
                                ),
                            ]),
                            Line::from(Span::styled(
                                format!("     {}", v.path.display()),
                                Style::default().fg(app.theme.fg_muted),
                            )),
                        ])
                    })
                    .collect();
                let mut lstate = ListState::default();
                if !*typing_path {
                    lstate.select(Some((*selected).min(detected.len().saturating_sub(1))));
                }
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
                            .border_style(app.theme.border_style(!*typing_path))
                            .title(" Detected Obsidian & Recent Vaults (j/k + Enter) "),
                    );
                f.render_stateful_widget(list, v_chunks[1], &mut lstate);
            }

            // Custom path input box
            let path_cursor = if *typing_path { "▌" } else { "" };
            let path_widget = Paragraph::new(vec![
                Line::from(vec![
                    Span::styled(
                        "  Path: ",
                        Style::default()
                            .fg(app.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        if custom_path.is_empty() && !*typing_path {
                            "Press [Tab] or [p] to type any folder path (e.g. ~/Documents/ObsidianVault)".to_string()
                        } else {
                            format!("{}{}", custom_path, path_cursor)
                        },
                        Style::default().fg(if custom_path.is_empty() && !*typing_path {
                            app.theme.fg_muted
                        } else {
                            app.theme.fg
                        }),
                    ),
                ]),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(border_type)
                    .border_style(app.theme.border_style(*typing_path))
                    .title(" Custom Vault Folder Path (supports ~) "),
            );
            f.render_widget(path_widget, v_chunks[2]);

            let footer_hint = if *typing_path {
                "  Enter: Open / Create Vault  ·  Tab: Detected List  ·  Esc: Cancel"
            } else {
                "  Enter: Open Vault  ·  [p]/Tab: Custom Path  ·  [s]: Starter Vault  ·  Esc: Close"
            };
            let footer = Paragraph::new(Line::from(Span::styled(
                footer_hint,
                Style::default().fg(app.theme.success),
            )));
            f.render_widget(footer, v_chunks[3]);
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

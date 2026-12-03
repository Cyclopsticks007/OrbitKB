use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{App, ClickTarget};
use crate::theme::Theme;

pub fn draw_settings_tab(f: &mut Frame, area: Rect, app: &App) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let vault_display = app.vault.root.display().to_string();

    let entries: Vec<(&str, String)> = vec![
        ("Active Vault (Switch)", truncate_path(&vault_display, 34)),
        ("Theme", app.theme.name.to_string()),
        ("Border Style", app.config.border_style.label().to_string()),
        ("Icon Set", app.config.icon_set.label().to_string()),
        ("Compact Top/Bottom Bar", bool_pill(app.config.compact_mode)),
        ("Editor Vim Modal Keys", bool_pill(app.config.vim_mode)),
        (
            "Auto-Format Tables on Save",
            bool_pill(app.config.auto_format_tables_on_save),
        ),
        (
            "Show Backlinks Drawer",
            bool_pill(app.config.show_backlinks_panel),
        ),
        ("Daily Notes Folder", app.config.daily_notes_folder.clone()),
        (
            "Attachments Folder",
            app.config.attachments_folder.clone(),
        ),
    ];

    let items: Vec<ListItem> = entries
        .iter()
        .enumerate()
        .map(|(idx, (k, v))| {
            let value_display = if idx == 0 {
                format!("[ {} ] (Enter to change)", v)
            } else {
                format!("◀ {} ▶", v)
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {:<28}", k),
                    Style::default().fg(app.theme.fg_dim),
                ),
                Span::styled(
                    value_display,
                    Style::default()
                        .fg(if idx == 0 {
                            app.theme.wikilink
                        } else {
                            app.theme.accent
                        })
                        .add_modifier(Modifier::BOLD),
                ),
            ]))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.settings_cursor.min(entries.len() - 1)));

    let left_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(13), Constraint::Length(7)])
        .split(cols[0]);

    let settings_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " ⚙ Vault & Appearance Settings (Click or h/l · [V] Switch Vault · [s] Save) ",
            app.theme.title_style(true),
        ));
    let s_inner = settings_block.inner(left_rows[0]);

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .add_modifier(Modifier::BOLD),
        )
        .block(settings_block);
    f.render_stateful_widget(list, left_rows[0], &mut state);

    for idx in 0..entries.len() {
        if (idx as u16) < s_inner.height {
            app.register_click_region(
                Rect::new(s_inner.x, s_inner.y + idx as u16, s_inner.width, 1),
                ClickTarget::SettingRow(idx),
            );
        }
    }

    // Bottom-left: Version, Updates & Optional SSH pointer
    let remote_state = if app.config.server.enabled {
        "Enabled (press 6 to manage)"
    } else {
        "Off — Local-only mode (optional, press 6 to set up)"
    };
    let info_lines = vec![
        Line::from(vec![
            Span::styled("  Version:      ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                format!("orbit-kb v{}", env!("CARGO_PKG_VERSION")),
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "   ·  Update via: ",
                Style::default().fg(app.theme.fg_muted),
            ),
            Span::styled("orbit-kb update", Style::default().fg(app.theme.success)),
        ]),
        Line::from(vec![
            Span::styled("  SSH / Remote: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(remote_state, Style::default().fg(app.theme.fg_dim)),
        ]),
        Line::from(vec![
            Span::styled("  Vault Root:   ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(vault_display, Style::default().fg(app.theme.wikilink)),
        ]),
        Line::from(Span::styled(
            "  Tip: Press [V] or type :vault anytime to point Orbit KB at another Obsidian vault.",
            Style::default().fg(app.theme.fg_muted),
        )),
    ];
    let info_box = Paragraph::new(info_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(false))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    " About & Updates ",
                    app.theme.title_style(false),
                )),
        );
    f.render_widget(info_box, left_rows[1]);

    // Right: Built-in Orbit Theme Gallery & Swatch Preview
    let mut gallery_lines = vec![
        Line::from(Span::styled(
            " Built-in Themes ([t] / [T] cycle anywhere):",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];

    for th in Theme::built_in() {
        let active = th.name == app.theme.name;
        gallery_lines.push(Line::from(vec![
            Span::styled(
                if active { " ▸ " } else { "   " },
                Style::default().fg(app.theme.accent),
            ),
            Span::styled(
                format!("{:<20}", th.name),
                Style::default()
                    .fg(if active {
                        app.theme.accent
                    } else {
                        app.theme.fg_dim
                    })
                    .add_modifier(if active {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled("██", Style::default().fg(th.accent)),
            Span::styled("██", Style::default().fg(th.accent_secondary)),
            Span::styled("██", Style::default().fg(th.wikilink)),
            Span::styled("██", Style::default().fg(th.success)),
            Span::styled("██", Style::default().fg(th.warning)),
        ]));
    }

    let gallery = Paragraph::new(gallery_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(app.theme.border_style(false))
            .style(Style::default().bg(app.theme.bg_panel))
            .title(Span::styled(" Theme Palette ", app.theme.title_style(false))),
    );
    f.render_widget(gallery, cols[1]);
}

fn bool_pill(v: bool) -> String {
    if v {
        "Enabled".to_string()
    } else {
        "Disabled".to_string()
    }
}

fn truncate_path(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let tail: String = chars[chars.len() - (max_chars - 1)..].iter().collect();
        format!("…{}", tail)
    }
}

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{App, ClickTarget, format_path_with_tilde};
use crate::config::AppConfig;
use crate::launcher::check_install_status;
use crate::theme::Theme;
use crate::update::UpdateStatus;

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
        (
            "Auto-Check Updates on Launch",
            bool_pill(app.config.auto_check_updates),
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
        .constraints([Constraint::Min(12), Constraint::Length(9)])
        .split(cols[0]);

    let settings_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " ⚙ Vault & Appearance Settings (Auto-saved · Click or h/l · [V] Vaults) ",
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

    // Bottom-left: Built-in Launcher, Self-Updater & Status
    let status = check_install_status();
    let launcher_badge = if status.app_launcher_installed && status.short_alias_installed {
        "✓ `orbit` + App Launcher ready"
    } else if status.short_alias_installed {
        "✓ `orbit` ready · [I] for App Launcher"
    } else {
        "Not installed — press [I] to set up"
    };

    let update_color = match &app.update_status {
        UpdateStatus::Available { .. } => app.theme.warning,
        UpdateStatus::UpToDate { .. } => app.theme.success,
        UpdateStatus::Error(_) => app.theme.error,
        _ => app.theme.accent,
    };
    let update_btn_lbl = if matches!(app.update_status, UpdateStatus::Available { .. }) {
        " [U] Install Update Now "
    } else {
        " [U] Check for Updates "
    };

    let info_lines = vec![
        Line::from(vec![
            Span::styled("  Updates:      ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                app.update_status.summary(),
                Style::default()
                    .fg(update_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Launcher:     ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(launcher_badge, Style::default().fg(app.theme.fg)),
        ]),
        Line::from(vec![
            Span::styled("  SSH / Remote: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                if app.config.server.enabled {
                    "Enabled (press 6 to manage)"
                } else {
                    "Off — Local-only mode (optional, press 6)"
                },
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                update_btn_lbl,
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            Span::styled(
                " [I] Install `orbit` & App Launcher ",
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.accent_secondary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                "  Saved in: {}",
                AppConfig::global_config_path()
                    .map(|p| format_path_with_tilde(&p))
                    .unwrap_or_else(|| "~/.config/orbit-kb/config.toml".to_string())
            ),
            Style::default().fg(app.theme.fg_muted),
        )),
    ];

    let info_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(" Launcher & Updates (v{}) ", env!("CARGO_PKG_VERSION")),
            app.theme.title_style(false),
        ));
    let info_inner = info_block.inner(left_rows[1]);
    let info_box = Paragraph::new(info_lines)
        .wrap(Wrap { trim: false })
        .block(info_block);
    f.render_widget(info_box, left_rows[1]);

    // Clickable [U] Update and [I] Install Launcher buttons on row 4 inside info_inner
    if info_inner.height > 4 {
        let u_w = update_btn_lbl.len() as u16;
        app.register_click_region(
            Rect::new(info_inner.x + 2, info_inner.y + 4, u_w.min(info_inner.width), 1),
            ClickTarget::TriggerUpdateAction,
        );
        let i_x = info_inner.x + 2 + u_w + 3;
        let i_w = 36u16.min(info_inner.width.saturating_sub(2 + u_w + 3));
        if i_w > 0 {
            app.register_click_region(
                Rect::new(i_x, info_inner.y + 4, i_w, 1),
                ClickTarget::TriggerInstallLauncher,
            );
        }
    }

    // Right: Built-in Orbit Theme Gallery & Swatch Preview
    let themes = Theme::built_in();
    let mut gallery_lines = vec![
        Line::from(Span::styled(
            " Built-in Themes (Click or [t]/[T] — auto-saved):",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];

    for th in &themes {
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

    let gallery_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(" Theme Palette ", app.theme.title_style(false)));
    let gallery_inner = gallery_block.inner(cols[1]);
    let gallery = Paragraph::new(gallery_lines).block(gallery_block);
    f.render_widget(gallery, cols[1]);

    for (idx, th) in themes.iter().enumerate() {
        let row_y = gallery_inner.y + 2 + idx as u16;
        if row_y < gallery_inner.y + gallery_inner.height {
            app.register_click_region(
                Rect::new(gallery_inner.x, row_y, gallery_inner.width, 1),
                ClickTarget::SelectTheme(th.name.to_string()),
            );
        }
    }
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

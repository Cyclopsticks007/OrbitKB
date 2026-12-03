use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{App, ClickTarget};
use crate::vault::preview::format_human_size;

pub fn draw_transfers_tab(f: &mut Frame, area: Rect, app: &App) {
    if !app.config.server.enabled {
        draw_optional_remote_disabled(f, area, app);
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(7), Constraint::Min(8)])
        .split(area);

    let border_type = app.config.border_style.to_border_type();
    let icons = app.icons();
    let actual_addr = app.transfer_reg.actual_addr();
    let base_url = app.config.effective_base_url(actual_addr.as_deref());
    let portal_url = app.transfer_reg.portal_url(&base_url);

    let server_status = match &actual_addr {
        Some(addr) => format!("ONLINE ({})", addr),
        None => "STARTING...".to_string(),
    };
    let tunnel_hint = match &app.config.server.public_url {
        Some(pub_url) => format!("Configured → {}", pub_url),
        None => format!(
            "Local bind — Press [U] to set Cloudflare Tunnel URL (or: cloudflared tunnel --url http://{})",
            actual_addr.as_deref().unwrap_or(&app.config.server.bind_addr)
        ),
    };
    let osc_label = if app.config.server.osc52_clipboard {
        "ON"
    } else {
        "OFF"
    };

    let banner_lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} Remote Server: ", icons.server_on),
                Style::default().fg(app.theme.fg_muted),
            ),
            Span::styled(
                server_status,
                Style::default()
                    .fg(app.theme.success)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   │ OSC 52 [O]: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                osc_label,
                Style::default()
                    .fg(if app.config.server.osc52_clipboard {
                        app.theme.success
                    } else {
                        app.theme.fg_muted
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   │ ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                " [E] Disable Remote ",
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.warning)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("   Web Portal [P]: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(portal_url, Style::default().fg(app.theme.wikilink)),
        ]),
        Line::from(vec![
            Span::styled("   Tunnel [U]:     ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(tunnel_hint, Style::default().fg(app.theme.accent)),
        ]),
        Line::from(Span::styled(
            "   [d/Enter] Share file · [Z] Vault .zip · [u] Fetch URL · [U] Tunnel URL · [B] Bind Addr · [P] Copy Portal · [E] Stop Server",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];

    let banner_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(false))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " SSH & Remote Access Hub (Optional — Active) ",
            app.theme.title_style(true),
        ));
    let banner_inner = banner_block.inner(rows[0]);
    let banner = Paragraph::new(banner_lines).block(banner_block);
    f.render_widget(banner, rows[0]);

    // Clickable toggle on top banner row
    if banner_inner.height >= 1 {
        app.register_click_region(
            Rect::new(
                banner_inner.x + banner_inner.width.saturating_sub(24),
                banner_inner.y,
                24.min(banner_inner.width),
                1,
            ),
            ClickTarget::ToggleRemoteServer,
        );
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
        .split(rows[1]);

    // Left: All Vault Files & Attachments
    let file_items: Vec<ListItem> = app
        .vault
        .files
        .iter()
        .map(|vf| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!(" {} ", vf.kind.icon(&icons)),
                    Style::default().fg(app.theme.accent),
                ),
                Span::styled(
                    format!("{:<32} ", truncate(&vf.rel_path, 32)),
                    Style::default().fg(app.theme.fg),
                ),
                Span::styled(
                    format!("{:>9}", format_human_size(vf.size_bytes)),
                    Style::default().fg(app.theme.fg_muted),
                ),
            ]))
        })
        .collect();

    let mut fstate = ListState::default();
    if !app.vault.files.is_empty() {
        fstate.select(Some(
            app.transfer_file_cursor.min(app.vault.files.len() - 1),
        ));
    }

    let files_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(!app.transfer_focus_shares))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            format!(
                " {} Vault Files (Click or [d] Share / Download) ",
                icons.download
            ),
            app.theme.title_style(!app.transfer_focus_shares),
        ));
    let files_inner = files_block.inner(cols[0]);

    let files_list = List::new(file_items)
        .highlight_style(
            Style::default()
                .bg(app.theme.bg_selection)
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .block(files_block);
    f.render_stateful_widget(files_list, cols[0], &mut fstate);

    let f_off = fstate.offset();
    for vis_y in 0..files_inner.height as usize {
        let idx = f_off + vis_y;
        if idx < app.vault.files.len() {
            app.register_click_region(
                Rect::new(
                    files_inner.x,
                    files_inner.y + vis_y as u16,
                    files_inner.width,
                    1,
                ),
                ClickTarget::TransferFileRow(idx),
            );
        }
    }

    // Right: Active Expiring Download Links & CLI Snippets
    let shares = app.transfer_reg.list_active_shares();
    let mut share_lines: Vec<Line<'static>> = Vec::new();
    if shares.is_empty() {
        share_lines.push(Line::from(""));
        share_lines.push(Line::from(Span::styled(
            "  No active signed download links.",
            Style::default().fg(app.theme.fg_muted),
        )));
        share_lines.push(Line::from(Span::styled(
            "  Select any file on the left and press [d] (or [Z] for whole vault .zip).",
            Style::default().fg(app.theme.fg_dim),
        )));
        share_lines.push(Line::from(""));
        share_lines.push(Line::from(Span::styled(
            "  Links copy automatically to your local clipboard over SSH when OSC 52 is ON.",
            Style::default().fg(app.theme.success),
        )));
    } else {
        for (idx, s) in shares.iter().enumerate() {
            let is_sel = app.transfer_focus_shares && idx == app.transfer_share_cursor;
            let url = app.transfer_reg.share_url(&base_url, s);
            share_lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ▸ " } else { " • " },
                    Style::default().fg(app.theme.accent),
                ),
                Span::styled(
                    format!("{} ", s.download_name),
                    Style::default()
                        .fg(if is_sel {
                            app.theme.warning
                        } else {
                            app.theme.fg
                        })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "(expires {} · {} downloads)",
                        s.expires_at.format("%H:%M"),
                        s.downloads
                    ),
                    Style::default().fg(app.theme.fg_muted),
                ),
            ]));
            share_lines.push(Line::from(Span::styled(
                format!("   {}", url),
                Style::default().fg(app.theme.wikilink),
            )));
            share_lines.push(Line::from(Span::styled(
                format!("   curl -fLO \"{}\"", url),
                Style::default().fg(app.theme.code_fg),
            )));
            share_lines.push(Line::from(""));
        }
    }

    let shares_box = Paragraph::new(share_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(app.transfer_focus_shares))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    " Active Expiring Download Links (Tab focus · [c] copy · [x] revoke) ",
                    app.theme.title_style(app.transfer_focus_shares),
                )),
        );
    f.render_widget(shares_box, cols[1]);
}

/// Clean optional landing screen when SSH / Remote Transfer mode is OFF (default on clean install).
fn draw_optional_remote_disabled(f: &mut Frame, area: Rect, app: &App) {
    let border_type = app.config.border_style.to_border_type();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);

    let pub_url = app
        .config
        .server
        .public_url
        .as_deref()
        .unwrap_or("(not configured — optional)");
    let ssh_hint = app
        .config
        .server
        .ssh_host_hint
        .as_deref()
        .unwrap_or("(not configured — optional)");

    let left_lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  Status: ",
                Style::default().fg(app.theme.fg_muted),
            ),
            Span::styled(
                " LOCAL-ONLY MODE (SSH & Remote Server OFF) ",
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.fg_dim)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  Orbit KB works completely offline & locally on your machine with zero open ports.",
            Style::default().fg(app.theme.fg),
        )),
        Line::from(Span::styled(
            "  Enable this optional section ONLY if you access your vault over SSH or want",
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(Span::styled(
            "  signed HTTP file downloads/uploads through a Cloudflare Tunnel.",
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                " ▶ [E] Enable SSH & Remote Transfer Server ",
                Style::default()
                    .fg(app.theme.bg)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  ── Optional SSH & Tunnel Settings ──",
            Style::default()
                .fg(app.theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("  [B] Bind Address:         ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                app.config.server.bind_addr.clone(),
                Style::default().fg(app.theme.fg),
            ),
        ]),
        Line::from(vec![
            Span::styled("  [U] Cloudflare Tunnel:    ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(pub_url.to_string(), Style::default().fg(app.theme.wikilink)),
        ]),
        Line::from(vec![
            Span::styled("  [O] OSC 52 SSH Clipboard: ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(
                if app.config.server.osc52_clipboard {
                    "Enabled"
                } else {
                    "Disabled"
                },
                Style::default().fg(app.theme.accent),
            ),
        ]),
        Line::from(vec![
            Span::styled("  [H] SSH Host Hint:        ", Style::default().fg(app.theme.fg_muted)),
            Span::styled(ssh_hint.to_string(), Style::default().fg(app.theme.fg_dim)),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  Note: Press [u] anytime to fetch a web URL into your vault even in local mode.",
            Style::default().fg(app.theme.fg_muted),
        )),
    ];

    let left_block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(app.theme.border_style(true))
        .style(Style::default().bg(app.theme.bg_panel))
        .title(Span::styled(
            " SSH & Remote Access (Optional) ",
            app.theme.title_style(true),
        ));
    let left_inner = left_block.inner(cols[0]);
    f.render_widget(
        Paragraph::new(left_lines)
            .wrap(Wrap { trim: false })
            .block(left_block),
        cols[0],
    );

    // Clickable Enable button (line index 7 inside left_inner)
    if left_inner.height > 7 {
        app.register_click_region(
            Rect::new(
                left_inner.x + 2,
                left_inner.y + 7,
                44.min(left_inner.width.saturating_sub(2)),
                1,
            ),
            ClickTarget::ToggleRemoteServer,
        );
    }

    // Right: Optional SSH + Cloudflare Tunnel Quick Guide
    let guide_lines = vec![
        Line::from(Span::styled(
            " Optional: Remote Access Setup Guide",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            " 1. Run Orbit KB on your home server inside tmux:",
            Style::default().fg(app.theme.fg),
        )),
        Line::from(Span::styled(
            "    tmux new -s brain",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(Span::styled(
            "    orbit-kb --remote ~/Vault",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(""),
        Line::from(Span::styled(
            " 2. Expose SSH & Transfer Portal via Cloudflare Tunnel:",
            Style::default().fg(app.theme.fg),
        )),
        Line::from(Span::styled(
            "    ingress:",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(Span::styled(
            "      - hostname: ssh-kb.yourdomain.com",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(Span::styled(
            "        service: ssh://localhost:22",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(Span::styled(
            "      - hostname: kb-dl.yourdomain.com",
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(Span::styled(
            format!("        service: http://{}", app.config.server.bind_addr),
            Style::default().fg(app.theme.code_fg),
        )),
        Line::from(""),
        Line::from(Span::styled(
            " 3. Press [E] on the left to enable the server now,",
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(Span::styled(
            "    then [U] to set https://kb-dl.yourdomain.com.",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];

    let guide = Paragraph::new(guide_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(app.theme.border_style(false))
                .style(Style::default().bg(app.theme.bg_panel))
                .title(Span::styled(
                    " SSH & Tunnel Guide ",
                    app.theme.title_style(false),
                )),
        );
    f.render_widget(guide, cols[1]);
}

fn truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = chars[..max_chars - 1].iter().collect();
        out.push('…');
        out
    }
}

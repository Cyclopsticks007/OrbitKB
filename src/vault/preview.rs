use image::GenericImageView;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

use crate::markdown::tables::{ParsedTable, parse_delimited_table};
use crate::theme::Theme;

#[derive(Debug, Clone)]
pub enum FilePreview {
    ImageHalfBlocks {
        width_px: u32,
        height_px: u32,
        lines: Vec<Line<'static>>,
    },
    Table {
        table: ParsedTable,
        row_count: usize,
    },
    TextLines {
        language: String,
        lines: Vec<String>,
    },
    BinaryInfo {
        mime: String,
        size_bytes: u64,
        sha256: String,
        magic_summary: String,
    },
}

/// Render an image file into Ratatui `Line`s using truecolor Unicode half-blocks (`▀`),
/// matching `sihooleebd/orbit`'s terminal artwork rendering over SSH!
pub fn render_image_halfblocks(path: &Path, max_cols: u16, max_rows: u16) -> Option<FilePreview> {
    let img = image::open(path).ok()?;
    let (orig_w, orig_h) = img.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return None;
    }

    let target_cols = (max_cols.saturating_sub(4)).clamp(8, 120) as u32;
    let target_px_h = ((max_rows.saturating_sub(4)).clamp(4, 60) as u32) * 2;

    // Preserve aspect ratio
    let scale_x = target_cols as f64 / orig_w as f64;
    let scale_y = target_px_h as f64 / orig_h as f64;
    let scale = scale_x.min(scale_y).min(1.0);

    let w = ((orig_w as f64 * scale).round() as u32).max(1);
    let h = ((orig_h as f64 * scale).round() as u32).max(2);

    let resized = img
        .resize_exact(w, h, image::imageops::FilterType::Triangle)
        .to_rgba8();

    let mut lines = Vec::with_capacity(((h + 1) / 2) as usize);
    let mut y = 0;
    while y < h {
        let mut spans = Vec::with_capacity(w as usize);
        for x in 0..w {
            let top = resized.get_pixel(x, y).0;
            let bot = if y + 1 < h {
                resized.get_pixel(x, y + 1).0
            } else {
                [11, 14, 23, 0]
            };

            let top_c = blend_alpha(top);
            let bot_c = blend_alpha(bot);
            spans.push(Span::styled(
                "▀",
                Style::default().fg(top_c).bg(bot_c),
            ));
        }
        lines.push(Line::from(spans));
        y += 2;
    }

    Some(FilePreview::ImageHalfBlocks {
        width_px: orig_w,
        height_px: orig_h,
        lines,
    })
}

fn blend_alpha(rgba: [u8; 4]) -> Color {
    let a = rgba[3] as u16;
    let bg = [16u16, 21, 34];
    let r = ((rgba[0] as u16 * a + bg[0] * (255 - a)) / 255) as u8;
    let g = ((rgba[1] as u16 * a + bg[1] * (255 - a)) / 255) as u8;
    let b = ((rgba[2] as u16 * a + bg[2] * (255 - a)) / 255) as u8;
    Color::Rgb(r, g, b)
}

pub fn load_non_md_preview(path: &Path, max_cols: u16, max_rows: u16) -> FilePreview {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp") {
        if let Some(img_prev) = render_image_halfblocks(path, max_cols, max_rows) {
            return img_prev;
        }
    }

    if ext == "csv" || ext == "tsv" {
        if let Ok(raw) = fs::read_to_string(path) {
            let delim = if ext == "tsv" { '\t' } else { ',' };
            if let Some(table) = parse_delimited_table(&raw, delim) {
                let row_count = table.rows.len();
                return FilePreview::Table { table, row_count };
            }
        }
    }

    // Read up to 256 KB to decide text vs binary
    if let Ok(bytes) = fs::read(path) {
        let size_bytes = bytes.len() as u64;
        let sample_len = bytes.len().min(8192);
        let has_nul = bytes[..sample_len].contains(&0);

        if !has_nul {
            if let Ok(text) = String::from_utf8(bytes.clone()) {
                let lines: Vec<String> = text.lines().take(500).map(|s| s.to_string()).collect();
                return FilePreview::TextLines {
                    language: ext,
                    lines,
                };
            }
        }

        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha256 = format!("{:x}", hasher.finalize());
        let mime = mime_guess::from_path(path)
            .first_or_octet_stream()
            .to_string();
        let magic_summary = detect_magic_summary(&bytes, &ext);

        return FilePreview::BinaryInfo {
            mime,
            size_bytes,
            sha256,
            magic_summary,
        };
    }

    FilePreview::BinaryInfo {
        mime: "application/octet-stream".to_string(),
        size_bytes: 0,
        sha256: String::from("unavailable"),
        magic_summary: String::from("Unreadable file"),
    }
}

fn detect_magic_summary(bytes: &[u8], ext: &str) -> String {
    if bytes.starts_with(b"%PDF-") {
        let ver = String::from_utf8_lossy(&bytes[5..bytes.len().min(12)]);
        let ver_clean = ver.lines().next().unwrap_or("1.x");
        let page_count = bytes
            .windows(6)
            .filter(|w| *w == b"/Page " || *w == b"/Page\n" || *w == b"/Page/")
            .count();
        if page_count > 0 {
            format!("PDF Document (v{}, ~{} pages)", ver_clean.trim(), page_count)
        } else {
            format!("PDF Document (v{})", ver_clean.trim())
        }
    } else if bytes.starts_with(b"PK\x03\x04") {
        match ext {
            "docx" => "Microsoft Word OpenXML Document (.docx)".to_string(),
            "xlsx" => "Microsoft Excel OpenXML Workbook (.xlsx)".to_string(),
            "pptx" => "Microsoft PowerPoint Presentation (.pptx)".to_string(),
            _ => "ZIP Archive Container".to_string(),
        }
    } else if bytes.starts_with(b"\x89PNG") {
        "PNG Raster Image".to_string()
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "JPEG Image".to_string()
    } else if bytes.starts_with(b"SQLite format 3") {
        "SQLite 3 Database".to_string()
    } else {
        format!("Binary Attachment (.{})", if ext.is_empty() { "bin" } else { ext })
    }
}

pub fn format_human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn render_binary_inspector_lines(
    rel_path: &str,
    mime: &str,
    size_bytes: u64,
    sha256: &str,
    magic_summary: &str,
    theme: &Theme,
) -> Vec<Line<'static>> {
    vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  File       ", Style::default().fg(theme.fg_muted)),
            Span::styled(rel_path.to_string(), Style::default().fg(theme.accent)),
        ]),
        Line::from(vec![
            Span::styled("  Format     ", Style::default().fg(theme.fg_muted)),
            Span::styled(magic_summary.to_string(), Style::default().fg(theme.fg)),
        ]),
        Line::from(vec![
            Span::styled("  MIME Type  ", Style::default().fg(theme.fg_muted)),
            Span::styled(mime.to_string(), Style::default().fg(theme.fg_dim)),
        ]),
        Line::from(vec![
            Span::styled("  Size       ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                format!("{} ({} bytes)", format_human_size(size_bytes), size_bytes),
                Style::default().fg(theme.success),
            ),
        ]),
        Line::from(vec![
            Span::styled("  SHA-256    ", Style::default().fg(theme.fg_muted)),
            Span::styled(sha256.to_string(), Style::default().fg(theme.fg_dim)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Tip: Press ", Style::default().fg(theme.fg_dim)),
            Span::styled("[d]", Style::default().fg(theme.accent)),
            Span::styled(
                " to generate a signed HTTP download link & copy via OSC 52 clipboard!",
                Style::default().fg(theme.fg_dim),
            ),
        ]),
    ]
}

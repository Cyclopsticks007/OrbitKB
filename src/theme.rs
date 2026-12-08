use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::BorderType;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BorderKind {
    Rounded,
    Plain,
    Double,
    Thick,
    Quadrant,
}

impl BorderKind {
    pub const ALL: [BorderKind; 5] = [
        BorderKind::Rounded,
        BorderKind::Plain,
        BorderKind::Double,
        BorderKind::Thick,
        BorderKind::Quadrant,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&b| b == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&b| b == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            BorderKind::Rounded => "Rounded",
            BorderKind::Plain => "Plain",
            BorderKind::Double => "Double",
            BorderKind::Thick => "Thick",
            BorderKind::Quadrant => "Quadrant",
        }
    }

    pub fn to_border_type(self) -> BorderType {
        match self {
            BorderKind::Rounded => BorderType::Rounded,
            BorderKind::Plain => BorderType::Plain,
            BorderKind::Double => BorderType::Double,
            BorderKind::Thick => BorderType::Thick,
            BorderKind::Quadrant => BorderType::QuadrantInside,
        }
    }

    pub fn table_chars(self) -> TableBoxChars {
        match self {
            BorderKind::Rounded => TableBoxChars {
                top_left: '╭',
                top_mid: '┬',
                top_right: '╮',
                mid_left: '├',
                mid_mid: '┼',
                mid_right: '┤',
                bot_left: '╰',
                bot_mid: '┴',
                bot_right: '╯',
                horiz: '─',
                vert: '│',
                header_horiz: '═',
            },
            BorderKind::Double => TableBoxChars {
                top_left: '╔',
                top_mid: '╦',
                top_right: '╗',
                mid_left: '╠',
                mid_mid: '╬',
                mid_right: '╣',
                bot_left: '╚',
                bot_mid: '╩',
                bot_right: '╝',
                horiz: '═',
                vert: '║',
                header_horiz: '═',
            },
            BorderKind::Thick => TableBoxChars {
                top_left: '┏',
                top_mid: '┳',
                top_right: '┓',
                mid_left: '┣',
                mid_mid: '╋',
                mid_right: '┫',
                bot_left: '┗',
                bot_mid: '┻',
                bot_right: '┛',
                horiz: '━',
                vert: '┃',
                header_horiz: '━',
            },
            BorderKind::Plain | BorderKind::Quadrant => TableBoxChars {
                top_left: '┌',
                top_mid: '┬',
                top_right: '┐',
                mid_left: '├',
                mid_mid: '┼',
                mid_right: '┤',
                bot_left: '└',
                bot_mid: '┴',
                bot_right: '┘',
                horiz: '─',
                vert: '│',
                header_horiz: '─',
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TableBoxChars {
    pub top_left: char,
    pub top_mid: char,
    pub top_right: char,
    pub mid_left: char,
    pub mid_mid: char,
    pub mid_right: char,
    pub bot_left: char,
    pub bot_mid: char,
    pub bot_right: char,
    pub horiz: char,
    pub vert: char,
    pub header_horiz: char,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconKind {
    Unicode,
    Nerd,
    Ascii,
}

impl IconKind {
    pub const ALL: [IconKind; 3] = [IconKind::Unicode, IconKind::Nerd, IconKind::Ascii];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&i| i == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&i| i == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            IconKind::Unicode => "Unicode",
            IconKind::Nerd => "Nerd Fonts",
            IconKind::Ascii => "ASCII",
        }
    }

    pub fn icons(self) -> IconSet {
        match self {
            IconKind::Unicode => IconSet {
                orbit_logo: "◎",
                folder_closed: "▸ 📁",
                folder_open: "▾ 📂",
                note_md: "◈",
                todo_file: "☑",
                base_db: "⊞",
                canvas_file: "❖",
                image_file: "▣",
                pdf_file: "▤",
                archive_file: "◫",
                data_file: "▦",
                other_file: "▫",
                wikilink: "🔗",
                backlink: "↩",
                tag: "♯",
                search: "⌕",
                download: "⇩",
                upload: "⇧",
                server_on: "⚡",
                mindmap: "✦",
                graph: "◉",
                checkbox_off: "☐",
                checkbox_on: "☑",
                callout_note: "ℹ",
                callout_tip: "★",
                callout_warn: "⚠",
            },
            IconKind::Nerd => IconSet {
                orbit_logo: "󰑣",
                folder_closed: "󰉋",
                folder_open: "󰝰",
                note_md: "󰍔",
                todo_file: "󰄲",
                base_db: "󰆼",
                canvas_file: "󰠱",
                image_file: "󰋩",
                pdf_file: "󰈦",
                archive_file: "󰀼",
                data_file: "󰈛",
                other_file: "󰈔",
                wikilink: "󰌷",
                backlink: "󰁯",
                tag: "󰓹",
                search: "󰍉",
                download: "󰇚",
                upload: "󰕒",
                server_on: "󰒋",
                mindmap: "󰙅",
                graph: "󱁉",
                checkbox_off: "󰄱",
                checkbox_on: "󰄲",
                callout_note: "󰋽",
                callout_tip: "󰌶",
                callout_warn: "󰀪",
            },
            IconKind::Ascii => IconSet {
                orbit_logo: "(*)",
                folder_closed: "[+]",
                folder_open: "[-]",
                note_md: "[M]",
                todo_file: "[T]",
                base_db: "[B]",
                canvas_file: "[C]",
                image_file: "[I]",
                pdf_file: "[P]",
                archive_file: "[Z]",
                data_file: "[D]",
                other_file: "[F]",
                wikilink: "->",
                backlink: "<-",
                tag: "#",
                search: "?",
                download: "v",
                upload: "^",
                server_on: "*",
                mindmap: "+",
                graph: "o",
                checkbox_off: "[ ]",
                checkbox_on: "[x]",
                callout_note: "[i]",
                callout_tip: "[*]",
                callout_warn: "[!]",
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IconSet {
    pub orbit_logo: &'static str,
    pub folder_closed: &'static str,
    pub folder_open: &'static str,
    pub note_md: &'static str,
    pub todo_file: &'static str,
    pub base_db: &'static str,
    pub canvas_file: &'static str,
    pub image_file: &'static str,
    pub pdf_file: &'static str,
    pub archive_file: &'static str,
    pub data_file: &'static str,
    pub other_file: &'static str,
    pub wikilink: &'static str,
    pub backlink: &'static str,
    pub tag: &'static str,
    pub search: &'static str,
    pub download: &'static str,
    pub upload: &'static str,
    pub server_on: &'static str,
    pub mindmap: &'static str,
    pub graph: &'static str,
    pub checkbox_off: &'static str,
    pub checkbox_on: &'static str,
    pub callout_note: &'static str,
    pub callout_tip: &'static str,
    pub callout_warn: &'static str,
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: &'static str,
    pub bg: Color,
    pub bg_panel: Color,
    pub bg_elevated: Color,
    pub bg_selection: Color,
    pub fg: Color,
    pub fg_dim: Color,
    pub fg_muted: Color,
    pub accent: Color,
    pub accent_secondary: Color,
    pub border: Color,
    pub border_focused: Color,
    pub wikilink: Color,
    pub wikilink_missing: Color,
    pub tag_fg: Color,
    pub tag_bg: Color,
    pub h1: Color,
    pub h2: Color,
    pub h3: Color,
    pub h4: Color,
    pub table_border: Color,
    pub table_header_bg: Color,
    pub table_header_fg: Color,
    pub table_alt_bg: Color,
    pub code_fg: Color,
    pub code_bg: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

impl Theme {
    pub fn built_in() -> Vec<Theme> {
        vec![
            // 1. Orbit Dark — Signature cosmic cyan + violet palette inspired by sihooleebd/orbit
            Theme {
                name: "Orbit Dark",
                bg: rgb(11, 14, 23),
                bg_panel: rgb(16, 21, 34),
                bg_elevated: rgb(24, 31, 48),
                bg_selection: rgb(32, 48, 76),
                fg: rgb(226, 232, 240),
                fg_dim: rgb(148, 163, 184),
                fg_muted: rgb(100, 116, 139),
                accent: rgb(56, 189, 248),
                accent_secondary: rgb(168, 85, 247),
                border: rgb(42, 54, 79),
                border_focused: rgb(56, 189, 248),
                wikilink: rgb(125, 211, 252),
                wikilink_missing: rgb(251, 146, 60),
                tag_fg: rgb(216, 180, 254),
                tag_bg: rgb(46, 26, 71),
                h1: rgb(56, 189, 248),
                h2: rgb(192, 132, 252),
                h3: rgb(52, 211, 153),
                h4: rgb(251, 191, 36),
                table_border: rgb(59, 76, 110),
                table_header_bg: rgb(25, 37, 61),
                table_header_fg: rgb(125, 211, 252),
                table_alt_bg: rgb(14, 19, 31),
                code_fg: rgb(167, 243, 208),
                code_bg: rgb(20, 27, 43),
                success: rgb(52, 211, 153),
                warning: rgb(251, 191, 36),
                error: rgb(248, 113, 113),
            },
            // 2. Catppuccin Mocha
            Theme {
                name: "Catppuccin Mocha",
                bg: rgb(30, 30, 46),
                bg_panel: rgb(24, 24, 37),
                bg_elevated: rgb(49, 50, 68),
                bg_selection: rgb(69, 71, 90),
                fg: rgb(205, 214, 244),
                fg_dim: rgb(166, 173, 200),
                fg_muted: rgb(108, 112, 134),
                accent: rgb(203, 166, 247),
                accent_secondary: rgb(137, 180, 250),
                border: rgb(69, 71, 90),
                border_focused: rgb(203, 166, 247),
                wikilink: rgb(137, 220, 235),
                wikilink_missing: rgb(250, 179, 135),
                tag_fg: rgb(245, 194, 231),
                tag_bg: rgb(59, 44, 68),
                h1: rgb(203, 166, 247),
                h2: rgb(137, 180, 250),
                h3: rgb(166, 227, 161),
                h4: rgb(249, 226, 175),
                table_border: rgb(88, 91, 112),
                table_header_bg: rgb(49, 50, 68),
                table_header_fg: rgb(203, 166, 247),
                table_alt_bg: rgb(27, 27, 42),
                code_fg: rgb(166, 227, 161),
                code_bg: rgb(36, 39, 58),
                success: rgb(166, 227, 161),
                warning: rgb(249, 226, 175),
                error: rgb(243, 139, 168),
            },
            // 3. Tokyo Night
            Theme {
                name: "Tokyo Night",
                bg: rgb(26, 27, 38),
                bg_panel: rgb(22, 22, 30),
                bg_elevated: rgb(36, 40, 59),
                bg_selection: rgb(51, 70, 124),
                fg: rgb(192, 202, 245),
                fg_dim: rgb(169, 177, 214),
                fg_muted: rgb(86, 95, 137),
                accent: rgb(122, 162, 247),
                accent_secondary: rgb(187, 154, 247),
                border: rgb(59, 66, 97),
                border_focused: rgb(122, 162, 247),
                wikilink: rgb(125, 207, 255),
                wikilink_missing: rgb(255, 158, 100),
                tag_fg: rgb(187, 154, 247),
                tag_bg: rgb(42, 38, 68),
                h1: rgb(122, 162, 247),
                h2: rgb(187, 154, 247),
                h3: rgb(158, 206, 106),
                h4: rgb(224, 175, 104),
                table_border: rgb(65, 72, 104),
                table_header_bg: rgb(36, 40, 59),
                table_header_fg: rgb(125, 207, 255),
                table_alt_bg: rgb(22, 24, 34),
                code_fg: rgb(158, 206, 106),
                code_bg: rgb(31, 35, 53),
                success: rgb(158, 206, 106),
                warning: rgb(224, 175, 104),
                error: rgb(247, 118, 142),
            },
            // 4. Dracula
            Theme {
                name: "Dracula",
                bg: rgb(40, 42, 54),
                bg_panel: rgb(33, 34, 44),
                bg_elevated: rgb(52, 55, 70),
                bg_selection: rgb(68, 71, 90),
                fg: rgb(248, 248, 242),
                fg_dim: rgb(189, 147, 249),
                fg_muted: rgb(98, 114, 164),
                accent: rgb(189, 147, 249),
                accent_secondary: rgb(255, 121, 198),
                border: rgb(68, 71, 90),
                border_focused: rgb(255, 121, 198),
                wikilink: rgb(139, 233, 253),
                wikilink_missing: rgb(255, 184, 108),
                tag_fg: rgb(255, 121, 198),
                tag_bg: rgb(62, 42, 68),
                h1: rgb(255, 121, 198),
                h2: rgb(189, 147, 249),
                h3: rgb(80, 250, 123),
                h4: rgb(241, 250, 140),
                table_border: rgb(98, 114, 164),
                table_header_bg: rgb(52, 55, 70),
                table_header_fg: rgb(139, 233, 253),
                table_alt_bg: rgb(36, 38, 49),
                code_fg: rgb(80, 250, 123),
                code_bg: rgb(33, 34, 44),
                success: rgb(80, 250, 123),
                warning: rgb(241, 250, 140),
                error: rgb(255, 85, 85),
            },
            // 5. Nord
            Theme {
                name: "Nord",
                bg: rgb(46, 52, 64),
                bg_panel: rgb(59, 66, 82),
                bg_elevated: rgb(67, 76, 94),
                bg_selection: rgb(76, 86, 106),
                fg: rgb(236, 239, 244),
                fg_dim: rgb(216, 222, 233),
                fg_muted: rgb(129, 161, 193),
                accent: rgb(136, 192, 208),
                accent_secondary: rgb(180, 142, 173),
                border: rgb(76, 86, 106),
                border_focused: rgb(136, 192, 208),
                wikilink: rgb(143, 188, 187),
                wikilink_missing: rgb(208, 135, 112),
                tag_fg: rgb(236, 239, 244),
                tag_bg: rgb(94, 129, 172),
                h1: rgb(136, 192, 208),
                h2: rgb(129, 161, 193),
                h3: rgb(163, 190, 140),
                h4: rgb(235, 203, 139),
                table_border: rgb(76, 86, 106),
                table_header_bg: rgb(67, 76, 94),
                table_header_fg: rgb(136, 192, 208),
                table_alt_bg: rgb(52, 59, 73),
                code_fg: rgb(163, 190, 140),
                code_bg: rgb(59, 66, 82),
                success: rgb(163, 190, 140),
                warning: rgb(235, 203, 139),
                error: rgb(191, 97, 106),
            },
            // 6. Gruvbox Dark
            Theme {
                name: "Gruvbox Dark",
                bg: rgb(40, 40, 40),
                bg_panel: rgb(29, 32, 33),
                bg_elevated: rgb(60, 56, 54),
                bg_selection: rgb(80, 73, 69),
                fg: rgb(235, 219, 178),
                fg_dim: rgb(189, 174, 147),
                fg_muted: rgb(146, 131, 116),
                accent: rgb(250, 189, 47),
                accent_secondary: rgb(254, 128, 25),
                border: rgb(80, 73, 69),
                border_focused: rgb(250, 189, 47),
                wikilink: rgb(131, 165, 152),
                wikilink_missing: rgb(254, 128, 25),
                tag_fg: rgb(211, 134, 155),
                tag_bg: rgb(68, 48, 56),
                h1: rgb(250, 189, 47),
                h2: rgb(254, 128, 25),
                h3: rgb(184, 187, 38),
                h4: rgb(131, 165, 152),
                table_border: rgb(102, 92, 84),
                table_header_bg: rgb(60, 56, 54),
                table_header_fg: rgb(250, 189, 47),
                table_alt_bg: rgb(35, 35, 35),
                code_fg: rgb(184, 187, 38),
                code_bg: rgb(50, 48, 47),
                success: rgb(184, 187, 38),
                warning: rgb(250, 189, 47),
                error: rgb(251, 73, 52),
            },
            // 7. Rosé Pine
            Theme {
                name: "Rose Pine",
                bg: rgb(25, 23, 36),
                bg_panel: rgb(31, 29, 46),
                bg_elevated: rgb(38, 35, 58),
                bg_selection: rgb(64, 61, 82),
                fg: rgb(224, 222, 244),
                fg_dim: rgb(144, 140, 170),
                fg_muted: rgb(110, 106, 134),
                accent: rgb(235, 188, 186),
                accent_secondary: rgb(196, 167, 231),
                border: rgb(64, 61, 82),
                border_focused: rgb(235, 188, 186),
                wikilink: rgb(156, 207, 216),
                wikilink_missing: rgb(246, 193, 119),
                tag_fg: rgb(196, 167, 231),
                tag_bg: rgb(52, 43, 73),
                h1: rgb(235, 188, 186),
                h2: rgb(196, 167, 231),
                h3: rgb(156, 207, 216),
                h4: rgb(246, 193, 119),
                table_border: rgb(82, 79, 103),
                table_header_bg: rgb(38, 35, 58),
                table_header_fg: rgb(235, 188, 186),
                table_alt_bg: rgb(28, 26, 41),
                code_fg: rgb(156, 207, 216),
                code_bg: rgb(31, 29, 46),
                success: rgb(156, 207, 216),
                warning: rgb(246, 193, 119),
                error: rgb(235, 111, 146),
            },
            // 8. Kanagawa
            Theme {
                name: "Kanagawa",
                bg: rgb(31, 31, 40),
                bg_panel: rgb(22, 22, 29),
                bg_elevated: rgb(42, 42, 55),
                bg_selection: rgb(45, 79, 103),
                fg: rgb(220, 215, 186),
                fg_dim: rgb(200, 192, 147),
                fg_muted: rgb(114, 113, 105),
                accent: rgb(126, 156, 216),
                accent_secondary: rgb(149, 127, 184),
                border: rgb(54, 54, 70),
                border_focused: rgb(126, 156, 216),
                wikilink: rgb(127, 180, 202),
                wikilink_missing: rgb(255, 160, 102),
                tag_fg: rgb(210, 126, 153),
                tag_bg: rgb(58, 42, 54),
                h1: rgb(126, 156, 216),
                h2: rgb(149, 127, 184),
                h3: rgb(152, 187, 108),
                h4: rgb(230, 195, 132),
                table_border: rgb(84, 84, 109),
                table_header_bg: rgb(42, 42, 55),
                table_header_fg: rgb(126, 156, 216),
                table_alt_bg: rgb(26, 26, 34),
                code_fg: rgb(152, 187, 108),
                code_bg: rgb(36, 36, 46),
                success: rgb(152, 187, 108),
                warning: rgb(230, 195, 132),
                error: rgb(232, 36, 36),
            },
            // 9. Everforest
            Theme {
                name: "Everforest",
                bg: rgb(39, 46, 51),
                bg_panel: rgb(30, 35, 38),
                bg_elevated: rgb(46, 56, 60),
                bg_selection: rgb(65, 75, 80),
                fg: rgb(211, 198, 170),
                fg_dim: rgb(157, 169, 160),
                fg_muted: rgb(122, 132, 120),
                accent: rgb(167, 192, 128),
                accent_secondary: rgb(127, 187, 179),
                border: rgb(65, 75, 80),
                border_focused: rgb(167, 192, 128),
                wikilink: rgb(127, 187, 179),
                wikilink_missing: rgb(230, 152, 117),
                tag_fg: rgb(214, 153, 182),
                tag_bg: rgb(61, 49, 60),
                h1: rgb(167, 192, 128),
                h2: rgb(127, 187, 179),
                h3: rgb(219, 188, 127),
                h4: rgb(230, 152, 117),
                table_border: rgb(79, 91, 88),
                table_header_bg: rgb(46, 56, 60),
                table_header_fg: rgb(167, 192, 128),
                table_alt_bg: rgb(34, 40, 44),
                code_fg: rgb(167, 192, 128),
                code_bg: rgb(46, 56, 60),
                success: rgb(167, 192, 128),
                warning: rgb(219, 188, 127),
                error: rgb(230, 126, 128),
            },
            // 10. One Dark
            Theme {
                name: "One Dark",
                bg: rgb(40, 44, 52),
                bg_panel: rgb(33, 37, 43),
                bg_elevated: rgb(49, 54, 64),
                bg_selection: rgb(62, 68, 81),
                fg: rgb(171, 178, 191),
                fg_dim: rgb(130, 137, 151),
                fg_muted: rgb(92, 99, 112),
                accent: rgb(97, 175, 239),
                accent_secondary: rgb(198, 120, 221),
                border: rgb(62, 68, 81),
                border_focused: rgb(97, 175, 239),
                wikilink: rgb(86, 182, 194),
                wikilink_missing: rgb(209, 154, 102),
                tag_fg: rgb(198, 120, 221),
                tag_bg: rgb(56, 44, 68),
                h1: rgb(97, 175, 239),
                h2: rgb(198, 120, 221),
                h3: rgb(152, 195, 121),
                h4: rgb(229, 192, 123),
                table_border: rgb(75, 82, 99),
                table_header_bg: rgb(49, 54, 64),
                table_header_fg: rgb(97, 175, 239),
                table_alt_bg: rgb(36, 40, 47),
                code_fg: rgb(152, 195, 121),
                code_bg: rgb(33, 37, 43),
                success: rgb(152, 195, 121),
                warning: rgb(229, 192, 123),
                error: rgb(224, 108, 117),
            },
            // 11. Solarized Dark
            Theme {
                name: "Solarized Dark",
                bg: rgb(0, 43, 54),
                bg_panel: rgb(7, 54, 66),
                bg_elevated: rgb(13, 66, 80),
                bg_selection: rgb(22, 82, 98),
                fg: rgb(147, 161, 161),
                fg_dim: rgb(131, 148, 150),
                fg_muted: rgb(88, 110, 117),
                accent: rgb(42, 161, 152),
                accent_secondary: rgb(38, 139, 210),
                border: rgb(22, 82, 98),
                border_focused: rgb(42, 161, 152),
                wikilink: rgb(38, 139, 210),
                wikilink_missing: rgb(203, 75, 22),
                tag_fg: rgb(211, 54, 130),
                tag_bg: rgb(13, 66, 80),
                h1: rgb(38, 139, 210),
                h2: rgb(42, 161, 152),
                h3: rgb(133, 153, 0),
                h4: rgb(181, 137, 0),
                table_border: rgb(88, 110, 117),
                table_header_bg: rgb(7, 54, 66),
                table_header_fg: rgb(42, 161, 152),
                table_alt_bg: rgb(4, 49, 60),
                code_fg: rgb(133, 153, 0),
                code_bg: rgb(7, 54, 66),
                success: rgb(133, 153, 0),
                warning: rgb(181, 137, 0),
                error: rgb(220, 50, 47),
            },
            // 12. Synthwave '84
            Theme {
                name: "Synthwave 84",
                bg: rgb(38, 35, 53),
                bg_panel: rgb(30, 27, 43),
                bg_elevated: rgb(52, 41, 79),
                bg_selection: rgb(73, 55, 110),
                fg: rgb(255, 255, 255),
                fg_dim: rgb(199, 184, 234),
                fg_muted: rgb(132, 139, 189),
                accent: rgb(255, 126, 219),
                accent_secondary: rgb(54, 249, 246),
                border: rgb(73, 55, 110),
                border_focused: rgb(54, 249, 246),
                wikilink: rgb(54, 249, 246),
                wikilink_missing: rgb(254, 222, 93),
                tag_fg: rgb(255, 126, 219),
                tag_bg: rgb(62, 34, 79),
                h1: rgb(255, 126, 219),
                h2: rgb(54, 249, 246),
                h3: rgb(114, 241, 184),
                h4: rgb(254, 222, 93),
                table_border: rgb(104, 78, 153),
                table_header_bg: rgb(52, 41, 79),
                table_header_fg: rgb(54, 249, 246),
                table_alt_bg: rgb(34, 31, 48),
                code_fg: rgb(114, 241, 184),
                code_bg: rgb(30, 27, 43),
                success: rgb(114, 241, 184),
                warning: rgb(254, 222, 93),
                error: rgb(254, 68, 80),
            },
            // 13. Catppuccin Latte (Light Theme)
            Theme {
                name: "Catppuccin Latte",
                bg: rgb(239, 241, 245),
                bg_panel: rgb(230, 233, 239),
                bg_elevated: rgb(220, 224, 232),
                bg_selection: rgb(188, 192, 204),
                fg: rgb(76, 79, 105),
                fg_dim: rgb(92, 95, 119),
                fg_muted: rgb(140, 143, 161),
                accent: rgb(136, 57, 239),
                accent_secondary: rgb(30, 102, 245),
                border: rgb(188, 192, 204),
                border_focused: rgb(136, 57, 239),
                wikilink: rgb(30, 102, 245),
                wikilink_missing: rgb(254, 100, 11),
                tag_fg: rgb(136, 57, 239),
                tag_bg: rgb(220, 224, 232),
                h1: rgb(136, 57, 239),
                h2: rgb(30, 102, 245),
                h3: rgb(64, 160, 43),
                h4: rgb(223, 142, 29),
                table_border: rgb(172, 176, 190),
                table_header_bg: rgb(220, 224, 232),
                table_header_fg: rgb(136, 57, 239),
                table_alt_bg: rgb(233, 236, 242),
                code_fg: rgb(64, 160, 43),
                code_bg: rgb(230, 233, 239),
                success: rgb(64, 160, 43),
                warning: rgb(223, 142, 29),
                error: rgb(210, 15, 57),
            },
        ]
    }

    pub fn by_name(name: &str) -> Theme {
        let themes = Self::built_in();
        themes
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| themes[0].clone())
    }

    pub fn next_name(current: &str) -> &'static str {
        let themes = Self::built_in();
        let idx = themes
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(current))
            .unwrap_or(0);
        themes[(idx + 1) % themes.len()].name
    }

    pub fn prev_name(current: &str) -> &'static str {
        let themes = Self::built_in();
        let idx = themes
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(current))
            .unwrap_or(0);
        themes[(idx + themes.len() - 1) % themes.len()].name
    }

    pub fn border_style(&self, focused: bool) -> Style {
        if focused {
            Style::default().fg(self.border_focused)
        } else {
            Style::default().fg(self.border)
        }
    }

    pub fn title_style(&self, focused: bool) -> Style {
        if focused {
            Style::default()
                .fg(self.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.fg_dim)
        }
    }
}

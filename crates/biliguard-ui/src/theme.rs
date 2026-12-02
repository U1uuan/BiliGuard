//! Modern dual-theme design system (Light / Dark), multi-weight CJK + Monospace typography,
//! elevation shadows, and surface/frame primitives for BiliGuard v2.

use std::path::Path;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, RichText,
    Shadow, Stroke, TextStyle, Visuals,
};

pub const BRAND_MINT: Color32 = Color32::from_rgb(0x5E, 0xEA, 0xD4);
pub const BRAND_CHECK: Color32 = Color32::from_rgb(0x0E, 0x2F, 0x36);

/// Dedicated bold font family backed by `msyhbd.ttc` when available.
pub const FONT_BOLD_NAME: &str = "Bold";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        }
    }

    pub fn from_env() -> Self {
        match std::env::var("BILIGUARD_THEME")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::Light,
        }
    }
}

/// Complete semantic color palette for a theme mode.
#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub mode: ThemeMode,

    // Sidebar
    pub sidebar_bg: Color32,
    pub sidebar_border: Color32,
    pub sidebar_text: Color32,
    pub sidebar_subtext: Color32,
    pub sidebar_section: Color32,
    pub sidebar_item: Color32,
    pub sidebar_item_hover: Color32,
    pub sidebar_active_bg: Color32,
    pub sidebar_active_border: Color32,
    pub sidebar_active_bar: Color32,
    pub sidebar_active_text: Color32,
    pub sidebar_divider: Color32,
    pub sidebar_dot: Color32,

    // Canvas & surfaces
    pub canvas: Color32,
    pub surface: Color32,
    pub surface_subtle: Color32,
    pub surface_hover: Color32,
    pub topbar_bg: Color32,
    pub hero_bg: Color32,
    pub hero_border: Color32,
    pub hero_text: Color32,
    pub hero_muted: Color32,

    // Borders & inputs
    pub border: Color32,
    pub border_strong: Color32,
    pub input_bg: Color32,
    pub input_border: Color32,
    pub divider: Color32,

    // Text hierarchy
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_subtle: Color32,

    // Brand accent (Teal)
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_active: Color32,
    pub accent_soft: Color32,
    pub accent_soft_border: Color32,
    pub accent_text: Color32,

    // Danger
    pub danger: Color32,
    pub danger_hover: Color32,
    pub danger_soft: Color32,
    pub danger_border: Color32,
    pub danger_text: Color32,

    // Semantic chips & notices
    pub chip_neutral_bg: Color32,
    pub chip_neutral_border: Color32,
    pub chip_neutral_fg: Color32,

    pub chip_safe_bg: Color32,
    pub chip_safe_border: Color32,
    pub chip_safe_fg: Color32,

    pub chip_hit_bg: Color32,
    pub chip_hit_border: Color32,
    pub chip_hit_fg: Color32,

    pub chip_danger_bg: Color32,
    pub chip_danger_border: Color32,
    pub chip_danger_fg: Color32,

    pub notice_bad_bg: Color32,
    pub notice_bad_border: Color32,
    pub notice_bad_fg: Color32,

    pub notice_good_bg: Color32,
    pub notice_good_border: Color32,
    pub notice_good_fg: Color32,

    // Tables & code
    pub table_head_bg: Color32,
    pub table_head_fg: Color32,
    pub table_row_hover: Color32,
    pub table_row_border: Color32,
    pub code_bg: Color32,
    pub avatar_bg: Color32,
    pub segmented_track: Color32,
    pub segmented_pill: Color32,
    pub toggle_off: Color32,

    // Shadows
    pub card_shadow: Shadow,
    pub modal_shadow: Shadow,
    pub pill_shadow: Shadow,
    pub backdrop: Color32,
}

impl ThemePalette {
    pub const LIGHT: Self = Self {
        mode: ThemeMode::Light,

        sidebar_bg: Color32::from_rgb(0x0E, 0x24, 0x2F),
        sidebar_border: Color32::from_rgb(0x16, 0x34, 0x42),
        sidebar_text: Color32::from_rgb(0xF0, 0xFA, 0xFA),
        sidebar_subtext: Color32::from_rgb(0x8D, 0xB3, 0xBF),
        sidebar_section: Color32::from_rgb(0x78, 0x9F, 0xAC),
        sidebar_item: Color32::from_rgb(0xC9, 0xDF, 0xE5),
        sidebar_item_hover: Color32::from_rgb(0x15, 0x33, 0x40),
        sidebar_active_bg: Color32::from_rgb(0x18, 0x3E, 0x48),
        sidebar_active_border: Color32::from_rgb(0x25, 0x5B, 0x65),
        sidebar_active_bar: Color32::from_rgb(0x5E, 0xEA, 0xD4),
        sidebar_active_text: Color32::from_rgb(0xA7, 0xF3, 0xD0),
        sidebar_divider: Color32::from_rgb(0x1E, 0x40, 0x4D),
        sidebar_dot: Color32::from_rgb(0x4A, 0xDE, 0x80),

        canvas: Color32::from_rgb(0xF4, 0xF7, 0xF9),
        surface: Color32::WHITE,
        surface_subtle: Color32::from_rgb(0xF8, 0xFA, 0xFC),
        surface_hover: Color32::from_rgb(0xF1, 0xF6, 0xF8),
        topbar_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        hero_bg: Color32::from_rgb(0xEB, 0xF7, 0xF4),
        hero_border: Color32::from_rgb(0xC5, 0xE6, 0xDD),
        hero_text: Color32::from_rgb(0x0F, 0x2F, 0x34),
        hero_muted: Color32::from_rgb(0x3F, 0x63, 0x61),

        border: Color32::from_rgb(0xE3, 0xEB, 0xF0),
        border_strong: Color32::from_rgb(0xCB, 0xD8, 0xE0),
        input_bg: Color32::from_rgb(0xFC, 0xFD, 0xFE),
        input_border: Color32::from_rgb(0xC6, 0xD5, 0xDD),
        divider: Color32::from_rgb(0xEA, 0xF0, 0xF4),

        text_primary: Color32::from_rgb(0x0F, 0x24, 0x30),
        text_secondary: Color32::from_rgb(0x33, 0x4B, 0x57),
        text_muted: Color32::from_rgb(0x5A, 0x70, 0x7D),
        text_subtle: Color32::from_rgb(0x82, 0x97, 0xA3),

        accent: Color32::from_rgb(0x0B, 0x7A, 0x70),
        accent_hover: Color32::from_rgb(0x09, 0x66, 0x5E),
        accent_active: Color32::from_rgb(0x07, 0x55, 0x4E),
        accent_soft: Color32::from_rgb(0xE4, 0xF5, 0xF1),
        accent_soft_border: Color32::from_rgb(0xB8, 0xE5, 0xDA),
        accent_text: Color32::from_rgb(0x0A, 0x6B, 0x62),

        danger: Color32::from_rgb(0xC2, 0x30, 0x3A),
        danger_hover: Color32::from_rgb(0xA6, 0x24, 0x2D),
        danger_soft: Color32::from_rgb(0xFC, 0xEC, 0xEE),
        danger_border: Color32::from_rgb(0xF3, 0xC6, 0xCA),
        danger_text: Color32::from_rgb(0x9E, 0x22, 0x2B),

        chip_neutral_bg: Color32::from_rgb(0xED, 0xF2, 0xF6),
        chip_neutral_border: Color32::from_rgb(0xDC, 0xE5, 0xEC),
        chip_neutral_fg: Color32::from_rgb(0x47, 0x5D, 0x6B),

        chip_safe_bg: Color32::from_rgb(0xE2, 0xF6, 0xEC),
        chip_safe_border: Color32::from_rgb(0xB9, 0xE6, 0xCF),
        chip_safe_fg: Color32::from_rgb(0x13, 0x6C, 0x43),

        chip_hit_bg: Color32::from_rgb(0xFE, 0xF3, 0xDC),
        chip_hit_border: Color32::from_rgb(0xF6, 0xD9, 0x9F),
        chip_hit_fg: Color32::from_rgb(0x92, 0x4E, 0x07),

        chip_danger_bg: Color32::from_rgb(0xFD, 0xEA, 0xEC),
        chip_danger_border: Color32::from_rgb(0xF5, 0xC2, 0xC7),
        chip_danger_fg: Color32::from_rgb(0xA1, 0x23, 0x2C),

        notice_bad_bg: Color32::from_rgb(0xFF, 0xF2, 0xEC),
        notice_bad_border: Color32::from_rgb(0xF3, 0xCF, 0xBF),
        notice_bad_fg: Color32::from_rgb(0x8A, 0x33, 0x1E),

        notice_good_bg: Color32::from_rgb(0xE8, 0xF8, 0xF1),
        notice_good_border: Color32::from_rgb(0xBC, 0xE8, 0xD6),
        notice_good_fg: Color32::from_rgb(0x14, 0x61, 0x47),

        table_head_bg: Color32::from_rgb(0xF2, 0xF6, 0xF9),
        table_head_fg: Color32::from_rgb(0x47, 0x5E, 0x6B),
        table_row_hover: Color32::from_rgb(0xF8, 0xFB, 0xFC),
        table_row_border: Color32::from_rgb(0xEB, 0xF1, 0xF4),
        code_bg: Color32::from_rgb(0xF3, 0xF7, 0xFA),
        avatar_bg: Color32::from_rgb(0xDC, 0xF2, 0xEE),
        segmented_track: Color32::from_rgb(0xEB, 0xF1, 0xF5),
        segmented_pill: Color32::WHITE,
        toggle_off: Color32::from_rgb(0xC5, 0xD3, 0xDC),

        card_shadow: Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_black_alpha(12),
        },
        modal_shadow: Shadow {
            offset: [0, 12],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(48),
        },
        pill_shadow: Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha(18),
        },
        backdrop: Color32::from_rgba_premultiplied(6, 15, 20, 132),
    };

    pub const DARK: Self = Self {
        mode: ThemeMode::Dark,

        sidebar_bg: Color32::from_rgb(0x09, 0x16, 0x1D),
        sidebar_border: Color32::from_rgb(0x16, 0x2B, 0x36),
        sidebar_text: Color32::from_rgb(0xEB, 0xF5, 0xF7),
        sidebar_subtext: Color32::from_rgb(0x7E, 0xA1, 0xAE),
        sidebar_section: Color32::from_rgb(0x69, 0x8A, 0x98),
        sidebar_item: Color32::from_rgb(0xBE, 0xD4, 0xDC),
        sidebar_item_hover: Color32::from_rgb(0x11, 0x26, 0x30),
        sidebar_active_bg: Color32::from_rgb(0x13, 0x31, 0x3A),
        sidebar_active_border: Color32::from_rgb(0x1E, 0x4D, 0x57),
        sidebar_active_bar: Color32::from_rgb(0x2D, 0xD4, 0xBF),
        sidebar_active_text: Color32::from_rgb(0x99, 0xF6, 0xE4),
        sidebar_divider: Color32::from_rgb(0x18, 0x30, 0x3B),
        sidebar_dot: Color32::from_rgb(0x4A, 0xDE, 0x80),

        canvas: Color32::from_rgb(0x0F, 0x18, 0x20),
        surface: Color32::from_rgb(0x16, 0x22, 0x2C),
        surface_subtle: Color32::from_rgb(0x1B, 0x28, 0x33),
        surface_hover: Color32::from_rgb(0x1E, 0x2D, 0x3A),
        topbar_bg: Color32::from_rgb(0x13, 0x1E, 0x27),
        hero_bg: Color32::from_rgb(0x12, 0x2A, 0x2E),
        hero_border: Color32::from_rgb(0x1E, 0x47, 0x4D),
        hero_text: Color32::from_rgb(0xE6, 0xF7, 0xF5),
        hero_muted: Color32::from_rgb(0x8C, 0xBA, 0xB6),

        border: Color32::from_rgb(0x24, 0x35, 0x42),
        border_strong: Color32::from_rgb(0x31, 0x47, 0x57),
        input_bg: Color32::from_rgb(0x11, 0x1B, 0x23),
        input_border: Color32::from_rgb(0x2E, 0x43, 0x52),
        divider: Color32::from_rgb(0x22, 0x32, 0x3F),

        text_primary: Color32::from_rgb(0xEC, 0xF4, 0xF8),
        text_secondary: Color32::from_rgb(0xC2, 0xD4, 0xDE),
        text_muted: Color32::from_rgb(0x83, 0x9A, 0xA8),
        text_subtle: Color32::from_rgb(0x63, 0x7A, 0x88),

        accent: Color32::from_rgb(0x14, 0xB8, 0xA6),
        accent_hover: Color32::from_rgb(0x0D, 0x94, 0x88),
        accent_active: Color32::from_rgb(0x0F, 0x76, 0x6E),
        accent_soft: Color32::from_rgb(0x13, 0x32, 0x34),
        accent_soft_border: Color32::from_rgb(0x1F, 0x51, 0x53),
        accent_text: Color32::from_rgb(0x5E, 0xEA, 0xD4),

        danger: Color32::from_rgb(0xE0, 0x4F, 0x5A),
        danger_hover: Color32::from_rgb(0xC9, 0x3B, 0x46),
        danger_soft: Color32::from_rgb(0x33, 0x1B, 0x20),
        danger_border: Color32::from_rgb(0x5A, 0x2B, 0x33),
        danger_text: Color32::from_rgb(0xFB, 0xA3, 0xAA),

        chip_neutral_bg: Color32::from_rgb(0x20, 0x2F, 0x3B),
        chip_neutral_border: Color32::from_rgb(0x2E, 0x42, 0x52),
        chip_neutral_fg: Color32::from_rgb(0xB4, 0xC8, 0xD4),

        chip_safe_bg: Color32::from_rgb(0x13, 0x33, 0x28),
        chip_safe_border: Color32::from_rgb(0x1F, 0x54, 0x42),
        chip_safe_fg: Color32::from_rgb(0x6E, 0xE7, 0xB7),

        chip_hit_bg: Color32::from_rgb(0x36, 0x28, 0x14),
        chip_hit_border: Color32::from_rgb(0x5C, 0x43, 0x1E),
        chip_hit_fg: Color32::from_rgb(0xFD, 0xC9, 0x74),

        chip_danger_bg: Color32::from_rgb(0x38, 0x1B, 0x20),
        chip_danger_border: Color32::from_rgb(0x61, 0x2B, 0x34),
        chip_danger_fg: Color32::from_rgb(0xFC, 0xA5, 0xAE),

        notice_bad_bg: Color32::from_rgb(0x33, 0x1E, 0x19),
        notice_bad_border: Color32::from_rgb(0x5E, 0x34, 0x2A),
        notice_bad_fg: Color32::from_rgb(0xFB, 0xBA, 0xA6),

        notice_good_bg: Color32::from_rgb(0x13, 0x2F, 0x26),
        notice_good_border: Color32::from_rgb(0x1E, 0x52, 0x42),
        notice_good_fg: Color32::from_rgb(0x78, 0xE8, 0xBD),

        table_head_bg: Color32::from_rgb(0x1A, 0x27, 0x32),
        table_head_fg: Color32::from_rgb(0x98, 0xB0, 0xBE),
        table_row_hover: Color32::from_rgb(0x1B, 0x2A, 0x36),
        table_row_border: Color32::from_rgb(0x22, 0x32, 0x3F),
        code_bg: Color32::from_rgb(0x11, 0x1B, 0x23),
        avatar_bg: Color32::from_rgb(0x18, 0x3B, 0x3E),
        segmented_track: Color32::from_rgb(0x11, 0x1B, 0x23),
        segmented_pill: Color32::from_rgb(0x21, 0x32, 0x40),
        toggle_off: Color32::from_rgb(0x33, 0x46, 0x54),

        card_shadow: Shadow {
            offset: [0, 3],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(70),
        },
        modal_shadow: Shadow {
            offset: [0, 16],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(140),
        },
        pill_shadow: Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: Color32::from_black_alpha(64),
        },
        backdrop: Color32::from_rgba_premultiplied(3, 7, 10, 175),
    };
}

pub fn palette_for(mode: ThemeMode) -> &'static ThemePalette {
    match mode {
        ThemeMode::Light => &ThemePalette::LIGHT,
        ThemeMode::Dark => &ThemePalette::DARK,
    }
}

/// Reads the currently active palette from the egui context (defaults to Light).
pub fn palette(ctx: &egui::Context) -> &'static ThemePalette {
    let mode = ctx
        .data(|d| d.get_temp::<ThemeMode>(egui::Id::new("biliguard_theme_mode")))
        .unwrap_or(ThemeMode::Light);
    palette_for(mode)
}

/// Typography helpers using our dedicated Bold (`msyhbd.ttc`) and Monospace (`consola.ttf`) families.
pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_BOLD_NAME.into()))
}

pub fn regular_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn bold_text(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(bold_font(size)).color(color)
}

pub fn body_text(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(regular_font(size)).color(color)
}

pub fn mono_text(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(mono_font(size)).color(color)
}

/// Summary of system font discovery at startup.
#[derive(Clone, Debug, Default)]
pub struct FontLoadReport {
    pub loaded_paths: Vec<String>,
    pub bold_loaded: bool,
    pub mono_loaded: bool,
}

const REGULAR_CJK_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
];

const BOLD_CJK_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\msyhbd.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
];

const MONO_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\lucon.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
];

fn try_read_font(candidates: &[&'static str]) -> Option<(&'static str, Vec<u8>)> {
    for &path in candidates {
        let p = Path::new(path);
        if !p.is_file() {
            continue;
        }
        if let Ok(bytes) = std::fs::read(p)
            && !bytes.is_empty()
        {
            return Some((path, bytes));
        }
    }
    None
}

/// Builds `FontDefinitions` with CJK regular, dedicated CJK bold, and Consolas monospace fonts.
/// Kept backward-compatible with `build_font_definitions(candidates)` unit tests.
pub fn build_font_definitions(candidates: &[&str]) -> (FontDefinitions, FontLoadReport) {
    let mut fonts = FontDefinitions::default();
    let mut report = FontLoadReport::default();

    // 1. Primary proportional CJK font from `candidates`
    let mut regular_key: Option<String> = None;
    for (idx, path) in candidates.iter().enumerate() {
        let p = Path::new(path);
        if !p.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(p) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let key = format!("cjk_reg_{idx}");
        fonts
            .font_data
            .insert(key.clone(), FontData::from_owned(bytes).into());
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, key.clone());
        }
        regular_key = Some(key);
        report.loaded_paths.push((*path).to_string());
        break;
    }

    // 2. Dedicated Bold CJK family (`msyhbd.ttc`), falling back cleanly to Proportional
    let bold_family = FontFamily::Name(FONT_BOLD_NAME.into());
    let mut bold_chain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if regular_key.is_some()
        && let Some((path, bytes)) = try_read_font(BOLD_CJK_CANDIDATES)
    {
        let key = "cjk_bold".to_string();
        fonts
            .font_data
            .insert(key.clone(), FontData::from_owned(bytes).into());
        bold_chain.insert(0, key);
        report.bold_loaded = true;
        report.loaded_paths.push(path.to_string());
    }
    fonts.families.insert(bold_family, bold_chain);

    // 3. Monospace (`consola.ttf`) with CJK fallback so mixed Chinese + UIDs render cleanly
    if regular_key.is_some()
        && let Some((path, bytes)) = try_read_font(MONO_FONT_CANDIDATES)
    {
        let key = "mono_sys".to_string();
        fonts
            .font_data
            .insert(key.clone(), FontData::from_owned(bytes).into());
        if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
            list.insert(0, key);
        }
        report.mono_loaded = true;
        report.loaded_paths.push(path.to_string());
    }
    if let Some(reg_key) = regular_key
        && let Some(list) = fonts.families.get_mut(&FontFamily::Monospace)
    {
        list.push(reg_key);
    }

    (fonts, report)
}

pub fn install_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (fonts, report) = build_font_definitions(REGULAR_CJK_CANDIDATES);
    ctx.set_fonts(fonts);
    report
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("biliguard_theme_mode"), mode));
    let p = palette_for(mode);

    let mut visuals = match mode {
        ThemeMode::Light => Visuals::light(),
        ThemeMode::Dark => Visuals::dark(),
    };

    visuals.panel_fill = p.canvas;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.input_bg;
    visuals.faint_bg_color = p.surface_subtle;
    visuals.code_bg_color = p.code_bg;
    visuals.hyperlink_color = p.accent_text;
    visuals.override_text_color = Some(p.text_primary);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);
    visuals.window_shadow = p.modal_shadow;
    visuals.popup_shadow = p.card_shadow;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        p.accent.r(),
        p.accent.g(),
        p.accent.b(),
        if mode == ThemeMode::Light { 44 } else { 78 },
    );
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.input_bg;
    visuals.widgets.inactive.weak_bg_fill = p.surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = p.surface_subtle;
    visuals.widgets.open.weak_bg_fill = p.surface_subtle;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size.y = 32.0;
    style.spacing.combo_height = 260.0;
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.bar_inner_margin = 3.0;
    style.spacing.scroll.bar_outer_margin = 2.0;

    style
        .text_styles
        .insert(TextStyle::Heading, bold_font(23.0));
    style
        .text_styles
        .insert(TextStyle::Body, regular_font(13.5));
    style
        .text_styles
        .insert(TextStyle::Button, regular_font(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, regular_font(12.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, mono_font(12.5));

    ctx.set_style(style);
}

/// Elevated white/dark card with soft shadow, crisp low-contrast border, and generous padding.
pub fn card_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .shadow(p.card_shadow)
        .inner_margin(Margin::symmetric(20, 16))
}

/// Elevated table container card (zero inner padding so table headers sit flush).
pub fn table_card_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .shadow(p.card_shadow)
        .inner_margin(Margin::same(0))
}

/// Soft mint-teal hero card for Account & Protection overview.
pub fn hero_card_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.hero_bg)
        .stroke(Stroke::new(1.0_f32, p.hero_border))
        .corner_radius(CornerRadius::same(12))
        .shadow(p.card_shadow)
        .inner_margin(Margin::symmetric(22, 18))
}

/// Subtle inset container (for code blocks, sub-panels, stat boxes).
pub fn inset_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.surface_subtle)
        .stroke(Stroke::new(1.0_f32, p.divider))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
}

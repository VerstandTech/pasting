use gpui::{Rgba, WindowAppearance, rgba};
use pasting_domain::ColorRgba;

/// Target platform visual standard governing window placement, radii, typography, and controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformStyle {
    /// Apple macOS HIG (Sonoma/Sequoia vibrancy glass, 16px squircle, top-right tray anchor).
    MacOs,
    /// Microsoft Windows 11 Fluent Design System 2 (Mica/Acrylic, 12px flyout, bottom-right tray anchor).
    Windows,
}

impl PlatformStyle {
    #[must_use]
    pub const fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self::MacOs
        }
    }
}

/// Complete semantic color palette for a given platform and light/dark appearance.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub shell_bg: u32,
    pub shell_border: u32,
    pub rail_bg: u32,
    pub preview_stage_bg: u32,
    pub preview_card_bg: u32,
    pub preview_card_border: u32,
    pub surface_elevated: u32,
    pub input_bg: u32,
    pub row_selected_bg: u32,
    pub row_selected_border: u32,
    pub row_hover_bg: u32,
    pub tab_active_bg: u32,
    pub tab_active_border: u32,
    pub accent: u32,
    pub accent_soft_bg: u32,
    pub accent_soft_border: u32,
    pub cta_bg: u32,
    pub cta_hover: u32,
    pub cta_fg: u32,
    pub btn_bg: u32,
    pub btn_hover: u32,
    pub btn_border: u32,
    pub border_hairline: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub sync_dot: u32,
    pub pin_active: u32,
    pub danger_hover_bg: u32,
    pub danger_hover_fg: u32,
    pub chip_bg: u32,
    pub chip_border: u32,
    pub chip_fg: u32,
    pub code_gutter: u32,
    pub code_plain: u32,
    pub code_keyword: u32,
    pub code_string: u32,
    pub code_type: u32,
    pub code_number: u32,
    pub code_comment: u32,
    pub banner_ok_bg: u32,
    pub banner_ok_border: u32,
    pub banner_ok_fg: u32,
    pub banner_err_bg: u32,
    pub banner_err_border: u32,
    pub banner_err_fg: u32,
}

/// Platform-native layout geometry, radii, font families, and shortcut labels.
#[derive(Debug, Clone, Copy)]
pub struct PlatformMetrics {
    pub style: PlatformStyle,
    pub mono_font: &'static str,
    pub shell_radius: f32,
    pub card_radius: f32,
    pub row_radius: f32,
    pub control_radius: f32,
    pub header_height: f32,
    pub rail_width: f32,
    pub use_fluent_search_box: bool,
    pub use_underline_tabs: bool,
    pub paste_label: &'static str,
    pub plain_label: &'static str,
    pub shortcut_copy_hint: &'static str,
    pub stepper_up: &'static str,
    pub stepper_down: &'static str,
}

/// Resolved design system tokens for the current frame (16 bytes `Copy`).
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub palette: &'static ThemePalette,
    pub metrics: &'static PlatformMetrics,
}

impl Theme {
    pub fn resolve(appearance: WindowAppearance, style: PlatformStyle) -> Self {
        let is_dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let palette = match (style, is_dark) {
            (PlatformStyle::MacOs, true) => &MACOS_OBSIDIAN_LIME_DARK,
            (PlatformStyle::MacOs, false) => &MACOS_LIQUID_FROST_LIGHT,
            (PlatformStyle::Windows, true) => &WINDOWS_FLUENT_MICA_DARK,
            (PlatformStyle::Windows, false) => &WINDOWS_FLUENT_MICA_LIGHT,
        };
        let metrics = match style {
            PlatformStyle::MacOs => &MACOS_METRICS,
            PlatformStyle::Windows => &WINDOWS_METRICS,
        };
        Self { palette, metrics }
    }

    pub fn color(hex_rgba: u32) -> Rgba {
        rgba(hex_rgba)
    }
}

/// Concept 1: Obsidian & Lime Studio (macOS Dark · Brand-Forward Craft)
const MACOS_OBSIDIAN_LIME_DARK: ThemePalette = ThemePalette {
    shell_bg: 0x1113_18EE,
    shell_border: 0xFFFF_FF1E,
    rail_bg: 0x1316_1CD9,
    preview_stage_bg: 0x0F11_16E6,
    preview_card_bg: 0x0B0D_12FA,
    preview_card_border: 0xFFFF_FF14,
    surface_elevated: 0x1A1E_27F5,
    input_bg: 0x181B_23F0,
    row_selected_bg: 0x1D22_2DFF,
    row_selected_border: 0xFFFF_FF16,
    row_hover_bg: 0x1A1E_28B3,
    tab_active_bg: 0x2429_36FF,
    tab_active_border: 0xFFFF_FF14,
    accent: 0x9BF0_54FF,
    accent_soft_bg: 0x9BF0_541F,
    accent_soft_border: 0x9BF0_544D,
    cta_bg: 0x9BF0_54FF,
    cta_hover: 0xAEF7_6FFF,
    cta_fg: 0x0B0E_0BFF,
    btn_bg: 0x1A1E_27CC,
    btn_hover: 0x242A_36FF,
    btn_border: 0xFFFF_FF18,
    border_hairline: 0xFFFF_FF12,
    text_primary: 0xF3F5_F8FF,
    text_secondary: 0xA8B0_C2FF,
    text_muted: 0x6E76_89FF,
    sync_dot: 0x9BF0_54EE,
    pin_active: 0x9BF0_54FF,
    danger_hover_bg: 0x4C1D_24CC,
    danger_hover_fg: 0xFCA5_A5FF,
    chip_bg: 0x171B_24FF,
    chip_border: 0xFFFF_FF16,
    chip_fg: 0xC6CD_DCFF,
    code_gutter: 0x525A_6CFF,
    code_plain: 0xE5E9_F2FF,
    code_keyword: 0xC4B5_FDFF,
    code_string: 0x9BF0_54FF,
    code_type: 0x7DD3_FCFF,
    code_number: 0xFDBA_74FF,
    code_comment: 0x6B72_80FF,
    banner_ok_bg: 0x1826_1AF0,
    banner_ok_border: 0x9BF0_5448,
    banner_ok_fg: 0xB8F9_8AFF,
    banner_err_bg: 0x3B1A_20F0,
    banner_err_border: 0xF871_7144,
    banner_err_fg: 0xFCA5_A5FF,
};

/// Concept 2: Liquid Frost (macOS Light · Apple HIG Daylight Vibrancy)
const MACOS_LIQUID_FROST_LIGHT: ThemePalette = ThemePalette {
    shell_bg: 0xF7F8_FAF0,
    shell_border: 0x0000_0018,
    rail_bg: 0xF0F2_F5EA,
    preview_stage_bg: 0xF7F8_FAE6,
    preview_card_bg: 0xFFFF_FFFF,
    preview_card_border: 0x0000_0012,
    surface_elevated: 0xFFFF_FFFF,
    input_bg: 0xFFFF_FFFF,
    row_selected_bg: 0xFFFF_FFFF,
    row_selected_border: 0x0000_0014,
    row_hover_bg: 0x0000_000A,
    tab_active_bg: 0xFFFF_FFFF,
    tab_active_border: 0x0000_0012,
    accent: 0x52C4_1AFF,
    accent_soft_bg: 0x52C4_1A1A,
    accent_soft_border: 0x52C4_1A44,
    cta_bg: 0x1417_1FFF,
    cta_hover: 0x262B_38FF,
    cta_fg: 0xFFFF_FFFF,
    btn_bg: 0xFFFF_FFDD,
    btn_hover: 0xEBEE_F3FF,
    btn_border: 0x0000_0014,
    border_hairline: 0x0000_0010,
    text_primary: 0x1417_1FFF,
    text_secondary: 0x4B55_63FF,
    text_muted: 0x7C85_96FF,
    sync_dot: 0x52C4_1AFF,
    pin_active: 0x3D9E_10FF,
    danger_hover_bg: 0xFEE2_E2FF,
    danger_hover_fg: 0xB91C_1CFF,
    chip_bg: 0xF3F4_F6FF,
    chip_border: 0x0000_0010,
    chip_fg: 0x3741_51FF,
    code_gutter: 0x9CA3_AFFF,
    code_plain: 0x1F29_37FF,
    code_keyword: 0x6D28_D9FF,
    code_string: 0x1580_3DFF,
    code_type: 0x0369_A1FF,
    code_number: 0xC241_0CFF,
    code_comment: 0x6B72_80FF,
    banner_ok_bg: 0xECFD_F5F5,
    banner_ok_border: 0x52C4_1A44,
    banner_ok_fg: 0x1665_34FF,
    banner_err_bg: 0xFEF2_F2F5,
    banner_err_border: 0xEF44_4444,
    banner_err_fg: 0xB91C_1CFF,
};

/// Concept 4: Windows 11 Fluent Mica (Dark · Authentic `WinUI` 3 / Fluent Design System 2)
const WINDOWS_FLUENT_MICA_DARK: ThemePalette = ThemePalette {
    shell_bg: 0x2020_20F0,
    shell_border: 0xFFFF_FF18,
    rail_bg: 0x2020_20E6,
    preview_stage_bg: 0x1C1C_1CE6,
    preview_card_bg: 0x2727_27FA,
    preview_card_border: 0xFFFF_FF12,
    surface_elevated: 0x2C2C_2CFF,
    input_bg: 0x2B2B_2BFF,
    row_selected_bg: 0x2D2D_2DFF,
    row_selected_border: 0xFFFF_FF10,
    row_hover_bg: 0xFFFF_FF0C,
    tab_active_bg: 0x0000_0000,
    tab_active_border: 0x0000_0000,
    accent: 0x9BF0_54FF,
    accent_soft_bg: 0x9BF0_541F,
    accent_soft_border: 0x9BF0_544D,
    cta_bg: 0x9BF0_54FF,
    cta_hover: 0xAEF7_6FFF,
    cta_fg: 0x0B0E_0BFF,
    btn_bg: 0x3232_32FF,
    btn_hover: 0x3C3C_3CFF,
    btn_border: 0xFFFF_FF16,
    border_hairline: 0xFFFF_FF10,
    text_primary: 0xFFFF_FFFF,
    text_secondary: 0xC8C8_C8FF,
    text_muted: 0x8A8A_8AFF,
    sync_dot: 0x9BF0_54EE,
    pin_active: 0x9BF0_54FF,
    danger_hover_bg: 0x4427_26FF,
    danger_hover_fg: 0xFF99_A4FF,
    chip_bg: 0x1E1E_1EFF,
    chip_border: 0xFFFF_FF14,
    chip_fg: 0xD4D4_D4FF,
    code_gutter: 0x6E6E_6EFF,
    code_plain: 0xF3F3_F3FF,
    code_keyword: 0xC4B5_FDFF,
    code_string: 0x9BF0_54FF,
    code_type: 0x7DD3_FCFF,
    code_number: 0xFDBA_74FF,
    code_comment: 0x7A7A_7AFF,
    banner_ok_bg: 0x1E2B_1EF0,
    banner_ok_border: 0x9BF0_5444,
    banner_ok_fg: 0xB8F9_8AFF,
    banner_err_bg: 0x4427_26F0,
    banner_err_border: 0xFF99_A444,
    banner_err_fg: 0xFF99_A4FF,
};

/// Windows 11 Fluent Mica Light counterpart.
const WINDOWS_FLUENT_MICA_LIGHT: ThemePalette = ThemePalette {
    shell_bg: 0xF3F3_F3F2,
    shell_border: 0x0000_0016,
    rail_bg: 0xF3F3_F3EA,
    preview_stage_bg: 0xF9F9_F9EA,
    preview_card_bg: 0xFFFF_FFFF,
    preview_card_border: 0x0000_0012,
    surface_elevated: 0xFFFF_FFFF,
    input_bg: 0xFFFF_FFFF,
    row_selected_bg: 0x0000_000A,
    row_selected_border: 0x0000_000E,
    row_hover_bg: 0x0000_0008,
    tab_active_bg: 0x0000_0000,
    tab_active_border: 0x0000_0000,
    accent: 0x45A8_16FF,
    accent_soft_bg: 0x45A8_161A,
    accent_soft_border: 0x45A8_1644,
    cta_bg: 0x1A1D_24FF,
    cta_hover: 0x2B30_3BFF,
    cta_fg: 0xFFFF_FFFF,
    btn_bg: 0xFFFF_FFFF,
    btn_hover: 0xEDED_EDFF,
    btn_border: 0x0000_0016,
    border_hairline: 0x0000_0010,
    text_primary: 0x1A1A_1AFF,
    text_secondary: 0x5C5C_5CFF,
    text_muted: 0x7676_76FF,
    sync_dot: 0x45A8_16FF,
    pin_active: 0x3A8F_12FF,
    danger_hover_bg: 0xFDE7_E9FF,
    danger_hover_fg: 0xC42B_1CFF,
    chip_bg: 0xF3F3_F3FF,
    chip_border: 0x0000_0012,
    chip_fg: 0x3A3A_3AFF,
    code_gutter: 0x9CA3_AFFF,
    code_plain: 0x1A1A_1AFF,
    code_keyword: 0x6D28_D9FF,
    code_string: 0x1580_3DFF,
    code_type: 0x0369_A1FF,
    code_number: 0xC241_0CFF,
    code_comment: 0x6B72_80FF,
    banner_ok_bg: 0xECFD_F5F5,
    banner_ok_border: 0x45A8_1644,
    banner_ok_fg: 0x1665_34FF,
    banner_err_bg: 0xFDE7_E9F5,
    banner_err_border: 0xC42B_1C44,
    banner_err_fg: 0xC42B_1CFF,
};

const MACOS_METRICS: PlatformMetrics = PlatformMetrics {
    style: PlatformStyle::MacOs,
    mono_font: "Menlo",
    shell_radius: 16.0,
    card_radius: 12.0,
    row_radius: 8.0,
    control_radius: 8.0,
    header_height: 46.0,
    rail_width: 268.0,
    use_fluent_search_box: false,
    use_underline_tabs: false,
    paste_label: "Paste ↵",
    plain_label: "Plain Text ⇧↵",
    shortcut_copy_hint: "Copy text, links, colors, or screenshots anywhere with ⌘C.",
    stepper_up: "↑",
    stepper_down: "↓",
};

const WINDOWS_METRICS: PlatformMetrics = PlatformMetrics {
    style: PlatformStyle::Windows,
    mono_font: "Cascadia Code",
    shell_radius: 12.0,
    card_radius: 8.0,
    row_radius: 6.0,
    control_radius: 6.0,
    header_height: 50.0,
    rail_width: 272.0,
    use_fluent_search_box: true,
    use_underline_tabs: true,
    paste_label: "Paste  Enter",
    plain_label: "Plain Text",
    shortcut_copy_hint: "Copy text, links, colors, or screenshots anywhere with Ctrl+C.",
    stepper_up: "⌃",
    stepper_down: "⌄",
};

/// Formats RGB value chip (e.g., `RGB 140, 240, 83`).
pub fn format_rgb_chip(c: ColorRgba) -> String {
    format!("RGB {}, {}, {}", c.r, c.g, c.b)
}

/// Formats CSS `rgb(...)` value suitable for copying.
pub fn format_rgb_css(c: ColorRgba) -> String {
    format!("rgb({}, {}, {})", c.r, c.g, c.b)
}

/// Formats HSL value chip (e.g., `HSL 98°, 84%, 63%`).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn format_hsl_chip(c: ColorRgba) -> String {
    let (h, s, l) = rgb_to_hsl(c);
    format!("HSL {}°, {}%, {}%", h.round() as u16, s.round() as u8, l.round() as u8)
}

/// Formats CSS `hsl(...)` value suitable for copying.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn format_hsl_css(c: ColorRgba) -> String {
    let (h, s, l) = rgb_to_hsl(c);
    format!("hsl({} {}% {}%)", h.round() as u16, s.round() as u8, l.round() as u8)
}

/// Formats OKLCH value chip (e.g., `OKLCH 0.87 0.21 135`) using Björn Ottosson's Oklab math.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn format_oklch_chip(c: ColorRgba) -> String {
    let (l, chroma, hue) = rgb_to_oklch(c);
    format!("OKLCH {l:.2} {chroma:.2} {}", hue.round() as u16)
}

/// Formats CSS `oklch(...)` value suitable for copying.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn format_oklch_css(c: ColorRgba) -> String {
    let (l, chroma, hue) = rgb_to_oklch(c);
    format!("oklch({l:.2} {chroma:.2} {})", hue.round() as u16)
}

fn rgb_to_hsl(color: ColorRgba) -> (f64, f64, f64) {
    let red = f64::from(color.r) / 255.0;
    let green = f64::from(color.g) / 255.0;
    let blue = f64::from(color.b) / 255.0;

    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let delta = max - min;
    let lightness = f64::midpoint(max, min);

    if delta < 1e-6 {
        return (0.0, 0.0, lightness * 100.0);
    }

    let sat = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let mut hue = if (max - red).abs() < 1e-6 {
        60.0 * (((green - blue) / delta) % 6.0)
    } else if (max - green).abs() < 1e-6 {
        60.0 * (((blue - red) / delta) + 2.0)
    } else {
        60.0 * (((red - green) / delta) + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    (
        hue,
        (sat * 100.0).clamp(0.0, 100.0),
        (lightness * 100.0).clamp(0.0, 100.0),
    )
}

fn srgb_channel_to_linear(channel: u8) -> f64 {
    let norm = f64::from(channel) / 255.0;
    if norm <= 0.04045 {
        norm / 12.92
    } else {
        ((norm + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_oklch(color: ColorRgba) -> (f64, f64, f64) {
    let red = srgb_channel_to_linear(color.r);
    let green = srgb_channel_to_linear(color.g);
    let blue = srgb_channel_to_linear(color.b);

    let lms_l = 0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue;
    let lms_m = 0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue;
    let lms_s = 0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue;

    let root_l = lms_l.cbrt();
    let root_m = lms_m.cbrt();
    let root_s = lms_s.cbrt();

    let ok_l = 0.210_454_255_3 * root_l + 0.793_617_785_0 * root_m - 0.004_072_046_8 * root_s;
    let ok_a = 1.977_998_495_1 * root_l - 2.428_592_205_0 * root_m + 0.450_593_709_9 * root_s;
    let ok_b = 0.025_904_037_1 * root_l + 0.782_771_766_2 * root_m - 0.808_675_766_0 * root_s;

    let chroma = ok_a.hypot(ok_b);
    let mut hue = ok_b.atan2(ok_a).to_degrees();
    if hue < 0.0 {
        hue += 360.0;
    }
    if chroma < 1e-4 {
        hue = 0.0;
    }
    (ok_l.clamp(0.0, 1.0), chroma.max(0.0), hue)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeTokenKind {
    Plain,
    Keyword,
    StringLit,
    TypeName,
    Number,
    Comment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeToken {
    pub kind: CodeTokenKind,
    pub text: String,
}

const CODE_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "class", "const", "continue", "def", "else", "enum", "export",
    "false", "fn", "for", "from", "function", "if", "impl", "import", "in", "interface", "let",
    "loop", "match", "mod", "mut", "null", "pub", "ref", "return", "self", "Self", "static",
    "struct", "trait", "true", "type", "unsafe", "use", "var", "where", "while", "SELECT", "FROM",
    "WHERE", "INSERT", "INTO", "UPDATE", "DELETE", "JOIN", "ORDER", "BY", "LIMIT",
];

/// Lightweight syntax highlighter for instant 120fps code previews.
pub fn tokenize_code_line(line: &str) -> Vec<CodeToken> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        // Line comments (`//` or `--` or leading `# `)
        if (chars[i] == '/' && chars.get(i + 1) == Some(&'/'))
            || (chars[i] == '-' && chars.get(i + 1) == Some(&'-'))
            || (chars[i] == '#' && chars.get(i + 1) == Some(&' '))
        {
            let rest: String = chars[i..].iter().collect();
            tokens.push(CodeToken {
                kind: CodeTokenKind::Comment,
                text: rest,
            });
            break;
        }

        // String literals (`"..."` or `'...'` or `` `...` ``)
        if matches!(chars[i], '"' | '\'' | '`') {
            let quote = chars[i];
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push(CodeToken {
                kind: CodeTokenKind::StringLit,
                text: chars[start..i].iter().collect(),
            });
            continue;
        }

        // Numbers
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            tokens.push(CodeToken {
                kind: CodeTokenKind::Number,
                text: chars[start..i].iter().collect(),
            });
            continue;
        }

        // Identifiers, keywords, and PascalCase types
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let kind = if CODE_KEYWORDS.contains(&word.as_str()) {
                CodeTokenKind::Keyword
            } else if word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && word.chars().any(|c| c.is_ascii_lowercase())
            {
                CodeTokenKind::TypeName
            } else {
                CodeTokenKind::Plain
            };
            tokens.push(CodeToken { kind, text: word });
            continue;
        }

        // Punctuation & whitespace chunked together for fewer DOM nodes
        let start = i;
        while i < chars.len()
            && !chars[i].is_ascii_alphanumeric()
            && chars[i] != '_'
            && !matches!(chars[i], '"' | '\'' | '`')
            && !(chars[i] == '/' && chars.get(i + 1) == Some(&'/'))
            && !(chars[i] == '-' && chars.get(i + 1) == Some(&'-'))
            && !(chars[i] == '#' && chars.get(i + 1) == Some(&' '))
        {
            i += 1;
        }
        tokens.push(CodeToken {
            kind: CodeTokenKind::Plain,
            text: chars[start..i].iter().collect(),
        });
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_platform_and_appearance_tokens() {
        let mac_dark = Theme::resolve(WindowAppearance::VibrantDark, PlatformStyle::MacOs);
        assert!((mac_dark.metrics.shell_radius - 16.0).abs() < f32::EPSILON);
        assert_eq!(mac_dark.palette.cta_bg, 0x9BF0_54FF);

        let mac_light = Theme::resolve(WindowAppearance::Light, PlatformStyle::MacOs);
        assert_eq!(mac_light.palette.cta_bg, 0x1417_1FFF);

        let win_dark = Theme::resolve(WindowAppearance::Dark, PlatformStyle::Windows);
        assert!((win_dark.metrics.shell_radius - 12.0).abs() < f32::EPSILON);
        assert!(win_dark.metrics.use_fluent_search_box);
        assert!(win_dark.metrics.use_underline_tabs);
    }

    #[test]
    fn converts_pasting_lime_to_accurate_rgb_hsl_and_oklch() {
        let lime = ColorRgba {
            r: 140,
            g: 240,
            b: 83,
            a: 255,
        };
        assert_eq!(format_rgb_chip(lime), "RGB 140, 240, 83");
        assert_eq!(format_hsl_chip(lime), "HSL 98°, 84%, 63%");
        assert_eq!(format_oklch_chip(lime), "OKLCH 0.86 0.21 136");
    }

    #[test]
    fn tokenizes_rust_code_line_with_keywords_types_and_strings() {
        let tokens = tokenize_code_line(r#"pub fn sync_deltas() -> Result<()> { "clipboard.v1" }"#);
        assert!(tokens
            .iter()
            .any(|t| t.kind == CodeTokenKind::Keyword && t.text == "pub"));
        assert!(tokens
            .iter()
            .any(|t| t.kind == CodeTokenKind::Keyword && t.text == "fn"));
        assert!(tokens
            .iter()
            .any(|t| t.kind == CodeTokenKind::TypeName && t.text == "Result"));
        assert!(tokens
            .iter()
            .any(|t| t.kind == CodeTokenKind::StringLit && t.text == r#""clipboard.v1""#));
    }
}

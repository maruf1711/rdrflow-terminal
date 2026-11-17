//! rdrflow brand tokens (brand book `tokens.json`): colours for both themes, the three brand
//! fonts, spacing and radii, and the egui style built from them.
//!
//! Rules taken from the brand book and applied everywhere in the terminal:
//! - `bg` + `text` carry the layout, the dark theme is the main one;
//! - `accent` is the one colour spot (the word "flow", the main number, the primary button);
//! - market direction is only ever `buy` (sky) / `sell` (amber) — never green / red;
//! - `gold` is for paid data (Pro), risk and "important" marks;
//! - no gradients; all market numbers are set in the mono font.

use egui::{Color32, FontFamily, FontId, Rounding, Stroke};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    /// Raised / hovered surface (derived: between `surface` and `line`).
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub buy: Color32,
    pub sell: Color32,
    pub gold: Color32,
    pub on_accent: Color32,
    /// Chart grid (derived: `line` at low strength on `bg`).
    pub grid: Color32,
}

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x0A, 0x0E, 0x13),
    surface: Color32::from_rgb(0x12, 0x18, 0x20),
    raised: Color32::from_rgb(0x1B, 0x23, 0x2E),
    line: Color32::from_rgb(0x2A, 0x34, 0x41),
    text: Color32::from_rgb(0xE8, 0xED, 0xF2),
    muted: Color32::from_rgb(0x8A, 0x97, 0xA6),
    accent: Color32::from_rgb(0x22, 0xC3, 0xE6),
    buy: Color32::from_rgb(0x22, 0xC3, 0xE6),
    sell: Color32::from_rgb(0xF2, 0x99, 0x4A),
    gold: Color32::from_rgb(0xF2, 0xC1, 0x4E),
    on_accent: Color32::from_rgb(0x0A, 0x0E, 0x13),
    grid: Color32::from_rgb(0x15, 0x1B, 0x23),
};

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xF4, 0xF6, 0xF8),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    raised: Color32::from_rgb(0xE9, 0xED, 0xF1),
    line: Color32::from_rgb(0xD5, 0xDC, 0xE3),
    text: Color32::from_rgb(0x0A, 0x0E, 0x13),
    muted: Color32::from_rgb(0x5B, 0x68, 0x78),
    accent: Color32::from_rgb(0x0B, 0x6E, 0x86),
    buy: Color32::from_rgb(0x0B, 0x6E, 0x86),
    sell: Color32::from_rgb(0xB5, 0x59, 0x1A),
    gold: Color32::from_rgb(0x8A, 0x65, 0x12),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    grid: Color32::from_rgb(0xE6, 0xEA, 0xEE),
};

static LIGHT_ON: AtomicBool = AtomicBool::new(false);

pub fn is_light() -> bool {
    LIGHT_ON.load(Ordering::Relaxed)
}

/// The active palette.
pub fn pal() -> &'static Palette {
    if is_light() {
        &LIGHT
    } else {
        &DARK
    }
}

// spacing (space-1 / 2 / 4 / 6) and radii (radius-sm / md / lg)
pub const S2: f32 = 8.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
pub const R_SM: f32 = 6.0;
pub const R_MD: f32 = 14.0;
pub const R_LG: f32 = 22.0;

/// Neutral series colours for indicator lines (never used for buy / sell meaning).
pub fn series_palette() -> [Color32; 8] {
    if is_light() {
        [
            Color32::from_rgb(0x0B, 0x6E, 0x86),
            Color32::from_rgb(0x8A, 0x65, 0x12),
            Color32::from_rgb(0x6B, 0x4F, 0xB8),
            Color32::from_rgb(0x2F, 0x5F, 0xC4),
            Color32::from_rgb(0xA8, 0x3F, 0x78),
            Color32::from_rgb(0x5B, 0x68, 0x78),
            Color32::from_rgb(0x0A, 0x0E, 0x13),
            Color32::from_rgb(0xB5, 0x59, 0x1A),
        ]
    } else {
        [
            Color32::from_rgb(0x22, 0xC3, 0xE6),
            Color32::from_rgb(0xF2, 0xC1, 0x4E),
            Color32::from_rgb(0xB3, 0x9D, 0xF5),
            Color32::from_rgb(0x7A, 0xA7, 0xF7),
            Color32::from_rgb(0xF0, 0x9A, 0xC4),
            Color32::from_rgb(0x8A, 0x97, 0xA6),
            Color32::from_rgb(0xE8, 0xED, 0xF2),
            Color32::from_rgb(0xF2, 0x99, 0x4A),
        ]
    }
}

pub fn alpha(c: Color32, a: u8) -> Color32 {
    // plain premultiply (egui's own conversion goes through linear light and comes out far
    // brighter for small alphas on a dark background)
    let m = |v: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(c.r()), m(c.g()), m(c.b()), a)
}

/// `c` laid over `base` at strength `t` (0..1), as one opaque colour (no translucency, so
/// overlapping shapes never darken each other).
pub fn mix(base: Color32, c: Color32, t: f32) -> Color32 {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(f(base.r(), c.r()), f(base.g(), c.g()), f(base.b(), c.b()))
}

// ---------------------------------------------------------------- fonts

const FAMILY_BOLD: &str = "inter-semibold";
const FAMILY_MONO_BOLD: &str = "mono-bold";
const FAMILY_DISPLAY: &str = "manrope";

/// Body text — Inter 400.
pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
/// Emphasised text — Inter 600.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_BOLD.into()))
}
/// Market numbers — JetBrains Mono 500.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
/// Main numbers — JetBrains Mono 700.
pub fn mono_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_MONO_BOLD.into()))
}
/// Headings and the word mark — Manrope 800.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_DISPLAY.into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let files: [(&str, &[u8]); 10] = [
        ("inter-400", include_bytes!("../assets/fonts/inter-latin-400.ttf")),
        ("inter-400-cyr", include_bytes!("../assets/fonts/inter-cyrillic-400.ttf")),
        ("inter-600", include_bytes!("../assets/fonts/inter-latin-600.ttf")),
        ("inter-600-cyr", include_bytes!("../assets/fonts/inter-cyrillic-600.ttf")),
        ("jbm-500", include_bytes!("../assets/fonts/jetbrains-mono-latin-500.ttf")),
        ("jbm-500-cyr", include_bytes!("../assets/fonts/jetbrains-mono-cyrillic-500.ttf")),
        ("jbm-700", include_bytes!("../assets/fonts/jetbrains-mono-latin-700.ttf")),
        ("jbm-700-cyr", include_bytes!("../assets/fonts/jetbrains-mono-cyrillic-700.ttf")),
        ("manrope-800", include_bytes!("../assets/fonts/manrope-latin-800.ttf")),
        ("manrope-800-cyr", include_bytes!("../assets/fonts/manrope-cyrillic-800.ttf")),
    ];
    for (name, bytes) in files {
        fonts.font_data.insert(name.to_owned(), egui::FontData::from_static(bytes));
    }
    // the bundled egui fonts stay as fall-backs for symbols the brand fonts lack
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fam = |names: &[&str]| -> Vec<String> { names.iter().map(|s| s.to_string()).chain(fallback.iter().cloned()).collect() };
    fonts.families.insert(FontFamily::Proportional, fam(&["inter-400", "inter-400-cyr"]));
    fonts.families.insert(FontFamily::Name(FAMILY_BOLD.into()), fam(&["inter-600", "inter-600-cyr"]));
    fonts.families.insert(FontFamily::Monospace, fam(&["jbm-500", "jbm-500-cyr"]));
    fonts.families.insert(FontFamily::Name(FAMILY_MONO_BOLD.into()), fam(&["jbm-700", "jbm-700-cyr"]));
    fonts.families.insert(FontFamily::Name(FAMILY_DISPLAY.into()), fam(&["manrope-800", "manrope-800-cyr", "inter-600"]));
    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------- egui style

pub fn install(ctx: &egui::Context, light: bool) {
    install_fonts(ctx);
    apply(ctx, light);
}

/// Switches the theme and rebuilds the egui visuals from the palette.
pub fn apply(ctx: &egui::Context, light: bool) {
    LIGHT_ON.store(light, Ordering::Relaxed);
    let p = pal();
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.surface;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.bg;
    v.faint_bg_color = p.raised;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_rounding = Rounding::same(R_MD);
    v.menu_rounding = Rounding::same(R_MD);
    v.window_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(if light { 40 } else { 110 }) };
    v.popup_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 14.0, spread: 0.0, color: Color32::from_black_alpha(if light { 30 } else { 90 }) };
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = mix(p.surface, p.accent, 0.28);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    let r = Rounding::same(R_SM);
    for (w, fill, line) in [
        (&mut v.widgets.inactive, p.raised, p.line),
        (&mut v.widgets.hovered, mix(p.raised, p.text, 0.08), p.muted),
        (&mut v.widgets.active, mix(p.raised, p.accent, 0.25), p.accent),
        (&mut v.widgets.open, p.raised, p.accent),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, line);
        w.fg_stroke = Stroke::new(1.0, p.text);
        w.rounding = r;
        w.expansion = 0.0;
    }
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
    let mut style = (*ctx.style()).clone();
    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(S2, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.menu_margin = egui::Margin::same(S2);
    style.spacing.window_margin = egui::Margin::same(S4);
    style.spacing.scroll = egui::style::ScrollStyle::thin();
    // text on screen is read, not copied: no text cursor over every label
    style.interaction.selectable_labels = false;
    style.text_styles = [
        (egui::TextStyle::Heading, display(18.0)),
        (egui::TextStyle::Body, body(13.0)),
        (egui::TextStyle::Button, body(13.0)),
        (egui::TextStyle::Small, body(11.0)),
        (egui::TextStyle::Monospace, mono(12.5)),
    ]
    .into();
    // egui keeps one style per system theme: pin the theme and set both, so the brand palette
    // is used whatever the operating system prefers
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|st| *st = style.clone());
}

//! Graphit design tokens, egui style and ANSI palette.
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};

/// Named colour tokens of the Graphit theme.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub bg: Color32,
    pub chrome: Color32,
    pub side: Color32,
    pub term: Color32,
    pub ink: Color32,
    pub mute: Color32,
    pub edge: Color32,
    pub field: Color32,
    pub accent: Color32,
    pub prompt: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub info: Color32,
}

pub const GRAPHIT: Tokens = Tokens {
    bg: Color32::from_rgb(0x14, 0x16, 0x1b),
    chrome: Color32::from_rgb(0x11, 0x13, 0x17),
    side: Color32::from_rgb(0x16, 0x18, 0x1e),
    term: Color32::from_rgb(0x0e, 0x10, 0x14),
    ink: Color32::from_rgb(0xe6, 0xe8, 0xec),
    mute: Color32::from_rgb(0x8b, 0x91, 0x9c),
    edge: Color32::from_rgb(0x24, 0x27, 0x2e),
    field: Color32::from_rgb(0x1c, 0x1f, 0x26),
    accent: Color32::from_rgb(0x22, 0xc3, 0xa6),
    prompt: Color32::from_rgb(0x2e, 0xe6, 0xc4),
    ok: Color32::from_rgb(0x3d, 0xdc, 0x84),
    warn: Color32::from_rgb(0xf5, 0xc2, 0x6b),
    info: Color32::from_rgb(0x6c, 0xb6, 0xff),
};

/// Text colour on top of an `accent` fill.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x06, 0x23, 0x1e);
/// Colour for errors and the "disconnected" state.
/// Dashed outline of the drop zone (mockup `edge2`).
pub const EDGE2: Color32 = Color32::from_rgb(0x34, 0x38, 0x43);
/// File icon fill (mockup `fileic`).
pub const FILE_ICON: Color32 = Color32::from_rgb(0x4a, 0x50, 0x5c);
/// Every other file row (mockup `zebra`, white at 2 %).
pub const ZEBRA: Color32 = Color32::from_rgba_premultiplied(5, 5, 5, 5);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);

pub const UI_FONT: &str = "inter";
pub const UI_FONT_BOLD: &str = "inter-semibold";
pub const MONO_FONT: &str = "jbmono";

/// The 16 ANSI colours, tuned for the `term` background.
pub fn ansi_palette() -> [Color32; 16] {
    let c = Color32::from_rgb;
    [
        c(0x2a, 0x2e, 0x36), // black
        c(0xff, 0x6b, 0x6b), // red
        c(0x3d, 0xdc, 0x84), // green
        c(0xf5, 0xc2, 0x6b), // yellow
        c(0x6c, 0xb6, 0xff), // blue
        c(0xd2, 0x91, 0xe4), // magenta
        c(0x2e, 0xe6, 0xc4), // cyan
        c(0xd5, 0xd9, 0xe0), // white
        c(0x5d, 0x63, 0x70), // bright black
        c(0xff, 0x8f, 0x8f), // bright red
        c(0x6e, 0xe8, 0xa5), // bright green
        c(0xff, 0xd6, 0x8f), // bright yellow
        c(0x95, 0xcb, 0xff), // bright blue
        c(0xe2, 0xb0, 0xef), // bright magenta
        c(0x7d, 0xf2, 0xda), // bright cyan
        c(0xf4, 0xf6, 0xf8), // bright white
    ]
}

/// Font definitions with the embedded Inter and JetBrains Mono faces.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        &mut f,
        UI_FONT,
        include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    );
    add(
        &mut f,
        UI_FONT_BOLD,
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    );
    add(
        &mut f,
        MONO_FONT,
        include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    );
    f.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, UI_FONT.to_owned());
    f.families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, MONO_FONT.to_owned());
    let fallback = f.families[&FontFamily::Proportional].clone();
    let mut bold = vec![UI_FONT_BOLD.to_owned()];
    bold.extend(fallback.iter().skip(1).cloned());
    f.families
        .insert(FontFamily::Name(UI_FONT_BOLD.into()), bold);
    let mut mono = f.families[&FontFamily::Monospace].clone();
    mono.retain(|n| n != UI_FONT);
    f.families.insert(FontFamily::Name(MONO_FONT.into()), mono);
    f
}

/// Install fonts and the Graphit dark style.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // Terminal output can contain any character: draw a box instead of failing.
    if !cfg!(test) {
        ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    }
    ctx.set_theme(egui::Theme::Dark);
    let t = GRAPHIT;
    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(t.ink);
    v.panel_fill = t.side;
    v.window_fill = t.bg;
    v.extreme_bg_color = t.term;
    v.faint_bg_color = t.field;
    v.text_edit_bg_color = Some(t.field);
    v.hyperlink_color = t.info;
    v.warn_fg_color = t.warn;
    v.error_fg_color = DANGER;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_stroke = Stroke::new(1.0, t.edge);
    v.selection.bg_fill = t.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, t.prompt);
    let r = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.bg;
    w.noninteractive.weak_bg_fill = t.bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.edge);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.mute);
    w.noninteractive.corner_radius = r;
    for (wv, fill) in [
        (&mut w.inactive, t.field),
        (&mut w.hovered, Color32::from_rgb(0x25, 0x29, 0x31)),
        (&mut w.active, Color32::from_rgb(0x2c, 0x31, 0x3a)),
        (&mut w.open, t.field),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::NONE;
        wv.fg_stroke = Stroke::new(1.0, t.ink);
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }
    w.hovered.bg_stroke = Stroke::new(1.0, t.edge);
    w.active.bg_stroke = Stroke::new(1.0, t.accent);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Color32 {
        Color32::from_hex(s).unwrap()
    }

    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn tokens_match_spec() {
        let t = &GRAPHIT;
        assert_eq!(t.bg, hex("#14161b"));
        assert_eq!(t.chrome, hex("#111317"));
        assert_eq!(t.side, hex("#16181e"));
        assert_eq!(t.term, hex("#0e1014"));
        assert_eq!(t.ink, hex("#e6e8ec"));
        assert_eq!(t.mute, hex("#8b919c"));
        assert_eq!(t.edge, hex("#24272e"));
        assert_eq!(t.field, hex("#1c1f26"));
        assert_eq!(t.accent, hex("#22c3a6"));
        assert_eq!(t.prompt, hex("#2ee6c4"));
        assert_eq!(t.ok, hex("#3ddc84"));
        assert_eq!(t.warn, hex("#f5c26b"));
        assert_eq!(t.info, hex("#6cb6ff"));
    }

    #[test]
    fn ansi_palette_is_readable() {
        let p = ansi_palette();
        for i in (1..=7).chain(9..=15) {
            let c = contrast(p[i], GRAPHIT.term);
            assert!(c >= 4.5, "ansi {i} contrast {c}");
        }
    }

    #[test]
    fn ansi_black_is_dark_white_is_light() {
        let p = ansi_palette();
        assert!(lum(p[0]) < 0.1);
        assert!(lum(p[15]) > 0.8);
    }
}

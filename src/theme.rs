//! Look and feel of the browser chrome: palette, fonts and widget styling.
//!
//! One dark theme for now (light comes with the preferences work). Colours
//! are deliberately few: a frame colour behind the tabs, a surface colour
//! for the toolbar, active tab and DevTools, and a field colour for inputs.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, vec2};

/// Behind the tab strip (and the macOS traffic lights).
pub const FRAME: Color32 = Color32::from_rgb(0x17, 0x18, 0x1b);
/// Toolbar, active tab, DevTools.
pub const SURFACE: Color32 = Color32::from_rgb(0x24, 0x26, 0x2b);
/// Raised elements on a surface: cards, hovered tabs.
pub const RAISED: Color32 = Color32::from_rgb(0x2e, 0x31, 0x37);
/// Text inputs (address bar).
pub const FIELD: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x1f);
pub const BORDER: Color32 = Color32::from_rgb(0x34, 0x37, 0x3e);

pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe9, 0xec);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9b, 0x9f, 0xa8);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6c, 0x70, 0x79);

pub const ACCENT: Color32 = Color32::from_rgb(0x7a, 0xa2, 0xf7);
pub const GOOD: Color32 = Color32::from_rgb(0x7d, 0xcf, 0x8f);
pub const WARN: Color32 = Color32::from_rgb(0xe8, 0xb9, 0x5c);
pub const BAD: Color32 = Color32::from_rgb(0xf0, 0x74, 0x78);
pub const ORANGE: Color32 = Color32::from_rgb(0xe6, 0x92, 0x4a);

/// Font family for medium-weight UI text (active tab, headings, numbers).
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn font_medium(size: f32) -> FontId {
    FontId::new(size, medium())
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, font(11.0)),
            (TextStyle::Body, font(13.0)),
            (TextStyle::Button, font(13.0)),
            (TextStyle::Heading, font_medium(15.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();

        let s = &mut style.spacing;
        s.item_spacing = vec2(8.0, 6.0);
        s.button_padding = vec2(10.0, 4.0);
        s.interact_size.y = 24.0;
        s.window_margin = egui::Margin::same(10);
        s.menu_margin = egui::Margin::same(6);
        s.scroll.bar_width = 6.0;
        s.scroll.floating = true;

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.text_cursor.blink = false;
        v.panel_fill = SURFACE;
        v.window_fill = RAISED;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = Color32::from_rgb(0x28, 0x2a, 0x30);
        v.override_text_color = None;
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN;
        v.error_fg_color = BAD;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        v.popup_shadow = v.window_shadow;

        let radius = CornerRadius::same(6);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = SURFACE;
        w.noninteractive.weak_bg_fill = SURFACE;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MUTED);
        w.noninteractive.corner_radius = radius;

        w.inactive.bg_fill = RAISED;
        w.inactive.weak_bg_fill = RAISED;
        w.inactive.bg_stroke = Stroke::NONE;
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        w.inactive.corner_radius = radius;

        w.hovered.bg_fill = Color32::from_rgb(0x38, 0x3b, 0x43);
        w.hovered.weak_bg_fill = Color32::from_rgb(0x38, 0x3b, 0x43);
        w.hovered.bg_stroke = Stroke::NONE;
        w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
        w.hovered.corner_radius = radius;
        w.hovered.expansion = 0.0;

        w.active.bg_fill = Color32::from_rgb(0x42, 0x46, 0x4f);
        w.active.weak_bg_fill = Color32::from_rgb(0x42, 0x46, 0x4f);
        w.active.bg_stroke = Stroke::NONE;
        w.active.fg_stroke = Stroke::new(1.5, TEXT);
        w.active.corner_radius = radius;
        w.active.expansion = 0.0;

        w.open = w.active;
    });
}

/// SF Pro (the macOS system font) when available, at regular and medium
/// weights, with egui's bundled fonts behind it for missing glyphs.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallbacks_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallbacks_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();

    let load = |path: &str| std::fs::read(path).ok();
    let mut regular = vec![];
    let mut medium_list = vec![];
    let mut mono = vec![];

    if let Some(bytes) = load("/System/Library/Fonts/SFNS.ttf") {
        let blob: egui::epaint::text::Blob = Arc::new(bytes);
        for (name, weight, list) in [("sf-regular", 400.0, &mut regular), ("sf-medium", 560.0, &mut medium_list)] {
            let mut data = FontData::from_blob(blob.clone(), 0);
            data.tweak.coords = egui::epaint::text::VariationCoords::new([("wght", weight)]);
            fonts.font_data.insert(name.into(), Arc::new(data));
            list.push(name.to_owned());
        }
    }
    if let Some(bytes) = load("/System/Library/Fonts/SFNSMono.ttf") {
        let mut data = FontData::from_owned(bytes);
        data.tweak.coords = egui::epaint::text::VariationCoords::new([("wght", 400.0)]);
        fonts.font_data.insert("sf-mono".into(), Arc::new(data));
        mono.push("sf-mono".to_owned());
    }

    let with = |mut first: Vec<String>, rest: &[String]| {
        first.extend(rest.iter().cloned());
        first
    };
    fonts.families.insert(FontFamily::Proportional, with(regular, &fallbacks_prop));
    fonts.families.insert(medium(), with(medium_list, &fallbacks_prop));
    fonts.families.insert(FontFamily::Monospace, with(mono, &fallbacks_mono));
    fonts
}

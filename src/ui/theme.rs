//! Colours, type and spacing. Sizes sit on a 4-point grid.
use super::icons;
use crate::config::Target;
use crate::params::Params;
use eframe::egui::*;
use std::sync::Arc;

pub const BACK: Color32 = Color32::from_rgb(14, 16, 20);
pub const RAIL: Color32 = Color32::from_rgb(10, 11, 14);
pub const PANEL: Color32 = Color32::from_rgb(21, 24, 30);
/// The part of the console that stays put.
pub const FIXED: Color32 = Color32::from_rgb(26, 30, 37);
pub const WELL: Color32 = Color32::from_rgb(9, 10, 13);
pub const RAISED: Color32 = Color32::from_rgb(35, 40, 49);
pub const HOVER: Color32 = Color32::from_rgb(46, 52, 63);
pub const PRESSED: Color32 = Color32::from_rgb(28, 32, 39);
pub const LINE: Color32 = Color32::from_rgb(37, 42, 51);
pub const EDGE: Color32 = Color32::from_rgb(62, 70, 84);
pub const TEXT: Color32 = Color32::from_rgb(233, 236, 241);
pub const DIM: Color32 = Color32::from_rgb(158, 167, 182);
pub const FAINT: Color32 = Color32::from_rgb(110, 119, 134);
pub const MASTER: Color32 = Color32::from_rgb(222, 224, 230);
pub const MIC_COLOR: Color32 = Color32::from_rgb(255, 111, 126);
/// Settings that don't belong to one channel, and the main button.
pub const ACCENT: Color32 = Color32::from_rgb(255, 164, 92);
pub const MUTE: Color32 = Color32::from_rgb(235, 66, 78);
pub const WARN: Color32 = Color32::from_rgb(245, 196, 81);
pub const LIVE: Color32 = Color32::from_rgb(82, 211, 145);

pub const GAP: f32 = 12.0;
pub const ROUND: f32 = 10.0;

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn plain(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn symbol(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn symbol_filled(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons filled".into()))
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Black or white, whichever reads better on a colour.
pub fn ink_on(c: Color32) -> Color32 {
    let light = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if light > 130.0 { Color32::from_rgb(16, 18, 22) } else { Color32::WHITE }
}

/// The icon and colour something has everywhere in the app.
pub fn look(t: Target, p: &Params) -> (&'static str, Color32) {
    match t {
        Target::Master => (icons::OUTPUT, MASTER),
        Target::Mic => (icons::MIC, MIC_COLOR),
        Target::Channel(id) => p.channel(id).map_or((icons::SOUND, DIM), |c| (icons::channel(&c.icon), rgb(c.color))),
    }
}

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 2] = [
        ("Barlow", include_bytes!("../../assets/Barlow-Medium.ttf")),
        ("Barlow Strong", include_bytes!("../../assets/Barlow-SemiBold.ttf")),
    ];
    for (name, data) in faces {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    // Keep egui's own fonts behind ours for symbols and other alphabets.
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, face) in [(FontFamily::Proportional, "Barlow"), (FontFamily::Name("strong".into()), "Barlow Strong")] {
        let list = std::iter::once(face.to_string()).chain(fallback.iter().cloned()).collect();
        fonts.families.insert(family, list);
    }
    use egui_phosphor::Variant;
    for (name, variant) in [("icons", Variant::Regular), ("icons filled", Variant::Fill)] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(variant.font_bytes())));
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        *v = Visuals::dark();
        v.panel_fill = BACK;
        v.window_fill = Color32::from_rgb(29, 33, 41);
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(10);
        v.popup_shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) };
        v.extreme_bg_color = WELL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = Color32::from_rgb(92, 70, 50);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.disabled_alpha = 0.45;
        let w = &mut v.widgets;
        for (state, fill) in [(&mut w.inactive, RAISED), (&mut w.hovered, HOVER), (&mut w.active, PRESSED), (&mut w.open, HOVER)] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(7);
            state.expansion = 0.0;
        }
        s.animation_time = 0.12;
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.scroll = style::ScrollStyle { floating: true, bar_width: 8.0, floating_width: 4.0, floating_allocated_width: 0.0, ..style::ScrollStyle::floating() };
        for (style, size) in [(TextStyle::Body, 14.5), (TextStyle::Button, 14.5), (TextStyle::Small, 13.0)] {
            s.text_styles.insert(style, plain(size));
        }
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.35;
    });
}

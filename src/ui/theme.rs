use crate::params::CHANNELS;
use eframe::egui::*;
use std::sync::Arc;

pub const BACK: Color32 = Color32::from_rgb(17, 19, 24);
pub const PANEL: Color32 = Color32::from_rgb(26, 29, 36);
pub const WELL: Color32 = Color32::from_rgb(12, 14, 18);
pub const RAISED: Color32 = Color32::from_rgb(38, 42, 52);
pub const LINE: Color32 = Color32::from_rgb(52, 57, 69);
pub const CAP: Color32 = Color32::from_rgb(58, 64, 78);
pub const CAP_EDGE: Color32 = Color32::from_rgb(84, 92, 110);
pub const TEXT: Color32 = Color32::from_rgb(234, 236, 240);
pub const DIM: Color32 = Color32::from_rgb(158, 165, 180);
pub const FAINT: Color32 = Color32::from_rgb(92, 99, 114);
pub const MASTER: Color32 = Color32::from_rgb(222, 218, 206);
pub const WARN: Color32 = Color32::from_rgb(247, 196, 84);

/// Game, Chat, Media, Aux, Mic.
pub const HUES: [Color32; CHANNELS + 1] = [
    Color32::from_rgb(247, 148, 62),
    Color32::from_rgb(77, 178, 247),
    Color32::from_rgb(214, 118, 224),
    Color32::from_rgb(150, 206, 84),
    Color32::from_rgb(245, 98, 104),
];

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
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
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        *v = Visuals::dark();
        v.panel_fill = BACK;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = WELL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = CAP;
        v.selection.stroke = Stroke::new(1.0, TEXT);
        let w = &mut v.widgets;
        for (state, fill) in [(&mut w.inactive, RAISED), (&mut w.hovered, CAP), (&mut w.active, CAP), (&mut w.open, CAP)] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(5);
            state.expansion = 0.0;
        }
        w.hovered.bg_stroke = Stroke::new(1.0, CAP_EDGE);
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        for (style, size) in [(TextStyle::Body, 15.0), (TextStyle::Button, 15.0), (TextStyle::Small, 13.0)] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
        s.interaction.selectable_labels = false;
    });
}

//! Colours, type, corners and spacing, all from the chosen look. Sizes sit on a
//! 4-point grid.
use super::icons;
use crate::config::Target;
use crate::looks::{self, Bars, EqLook, IconSet, Looks, Style};
use crate::params::Params;
use eframe::egui::*;
use std::cell::Cell;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub back: Color32,
    pub rail: Color32,
    pub panel: Color32,
    /// The part of the console that stays put.
    pub fixed: Color32,
    pub well: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub line: Color32,
    pub edge: Color32,
    /// Menus and messages.
    pub window: Color32,
    /// A meter without sound, and the unused part of a slider.
    pub lamp: Color32,
    pub track: Color32,
    /// The part of a fader you hold.
    pub cap: Color32,
    pub cap_hot: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub master: Color32,
    pub mic: Color32,
    /// Settings that don't belong to one channel, and the main button.
    pub accent: Color32,
    pub mute: Color32,
    pub warn: Color32,
    pub live: Color32,
    /// Around cards.
    pub card_edge: Color32,
    /// How strong shadows are.
    pub shadow: u8,
    /// Buttons and fields have an edge.
    pub outlined: bool,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const CHARCOAL: Palette = Palette {
    back: c(14, 16, 20),
    rail: c(10, 11, 14),
    panel: c(21, 24, 30),
    fixed: c(26, 30, 37),
    well: c(9, 10, 13),
    raised: c(35, 40, 49),
    hover: c(46, 52, 63),
    pressed: c(28, 32, 39),
    line: c(37, 42, 51),
    edge: c(62, 70, 84),
    window: c(29, 33, 41),
    lamp: c(33, 37, 45),
    track: c(44, 50, 61),
    cap: c(76, 84, 99),
    cap_hot: c(98, 107, 125),
    text: c(233, 236, 241),
    dim: c(158, 167, 182),
    faint: c(110, 119, 134),
    master: c(222, 224, 230),
    mic: c(255, 111, 126),
    accent: c(255, 164, 92),
    mute: c(235, 66, 78),
    warn: c(245, 196, 81),
    live: c(82, 211, 145),
    card_edge: c(37, 42, 51),
    shadow: 120,
    outlined: false,
};

const LIGHT: Palette = Palette {
    back: c(238, 240, 245),
    rail: c(226, 229, 236),
    panel: c(255, 255, 255),
    fixed: c(247, 248, 251),
    well: c(228, 232, 239),
    raised: c(229, 233, 240),
    hover: c(213, 219, 229),
    pressed: c(200, 207, 219),
    line: c(217, 222, 231),
    edge: c(158, 167, 183),
    window: c(255, 255, 255),
    lamp: c(218, 223, 232),
    track: c(203, 210, 221),
    cap: c(104, 114, 132),
    cap_hot: c(84, 94, 112),
    text: c(22, 26, 34),
    dim: c(76, 85, 100),
    faint: c(105, 114, 130),
    master: c(72, 80, 95),
    mic: c(208, 46, 70),
    accent: c(196, 86, 12),
    mute: c(204, 38, 52),
    warn: c(150, 98, 0),
    live: c(18, 126, 74),
    card_edge: c(217, 222, 231),
    shadow: 45,
    outlined: false,
};

/// Charcoal with every grey in another tone.
fn tinted(tint: [f32; 3], accent: Color32) -> Palette {
    let p = CHARCOAL;
    let shade = |c: Color32| {
        let v = c.g() as f32;
        let f = |t: f32| (v * t).round().min(255.0) as u8;
        Color32::from_rgb(f(tint[0]), f(tint[1]), f(tint[2]))
    };
    let soft = |c: Color32| c.lerp_to_gamma(shade(c), 0.22);
    Palette {
        back: shade(p.back),
        rail: shade(p.rail),
        panel: shade(p.panel),
        fixed: shade(p.fixed),
        well: shade(p.well),
        raised: shade(p.raised),
        hover: shade(p.hover),
        pressed: shade(p.pressed),
        line: shade(p.line),
        edge: shade(p.edge),
        window: shade(p.window),
        lamp: shade(p.lamp),
        track: shade(p.track),
        cap: shade(p.cap),
        cap_hot: shade(p.cap_hot),
        card_edge: shade(p.line),
        dim: soft(p.dim),
        faint: soft(p.faint),
        accent,
        ..p
    }
}

impl Palette {
    pub fn of(l: &Looks) -> Self {
        let mut p = match l.theme {
            looks::Theme::Charcoal => CHARCOAL,
            looks::Theme::Black => Palette {
                back: c(0, 0, 0),
                rail: c(0, 0, 0),
                panel: c(8, 9, 11),
                fixed: c(13, 14, 17),
                well: c(0, 0, 0),
                raised: c(26, 28, 33),
                hover: c(39, 42, 49),
                pressed: c(18, 20, 24),
                line: c(30, 33, 39),
                edge: c(60, 65, 76),
                window: c(17, 19, 23),
                lamp: c(24, 26, 31),
                card_edge: c(30, 33, 39),
                ..CHARCOAL
            },
            looks::Theme::Midnight => tinted([0.62, 0.9, 1.6], c(96, 172, 255)),
            looks::Theme::Forest => tinted([0.74, 1.08, 0.9], c(120, 214, 130)),
            looks::Theme::Plum => tinted([1.16, 0.84, 1.42], c(222, 140, 255)),
            looks::Theme::Light => LIGHT,
            looks::Theme::Sand => Palette {
                back: c(239, 230, 214),
                rail: c(228, 217, 198),
                panel: c(251, 246, 236),
                fixed: c(246, 239, 226),
                well: c(231, 221, 203),
                raised: c(234, 225, 208),
                hover: c(222, 210, 189),
                pressed: c(210, 196, 173),
                line: c(224, 213, 194),
                edge: c(172, 156, 130),
                window: c(253, 249, 241),
                lamp: c(226, 215, 196),
                track: c(212, 199, 177),
                cap: c(124, 108, 86),
                cap_hot: c(104, 89, 69),
                text: c(43, 34, 22),
                dim: c(98, 84, 63),
                faint: c(122, 106, 82),
                master: c(92, 79, 60),
                accent: c(168, 78, 30),
                card_edge: c(224, 213, 194),
                ..LIGHT
            },
            looks::Theme::Contrast => Palette {
                back: c(0, 0, 0),
                rail: c(0, 0, 0),
                panel: c(0, 0, 0),
                fixed: c(14, 14, 14),
                well: c(0, 0, 0),
                raised: c(38, 38, 38),
                hover: c(70, 70, 70),
                pressed: c(24, 24, 24),
                line: c(120, 120, 120),
                edge: c(190, 190, 190),
                window: c(10, 10, 10),
                lamp: c(48, 48, 48),
                track: c(92, 92, 92),
                cap: c(112, 112, 112),
                cap_hot: c(146, 146, 146),
                text: c(255, 255, 255),
                dim: c(224, 224, 224),
                faint: c(180, 180, 180),
                master: c(255, 255, 255),
                mic: c(255, 130, 145),
                accent: c(255, 221, 0),
                mute: c(255, 84, 96),
                warn: c(255, 214, 64),
                live: c(84, 255, 160),
                card_edge: c(150, 150, 150),
                outlined: true,
                ..CHARCOAL
            },
        };
        match l.style {
            Style::Studio => {}
            // One flat tone per panel.
            Style::Sharp => p.card_edge = if p.outlined { p.card_edge } else { p.panel },
            // Panels stand out by their tone alone.
            Style::Round => {
                if !p.outlined {
                    p.panel = p.panel.lerp_to_gamma(p.raised, if p.shadow > 100 { 0.25 } else { 0.0 });
                    p.card_edge = p.panel;
                }
            }
            // No tone at all, only lines.
            Style::Outline => {
                p.card_edge = p.edge;
                p.panel = p.back;
                p.fixed = p.back;
                p.rail = p.back;
                p.raised = p.back.lerp_to_gamma(p.raised, 0.35);
                p.outlined = true;
            }
        }
        if let Some(a) = l.accent {
            p.accent = readable(readable(Color32::from_rgb(a[0], a[1], a[2]), p.panel, 3.0), p.back, 3.0);
        }
        p
    }
}

thread_local! {
    static NOW: Cell<(Palette, Looks)> = Cell::new((CHARCOAL, Looks::default()));
    /// What egui's own controls were last dressed in.
    static WORN: Cell<Option<Looks>> = const { Cell::new(None) };
}

/// The colours in use.
pub fn pal() -> Palette {
    NOW.get().0
}

/// Chooses the look for everything drawn on this thread from now on.
pub fn set(l: &Looks) {
    if NOW.get().1 != *l {
        NOW.set((Palette::of(l), *l));
    }
}

fn looks_now() -> Looks {
    NOW.get().1
}

pub fn bars() -> Bars {
    looks_now().bars
}

pub fn eq_look() -> EqLook {
    looks_now().eq
}

/// A corner radius in the chosen style.
pub fn rd(r: f32) -> f32 {
    round_in(looks_now().style, r)
}

pub fn round_in(s: Style, r: f32) -> f32 {
    match s {
        Style::Studio => r,
        Style::Sharp => (r * 0.2).min(2.0),
        Style::Round => r * 1.8,
        Style::Outline => r * 0.6,
    }
}

/// The space between cards.
pub fn gap() -> f32 {
    match looks_now().style {
        Style::Studio | Style::Outline => 12.0,
        Style::Sharp => 6.0,
        Style::Round => 16.0,
    }
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn plain(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Signs that would turn into a solid block if they were filled.
fn is_sign(glyph: &str) -> bool {
    [icons::ADD, icons::CLOSE, icons::CHECK, icons::DOWN, icons::LEFT, icons::RIGHT, icons::MORE, icons::POWER, icons::UNDO].contains(&glyph)
}

/// The font that has this icon in the chosen set.
pub fn symbol(glyph: &str, size: f32) -> FontId {
    symbol_in(looks_now().icons, glyph, size)
}

pub fn symbol_in(set: IconSet, glyph: &str, size: f32) -> FontId {
    let face = match set {
        IconSet::Outline | IconSet::TwoTone => "icons",
        IconSet::Filled if is_sign(glyph) => "icons bold",
        IconSet::Filled => "icons filled",
        IconSet::Bold => "icons bold",
        IconSet::Fine => "icons fine",
    };
    FontId::new(size, FontFamily::Name(face.into()))
}

pub fn symbol_filled(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons filled".into()))
}

pub fn two_tone() -> bool {
    looks_now().icons == IconSet::TwoTone
}

/// Whether chosen things get a filled icon among outlined ones.
pub fn stands_out() -> bool {
    looks_now().icons == IconSet::Outline
}

fn luminance(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

/// From 1, the same, to 21, black on white.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colour itself, or as little lighter or darker as it takes to stand out.
pub fn readable(c: Color32, on: Color32, least: f32) -> Color32 {
    let to = if luminance(on) > 0.18 { Color32::BLACK } else { Color32::WHITE };
    (0..=20).map(|i| c.lerp_to_gamma(to, i as f32 / 20.0)).find(|c| contrast(*c, on) >= least).unwrap_or(to)
}

/// A channel's colour, adjusted to be seen in this theme.
pub fn rgb(c: [u8; 3]) -> Color32 {
    let p = pal();
    let c = Color32::from_rgb(c[0], c[1], c[2]);
    readable(readable(c, p.panel, 3.0), p.back, 3.0)
}

/// Black or white, whichever reads better on a colour.
pub fn ink_on(c: Color32) -> Color32 {
    const DARK: Color32 = Color32::from_rgb(16, 18, 22);
    if contrast(DARK, c) >= contrast(Color32::WHITE, c) * 0.8 { DARK } else { Color32::WHITE }
}

/// For the volume display, which Windows draws.
#[cfg(windows)]
pub fn shades() -> crate::win::osd::Shades {
    let p = pal();
    let f = |c: Color32| [c.r(), c.g(), c.b()];
    let font = match looks_now().icons {
        IconSet::Bold => "Phosphor-Bold",
        IconSet::Fine => "Phosphor-Light",
        _ => "Phosphor-Fill",
    };
    crate::win::osd::Shades { back: f(p.panel), text: f(p.text), faint: f(p.faint), track: f(p.track), font }
}

/// The icon and colour something has everywhere in the app.
pub fn look(t: Target, p: &Params) -> (&'static str, Color32) {
    match t {
        Target::Master => marked(&p.master_mark, icons::OUTPUT, pal().master),
        Target::Mic => marked(&p.mic_mark, icons::MIC, pal().mic),
        Target::Voice(id) => p.voice(id).map_or((icons::MIC, pal().dim), |v| (icons::channel(&v.icon), rgb(v.color))),
        Target::Channel(id) => p.channel(id).map_or((icons::SOUND, pal().dim), |c| (icons::channel(&c.icon), rgb(c.color))),
    }
}

fn marked(m: &crate::params::Mark, glyph: &'static str, color: Color32) -> (&'static str, Color32) {
    (m.icon.as_deref().map_or(glyph, icons::channel), m.color.map_or(color, rgb))
}

pub fn fonts(ctx: &Context) {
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
    for (name, variant) in [("icons", Variant::Regular), ("icons filled", Variant::Fill), ("icons bold", Variant::Bold), ("icons fine", Variant::Light)] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(variant.font_bytes())));
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    WORN.set(None);
}

/// Dresses egui's own controls in the chosen look, if it has changed.
pub fn wear(ctx: &Context, l: &Looks) {
    set(l);
    if WORN.get() == Some(*l) {
        return;
    }
    WORN.set(Some(*l));
    let p = pal();
    let dark = p.shadow > 100;
    ctx.set_theme(eframe::egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        *v = if dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = p.back;
        v.window_fill = p.window;
        v.window_stroke = Stroke::new(1.0, p.edge);
        v.window_corner_radius = CornerRadius::same(rd(10.0) as u8);
        v.menu_corner_radius = CornerRadius::same(rd(10.0) as u8);
        v.popup_shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(p.shadow) };
        v.extreme_bg_color = p.well;
        v.override_text_color = Some(p.text);
        v.selection.bg_fill = p.accent.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.disabled_alpha = 0.45;
        let w = &mut v.widgets;
        for (state, fill) in [(&mut w.inactive, p.raised), (&mut w.hovered, p.hover), (&mut w.active, p.pressed), (&mut w.open, p.hover)] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(rd(7.0) as u8);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_look_can_be_read() {
        for theme in looks::Theme::ALL {
            for style in Style::ALL {
                for accent in [None, Some([0, 0, 0]), Some([255, 255, 255]), Some([40, 60, 255])] {
                    let l = Looks { theme: *theme, style: *style, accent, ..Default::default() };
                    set(&l);
                    let p = pal();
                    let at = |c: Color32, on: Color32, least: f32, what: &str| {
                        assert!(contrast(c, on) >= least, "{theme:?} {style:?} {what}: {:.2}", contrast(c, on));
                    };
                    for on in [p.panel, p.back, p.rail, p.fixed, p.raised, p.window] {
                        at(p.text, on, 7.0, "text");
                        at(p.dim, on, 4.5, "dim");
                    }
                    for on in [p.panel, p.back] {
                        at(p.faint, on, 3.5, "faint");
                        for (c, what) in [(p.accent, "accent"), (p.warn, "warn"), (p.live, "live"), (p.mute, "mute"), (p.mic, "mic"), (p.master, "master")] {
                            at(c, on, 3.0, what);
                        }
                        for color in crate::params::COLORS {
                            at(rgb(color), on, 2.95, "channel");
                        }
                    }
                    at(ink_on(p.accent), p.accent, 3.5, "main button");
                }
            }
        }
    }

    /// The set of icons, the same code points in every font that is used.
    #[test]
    fn every_icon_set_has_every_icon() {
        let ctx = Context::default();
        fonts(&ctx);
        let _ = ctx.run_ui(RawInput::default(), |ui| {
            for set in IconSet::ALL {
                for glyph in icons::all() {
                    let font = symbol_in(*set, glyph, 20.0);
                    let c = glyph.chars().next().unwrap();
                    assert!(ui.fonts_mut(|f| f.has_glyph(&font, c)), "{set:?} {:x}", c as u32);
                }
            }
        });
    }
}

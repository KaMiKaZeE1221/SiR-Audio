//! The Appearance page. Every choice shows what it looks like, and applies at once.
use super::*;
use crate::looks::{Bars, EqLook, IconSet, Looks, Style, Theme as Colours};

/// A choice with a picture above its name. True when clicked.
fn tile(ui: &mut Ui, size: Vec2, chosen: bool, label: &str, picture: impl FnOnce(&mut Ui, Rect)) -> bool {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, label));
    ui.painter().rect_filled(rect, rd(8.0), surface(ui, &r, pal().well));
    let edge = if chosen { Stroke::new(2.0, pal().accent) } else { Stroke::new(1.0, pal().line) };
    ui.painter().rect_stroke(rect, rd(8.0), edge, StrokeKind::Inside);
    let foot = Rect::from_min_max(pos2(rect.left() + 8.0, rect.bottom() - 28.0), rect.max - vec2(8.0, 4.0));
    line(ui.painter(), foot, Align::Center, label, if chosen { strong(13.5) } else { plain(13.5) }, if chosen { pal().text } else { pal().dim });
    let inside = Rect::from_min_max(rect.min + vec2(10.0, 10.0), pos2(rect.right() - 10.0, foot.top() - 2.0));
    picture(ui, inside);
    ring(ui, &r, 8.0);
    r.clicked()
}

/// Tiles next to each other, as many as fit, all equally wide.
fn tiles<T: Copy + PartialEq>(ui: &mut Ui, all: &[T], now: &mut T, height: f32, least: f32, label: impl Fn(T) -> &'static str, picture: impl Fn(&mut Ui, Rect, T)) {
    const SPACE: f32 = 8.0;
    let full = ui.available_width();
    let fit = (((full + SPACE) / (least + SPACE)) as usize).clamp(1, all.len());
    // No lonely tile on the last line.
    let across = (1..=fit).rev().find(|n| all.len().is_multiple_of(*n) || all.len() % n > n / 2).unwrap_or(1);
    let size = vec2(((full - SPACE * (across - 1) as f32) / across as f32).floor(), height);
    ui.spacing_mut().item_spacing = Vec2::splat(SPACE);
    for row in all.chunks(across) {
        ui.horizontal(|ui| {
            for v in row {
                if tile(ui, size, *now == *v, label(*v), |ui, r| picture(ui, r, *v)) {
                    *now = *v;
                }
            }
        });
    }
}

/// A tiny mixer in the colours of a theme.
fn theme_picture(p: &Painter, r: Rect, look: &Looks) {
    let c = Palette::of(look);
    p.rect(r, rd(6.0), c.back, Stroke::new(1.0, c.edge), StrokeKind::Inside);
    let rail = Rect::from_min_max(r.min + Vec2::splat(1.0), pos2(r.left() + r.width() * 0.2, r.bottom() - 1.0));
    p.rect_filled(rail, rd(5.0), c.rail);
    for i in 0..3 {
        let y = rail.top() + 9.0 + i as f32 * 8.0;
        let ink = if i == 0 { c.accent } else { c.faint };
        p.hline(Rangef::new(rail.left() + 4.0, rail.right() - 4.0), y, Stroke::new(2.0, ink));
    }
    let panel = Rect::from_min_max(pos2(rail.right() + 5.0, r.top() + 6.0), r.max - vec2(6.0, 6.0));
    p.rect(panel, rd(4.0), c.panel, Stroke::new(1.0, c.card_edge), StrokeKind::Inside);
    p.hline(Rangef::new(panel.left() + 7.0, panel.left() + panel.width() * 0.5), panel.top() + 8.0, Stroke::new(2.0, c.text));
    p.hline(Rangef::new(panel.left() + 7.0, panel.left() + panel.width() * 0.7), panel.top() + 13.0, Stroke::new(1.0, c.dim));
    let w = (panel.width() - 14.0) / 4.0;
    for (i, level) in [0.8, 0.55, 0.7, 0.4].into_iter().enumerate() {
        let x = panel.left() + 7.0 + w * (i as f32 + 0.5);
        let (top, foot) = (panel.top() + 20.0, panel.bottom() - 6.0);
        let shade = COLORS[i];
        let shade = readable(Color32::from_rgb(shade[0], shade[1], shade[2]), c.panel, 3.0);
        p.vline(x, Rangef::new(top, foot), Stroke::new(4.0, c.lamp));
        p.vline(x, Rangef::new(foot - (foot - top) * level, foot), Stroke::new(4.0, shade));
    }
}

fn style_picture(p: &Painter, r: Rect, look: Looks, style: Style) {
    let c = Palette::of(&Looks { style, ..look });
    let round = |v| round_in(style, v);
    p.rect_filled(r, round(6.0), c.back);
    let space = match style {
        Style::Sharp => 3.0,
        Style::Round => 8.0,
        _ => 6.0,
    };
    let w = (r.width() - space) / 2.0;
    for i in 0..2 {
        let card = Rect::from_min_size(r.min + vec2(i as f32 * (w + space), 0.0), vec2(w, r.height()));
        p.rect(card, round(8.0), c.panel, Stroke::new(1.0, c.card_edge), StrokeKind::Inside);
        let mark = Rect::from_min_size(card.min + vec2(8.0, 8.0), Vec2::splat(12.0));
        p.rect_filled(mark, round(4.0), c.accent.gamma_multiply(0.6));
        p.hline(Rangef::new(mark.right() + 6.0, card.right() - 10.0), mark.center().y, Stroke::new(2.0, c.dim));
        let key = Rect::from_min_max(pos2(card.left() + 8.0, card.bottom() - 22.0), card.max - vec2(8.0, 8.0));
        p.rect_filled(key, round(6.0), if i == 0 { c.accent } else { c.raised });
        if i == 1 && c.outlined {
            p.rect_stroke(key, round(6.0), Stroke::new(1.0, c.edge), StrokeKind::Inside);
        }
    }
}

fn icon_picture(p: &Painter, r: Rect, set: IconSet) {
    let show = [icons::MIC, icons::OUTPUT, icons::channel("game"), icons::SETTINGS];
    let size = (r.width() / 4.0 - 6.0).min(24.0);
    for (i, glyph) in show.into_iter().enumerate() {
        let at = pos2(r.left() + r.width() * (i as f32 + 0.5) / 4.0, r.center().y);
        if set == IconSet::TwoTone {
            p.text(at, Align2::CENTER_CENTER, glyph, symbol_filled(size), pal().text.gamma_multiply(0.3));
        }
        p.text(at, Align2::CENTER_CENTER, glyph, symbol_in(set, glyph, size), pal().text);
    }
}

impl App {
    pub(super) fn appearance(&mut self, ui: &mut Ui, c: &mut Config) {
        let l = &mut c.looks;
        let was = *l;
        card(ui, |ui| {
            heading(ui, icons::LOOKS, "Theme", "Channel colours stay yours; where needed they get a little darker or lighter so you can see them.", pal().accent, |_| {});
            let look = *l;
            tiles(ui, Colours::ALL, &mut l.theme, 104.0, 150.0, Colours::label, |ui, r, theme| {
                theme_picture(ui.painter(), r, &Looks { theme, accent: None, ..look });
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("Accent colour").color(pal().dim));
                ui.add_space(4.0);
                let own = Palette::of(&Looks { accent: None, ..*l }).accent;
                let choices = std::iter::once((None, own, "The theme's own".to_string())).chain(COLORS.map(|c| (Some(c), rgb(c), format!("Accent colour {c:?}"))));
                for (value, shade, name) in choices {
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                    let on = l.accent == value;
                    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, &name));
                    ui.painter().circle_filled(rect.center(), if r.hovered() { 10.0 } else { 9.0 }, shade);
                    if value.is_none() {
                        icon(ui.painter(), rect.center(), icons::LOOKS, 12.0, ink_on(shade));
                    }
                    if on || r.has_focus() {
                        ui.painter().circle_stroke(rect.center(), 12.5, Stroke::new(2.0, pal().text));
                    }
                    if r.on_hover_text(if value.is_none() { "The theme's own" } else { "Use this colour" }).clicked() {
                        l.accent = value;
                    }
                }
                ui.add_space(6.0);
                let mut free = l.accent.unwrap_or([own.r(), own.g(), own.b()]);
                if ui.color_edit_button_srgb(&mut free).on_hover_text("Any other colour").changed() {
                    l.accent = Some(free);
                }
            });
        });
        card(ui, |ui| {
            heading(ui, icons::STYLE, "Style", "Corners, spacing and panels.", pal().accent, |_| {});
            let look = *l;
            tiles(ui, Style::ALL, &mut l.style, 96.0, 180.0, Style::label, |ui, r, style| style_picture(ui.painter(), r, look, style));
        });
        card(ui, |ui| {
            heading(ui, icons::ICONS, "Icons", "", pal().accent, |_| {});
            tiles(ui, IconSet::ALL, &mut l.icons, 76.0, 150.0, IconSet::label, |ui, r, set| icon_picture(ui.painter(), r, set));
        });
        // With sound playing they move for real, otherwise by themselves.
        let live = self.meter(Target::Master, &c.params);
        let time = ui.input(|i| i.time) as f32;
        card(ui, |ui| {
            heading(ui, icons::BARS, "Level bars", "Next to every fader. They show how loud something is right now.", pal().accent, |_| {});
            tiles(ui, Bars::ALL, &mut l.bars, 128.0, 110.0, Bars::label, |ui, r, bars| {
                for i in 0..3 {
                    let v = if live.level > 0.02 { live.level * [1.0, 0.8, 0.6][i] } else { 0.55 + 0.4 * (time * (1.1 + i as f32 * 0.4)).sin() };
                    let hold = if live.level > 0.02 { live.hold * [1.0, 0.8, 0.6][i] } else { 0.95 };
                    let bar = Rect::from_center_size(pos2(r.center().x + (i as f32 - 1.0) * 24.0, r.center().y), vec2(8.0, r.height() - 4.0));
                    level_bar(ui.painter(), bar, bars, Meter { level: v.clamp(0.0, 1.0), hold }, rgb(COLORS[i]));
                }
            });
        });
        card(ui, |ui| {
            heading(ui, icons::EQUALIZER, "Equalizer", "The graph on the page of a channel or the mic.", pal().accent, |_| {});
            tiles(ui, EqLook::ALL, &mut l.eq, 116.0, 150.0, EqLook::label, |ui, r, look| {
                let color = rgb(COLORS[1]);
                eq_view::sample(ui.painter(), r, look, color, time);
            });
        });
        ui.horizontal(|ui| {
            if ui.add_enabled_ui(was != Looks::default(), |ui| button(ui, icons::UNDO, "Back to the standard look", Look::Plain)).inner.clicked() {
                *l = Looks::default();
            }
        });
        self.popup_card(ui, c);
    }
}

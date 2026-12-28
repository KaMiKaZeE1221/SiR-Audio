use super::theme::*;
use crate::params::Fader;
use eframe::egui::*;

/// Smoothed meter reading: jumps up, falls slowly.
#[derive(Clone, Copy, Default)]
pub struct Meter {
    pub level: f32,
    pub hold: f32,
}

impl Meter {
    pub fn feed(&mut self, peak: f32, dt: f32) {
        // Square root of dB range -60..0 reads naturally next to a fader.
        let v = ((20.0 * peak.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
        self.level = v.max(self.level - dt * 1.4);
        self.hold = self.level.max(self.hold - dt * 0.25);
    }
}

/// Vertical fader whose track doubles as the level meter.
pub fn fader(ui: &mut Ui, f: &mut Fader, meter: Meter, color: Color32, height: f32, name: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(52.0, height), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(12.0, height - 26.0));
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
        let v = 1.0 - (p.y - track.top()) / track.height();
        f.level = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        r.mark_changed();
    }
    if r.double_clicked() {
        f.level = 1.0;
        r.mark_changed();
    }
    if r.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            f.level = (f.level + scroll * 0.0015).clamp(0.0, 1.0);
            r.mark_changed();
        }
    }
    if r.has_focus() {
        let step = ui.input(|i| i.key_pressed(Key::ArrowUp) as i32 - i.key_pressed(Key::ArrowDown) as i32);
        if step != 0 {
            f.level = (f.level + step as f32 * 0.02).clamp(0.0, 1.0);
            r.mark_changed();
        }
    }
    let level = f.level as f64;
    r.widget_info(|| WidgetInfo::slider(true, level, name));
    let p = ui.painter();
    p.rect_filled(track, 6.0, WELL);
    for i in 0..=4 {
        let y = track.bottom() - track.height() * i as f32 / 4.0;
        for side in [-1.0, 1.0] {
            let x = track.center().x + side * 14.0;
            p.hline(Rangef::new(x - 3.0, x + 3.0), y, Stroke::new(1.0, LINE));
        }
    }
    let y = track.bottom() - track.height() * f.level;
    let lit = if f.mute { FAINT } else { color };
    p.rect_filled(Rect::from_min_max(pos2(track.left(), y), track.max), 6.0, lit.gamma_multiply(0.22));
    if !f.mute && meter.level > 0.01 {
        let top = track.bottom() - track.height() * meter.level;
        p.rect_filled(Rect::from_min_max(pos2(track.left() + 3.0, top), track.max - vec2(3.0, 0.0)), 3.0, lit);
        let hold = track.bottom() - track.height() * meter.hold;
        p.hline(Rangef::new(track.left() + 2.0, track.right() - 2.0), hold, Stroke::new(1.5, lit));
    }
    let cap = Rect::from_center_size(pos2(track.center().x, y), vec2(38.0, 20.0));
    let grow = if r.hovered() || r.dragged() { 1.0 } else { 0.0 };
    p.rect_filled(cap.expand(grow), 5.0, CAP);
    p.rect_stroke(cap.expand(grow), 5.0, Stroke::new(1.0, if r.has_focus() { TEXT } else { CAP_EDGE }), StrokeKind::Inside);
    p.hline(Rangef::new(cap.left() + 8.0, cap.right() - 8.0), y, Stroke::new(2.0, lit));
    r.on_hover_text("Drag or scroll. Double-click for 100%.")
}

pub fn switch(ui: &mut Ui, on: &mut bool, color: Color32, name: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let value = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, value, name));
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let p = ui.painter();
    let bg = WELL.lerp_to_gamma(color, t);
    p.rect_filled(rect, 10.0, bg);
    let edge = if r.has_focus() { TEXT } else { LINE };
    p.rect_stroke(rect, 10.0, Stroke::new(1.0, edge), StrokeKind::Inside);
    let x = lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    p.circle_filled(pos2(x, rect.center().y), 7.0, DIM.lerp_to_gamma(BACK, t));
    r
}

/// Label, slider and value on one line.
pub fn slide(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, color: Color32, fmt: impl Fn(f32) -> String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(if ui.available_width() < 330.0 { 48.0 } else { 92.0 }, 22.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(14.0), DIM);
        let w = (ui.available_width() - 62.0).max(60.0);
        let (rect, mut r) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click_and_drag());
        let (lo, hi) = (*range.start(), *range.end());
        let track = Rect::from_center_size(rect.center(), vec2(w - 14.0, 4.0));
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
            let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let step = if hi - lo > 5.0 { 0.5 } else { 0.01 };
            *v = ((lo + (hi - lo) * t) / step).round() * step;
            r.mark_changed();
        }
        if r.double_clicked() && lo < 0.0 {
            *v = 0.0;
            r.mark_changed();
        }
        if r.has_focus() {
            let d = ui.input(|i| i.key_pressed(Key::ArrowRight) as i32 - i.key_pressed(Key::ArrowLeft) as i32);
            if d != 0 {
                *v = (*v + d as f32 * (hi - lo) / 50.0).clamp(lo, hi);
                r.mark_changed();
            }
        }
        let shown = *v as f64;
        r.widget_info(|| WidgetInfo::slider(true, shown, label));
        let x = |v: f32| track.left() + track.width() * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let enabled = ui.is_enabled();
        let c = if enabled { color } else { FAINT };
        let from = x(if lo < 0.0 && hi > 0.0 { 0.0 } else { lo });
        let p = ui.painter();
        p.rect_filled(track, 2.0, WELL);
        p.rect_filled(Rect::from_x_y_ranges(Rangef::new(from.min(x(*v)), from.max(x(*v))), track.y_range()), 2.0, c);
        let knob = if r.hovered() || r.dragged() || r.has_focus() { 7.5 } else { 6.5 };
        p.circle_filled(pos2(x(*v), track.center().y), knob, if enabled { TEXT } else { FAINT });
        changed = r.changed();
        let (t, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        ui.painter().text(t.right_center(), Align2::RIGHT_CENTER, fmt(*v), FontId::proportional(14.0), TEXT);
    });
    changed
}

pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn decibels(v: f32) -> String {
    if v.abs() < 0.05 { "0 dB".into() } else { format!("{v:+.1} dB") }
}

/// A row of mutually exclusive choices.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, options: &[(T, &str)], color: Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (value, label) in options {
            let on = *v == *value;
            let text = RichText::new(*label).color(if on { BACK } else { DIM });
            let b = Button::new(text).fill(if on { color } else { WELL }).corner_radius(5.0).min_size(vec2(64.0, 26.0));
            if ui.add(b).clicked() && !on {
                *v = *value;
                changed = true;
            }
        }
    });
    changed
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .corner_radius(8.0)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Card with a switch in its header; the body is greyed out while off.
pub fn feature(ui: &mut Ui, title: &str, hint: &str, on: &mut bool, color: Color32, body: impl FnOnce(&mut Ui)) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(strong(16.0)).color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| switch(ui, on, color, title));
        });
        ui.add(Label::new(RichText::new(hint).size(13.0).color(DIM)).wrap().halign(Align::Min));
        ui.add_space(4.0);
        ui.add_enabled_ui(*on, body);
    });
}

use super::icons;
use super::theme::*;
use crate::config::DeviceRef;
use crate::params::Fader;
use eframe::egui::*;

// ---- drawing ----

pub fn icon(p: &Painter, at: Pos2, glyph: &str, size: f32, color: Color32) {
    p.text(at, Align2::CENTER_CENTER, glyph, symbol(size), color);
}

/// One line of text, cut short with an ellipsis. True if it had to be cut.
pub fn line(p: &Painter, rect: Rect, align: Align, text: &str, font: FontId, color: Color32) -> bool {
    let mut job = text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let g = p.layout_job(job);
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - g.size().x / 2.0,
        Align::Max => rect.right() - g.size().x,
    };
    let cut = g.elided;
    p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, color);
    cut
}

/// The round coloured mark that stands for a channel.
pub fn badge(p: &Painter, at: Pos2, size: f32, glyph: &str, color: Color32) {
    p.circle(at, size / 2.0, color.gamma_multiply(0.16), Stroke::new(1.0, color.gamma_multiply(0.38)));
    p.text(at, Align2::CENTER_CENTER, glyph, symbol_filled(size * 0.54), color);
}

pub fn ring(ui: &Ui, r: &Response, round: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(1.0), round + 1.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
    }
}

/// Fill for something clickable, easing between its states.
pub fn surface(ui: &Ui, r: &Response, rest: Color32) -> Color32 {
    let t = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
    if r.is_pointer_button_down_on() { PRESSED } else { rest.lerp_to_gamma(HOVER, t) }
}

pub fn hairline(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
}

pub fn caption(ui: &mut Ui, text: &str) -> Response {
    ui.add(Label::new(RichText::new(text).size(13.0).color(DIM)).wrap().halign(Align::Min))
}

// ---- buttons ----

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The one main thing to do.
    Main,
    Plain,
    /// No background until pointed at.
    Quiet,
}

pub fn button(ui: &mut Ui, glyph: &str, label: &str, look: Look) -> Response {
    let g = ui.painter().layout_no_wrap(label.into(), strong(14.0), TEXT);
    let pad = if glyph.is_empty() { 0.0 } else { 24.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + pad + 24.0, 32.0), Sense::click());
    paint_button(ui, &r, rect, glyph, label, look);
    r
}

/// As wide as there is room for.
pub fn wide_button(ui: &mut Ui, glyph: &str, label: &str, look: Look, height: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    paint_button(ui, &r, rect, glyph, label, look);
    r
}

fn paint_button(ui: &Ui, r: &Response, rect: Rect, glyph: &str, label: &str, look: Look) {
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let t = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
    let down = r.is_pointer_button_down_on();
    let (fill, ink) = match look {
        Look::Main => (ACCENT.lerp_to_gamma(Color32::from_rgb(255, 188, 134), t), Color32::from_rgb(28, 18, 10)),
        Look::Plain => (RAISED.lerp_to_gamma(HOVER, t), TEXT),
        Look::Quiet => (HOVER.gamma_multiply(t), DIM.lerp_to_gamma(TEXT, t)),
    };
    let p = ui.painter();
    p.rect_filled(rect, 8.0, if down { fill.gamma_multiply(0.8) } else { fill });
    let g = p.layout_no_wrap(label.into(), strong(14.0), ink);
    let pad = if glyph.is_empty() { 0.0 } else { 24.0 };
    let left = rect.center().x - (g.size().x + pad) / 2.0;
    if !glyph.is_empty() {
        icon(p, pos2(left + 8.0, rect.center().y), glyph, 18.0, ink);
    }
    p.galley(pos2(left + pad, rect.center().y - g.size().y / 2.0), g, ink);
    ring(ui, r, 8.0);
}

/// Icon on its own; the tip says what it does.
pub fn icon_button(ui: &mut Ui, glyph: &str, tip: &str, size: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    icon_button_at(ui, rect, r, glyph, tip)
}

pub fn icon_button_at(ui: &Ui, rect: Rect, r: Response, glyph: &str, tip: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    let t = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
    ui.painter().rect_filled(rect, 7.0, HOVER.gamma_multiply(t));
    icon(ui.painter(), rect.center(), glyph, 18.0, DIM.lerp_to_gamma(TEXT, t));
    ring(ui, &r, 7.0);
    r.on_hover_text(tip)
}

/// A key on the console: lights up in a colour while on.
pub fn console_key(ui: &mut Ui, rect: Rect, id: Id, glyph: &str, on: Option<Color32>, tip: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on.is_some(), tip));
    let t = ui.ctx().animate_bool_responsive(id.with("on"), on.is_some());
    let rest = surface(ui, &r, RAISED);
    let color = on.unwrap_or(RAISED);
    ui.painter().rect_filled(rect, 7.0, rest.lerp_to_gamma(color, t));
    let ink = DIM.lerp_to_gamma(TEXT, if r.hovered() { 1.0 } else { 0.4 });
    icon(ui.painter(), rect.center(), glyph, 18.0, if on.is_some() { ink_on(color) } else { ink });
    ring(ui, &r, 7.0);
    r.on_hover_text(tip)
}

/// A row in a menu.
pub fn menu_row(ui: &mut Ui, glyph: &str, label: &str, chosen: bool) -> Response {
    let wide = ui.painter().layout_no_wrap(label.into(), plain(14.5), TEXT).size().x + 62.0;
    let (rect, r) = ui.allocate_exact_size(vec2(wide.max(ui.available_width()), 32.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, chosen, label));
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect, 6.0, HOVER);
    }
    icon(p, pos2(rect.left() + 17.0, rect.center().y), glyph, 17.0, if chosen { ACCENT } else { DIM });
    p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, plain(14.5), TEXT);
    if chosen {
        icon(p, pos2(rect.right() - 15.0, rect.center().y), icons::CHECK, 15.0, ACCENT);
    }
    r
}

/// Makes a menu just wide enough for its rows.
pub fn menu_fit<'a>(ui: &mut Ui, least: f32, labels: impl IntoIterator<Item = &'a str>) {
    let p = ui.painter();
    let widest = labels.into_iter().map(|l| p.layout_no_wrap(l.into(), plain(14.5), TEXT).size().x + 66.0).fold(least, f32::max);
    ui.set_width(widest.min(520.0));
    ui.spacing_mut().item_spacing.y = 2.0;
}

pub fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(strong(12.5)).color(DIM));
}

// ---- pickers ----

/// Looks like a field; click it for a list. `title` goes above the value when
/// there is room for two lines.
pub fn field(ui: &mut Ui, width: f32, glyph: &str, title: Option<&str>, value: &str, color: Color32) -> Response {
    let height = if title.is_some() { 44.0 } else { 34.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let said = title.map_or(value.to_string(), |t| format!("{t}: {value}"));
    r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &said));
    let p = ui.painter();
    p.rect_filled(rect, 8.0, surface(ui, &r, RAISED));
    let mid = rect.center().y;
    icon(p, pos2(rect.left() + 19.0, mid), glyph, 19.0, color);
    icon(p, pos2(rect.right() - 15.0, mid), icons::DOWN, 13.0, DIM);
    let text = Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(28.0, 0.0));
    let cut = match title {
        Some(t) => {
            line(p, Rect::from_min_max(text.min + vec2(0.0, 5.0), pos2(text.right(), mid)), Align::Min, t, plain(12.0), DIM);
            line(p, Rect::from_min_max(pos2(text.left(), mid - 1.0), text.max - vec2(0.0, 5.0)), Align::Min, value, strong(14.0), TEXT)
        }
        None => line(p, text, Align::Min, value, plain(14.0), TEXT),
    };
    ring(ui, &r, 8.0);
    if cut { r.on_hover_text(value) } else { r }
}

pub struct Pick<'a> {
    pub glyph: &'a str,
    pub title: Option<&'a str>,
    pub none: &'a str,
}

pub fn device_pick(ui: &mut Ui, width: f32, pick: Pick, chosen: &mut Option<DeviceRef>, list: &[DeviceRef]) {
    let gone = chosen.as_ref().is_some_and(|d| !list.is_empty() && !list.iter().any(|l| l.id == d.id));
    let text = match chosen {
        Some(d) if gone => format!("{} (unplugged)", d.name),
        Some(d) => d.name.clone(),
        None => pick.none.to_string(),
    };
    let color = if gone { WARN } else if chosen.is_some() { TEXT } else { FAINT };
    let r = field(ui, width, pick.glyph, pick.title, &text, color);
    Popup::menu(&r).show(|ui| {
        menu_fit(ui, width - 16.0, list.iter().map(|d| d.name.as_str()));
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for d in list {
                if menu_row(ui, pick.glyph, &d.name, chosen.as_ref().is_some_and(|c| c.id == d.id)).clicked() {
                    *chosen = Some(d.clone());
                }
            }
            // The mixer always needs an output, so that one has no "none".
            if pick.glyph != icons::OUTPUT && menu_row(ui, icons::LEFT_OUT, pick.none, chosen.is_none()).clicked() {
                *chosen = None;
            }
        });
    });
}

// ---- faders ----

/// Smoothed meter reading: jumps up, falls slowly. Both run from 0 to 1 on the
/// same scale as the faders.
#[derive(Clone, Copy, Default)]
pub struct Meter {
    pub level: f32,
    pub hold: f32,
}

impl Meter {
    pub fn feed(&mut self, peak: f32, dt: f32) {
        let v = peak.max(0.0).sqrt().min(1.0);
        self.level = v.max(self.level - dt * 1.3);
        self.hold = self.level.max(self.hold - dt * 0.22);
    }
}

/// Where a loudness in decibels sits on a fader.
pub fn height_of(db: f32) -> f32 {
    10f32.powf(db / 40.0)
}

/// Fader and level meter side by side, with a decibel scale if there's room.
pub fn fader(ui: &mut Ui, rect: Rect, id: Id, f: &mut Fader, meter: Meter, color: Color32, scale: bool, name: &str) -> Response {
    let mut r = ui.interact(rect, id, Sense::click_and_drag());
    // Wide strips get a bigger fader.
    let big = (rect.width() / 120.0).clamp(1.0, 1.5);
    let mid = rect.center().x + if scale { 6.0 } else { 0.0 };
    let (top, bottom) = (rect.top() + 12.0, rect.bottom() - 12.0);
    let y = |v: f32| bottom - (bottom - top) * v;
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
        f.level = (((bottom - p.y) / (bottom - top)).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        r.mark_changed();
    }
    if r.double_clicked() {
        f.level = 1.0;
        r.mark_changed();
    }
    if r.hovered() {
        // Taken away, so that the console doesn't scroll as well.
        let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
        if scroll != 0.0 {
            f.level = (f.level + scroll * 0.0015).clamp(0.0, 1.0);
            r.mark_changed();
        }
    }
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { vertical_arrows: true, ..Default::default() }));
        let step = ui.input(|i| i.num_presses(Key::ArrowUp) as i32 - i.num_presses(Key::ArrowDown) as i32);
        if step != 0 {
            f.level = (f.level + step as f32 * 0.02).clamp(0.0, 1.0);
            r.mark_changed();
        }
    }
    let level = f.level as f64;
    r.widget_info(|| WidgetInfo::slider(true, level, name));
    let p = ui.painter();

    let mut last = f32::NEG_INFINITY;
    for db in [0.0, -6.0, -12.0, -20.0, -30.0, -45.0f32] {
        let at = y(height_of(db));
        if at - last < 12.0 {
            continue;
        }
        last = at;
        p.hline(Rangef::new(mid - 17.0 * big, mid - 9.0 * big), at, Stroke::new(1.0, EDGE));
        if scale {
            let label = if db == 0.0 { "0".into() } else { format!("{:.0}", -db) };
            p.text(pos2(mid - 17.0 * big - 5.0, at), Align2::RIGHT_CENTER, label, plain(11.0), FAINT);
        }
    }
    let lit = if f.mute { FAINT } else { color };
    let slot = Rect::from_min_max(pos2(mid - 2.0 * big, top), pos2(mid + 2.0 * big, bottom));
    p.rect_filled(slot, 2.0, WELL);
    p.rect_filled(Rect::from_min_max(pos2(slot.left(), y(f.level)), slot.max), 2.0, lit.gamma_multiply(0.7));

    // Meter: a column of small lamps.
    let lamps = ((bottom - top) / 5.0).floor().max(1.0) as usize;
    let pitch = (bottom - top) / lamps as f32;
    let hold = (meter.hold * lamps as f32).ceil() as usize;
    for i in 0..lamps {
        let v = i as f32 / lamps as f32;
        let on = !f.mute && (v < meter.level && meter.level > 0.012 || (i + 1 == hold && meter.hold > 0.04));
        let hue = if v > height_of(-2.0) { MUTE } else if v > height_of(-8.0) { WARN } else { color };
        let foot = bottom - i as f32 * pitch;
        let lamp = Rect::from_min_max(pos2(mid + 14.0 * big, foot - pitch + 1.5), pos2(mid + 21.0 * big, foot));
        p.rect_filled(lamp, 1.0, if on { hue } else { Color32::from_rgb(33, 37, 45) });
    }

    let held = ui.ctx().animate_bool_responsive(id.with("held"), r.hovered() || r.dragged());
    let cap = Rect::from_center_size(pos2(mid, y(f.level)), vec2(30.0, 17.0) * big + vec2(3.0, 1.5) * held);
    p.rect_filled(cap.translate(vec2(0.0, 3.0)).expand(1.0), 6.0, Color32::from_black_alpha(110));
    p.rect_filled(cap, 5.0, Color32::from_rgb(76, 84, 99).lerp_to_gamma(Color32::from_rgb(98, 107, 125), held));
    p.rect_filled(Rect::from_min_max(cap.min + vec2(1.0, 1.0), pos2(cap.right() - 1.0, cap.center().y)), 4.0, Color32::from_white_alpha(16));
    p.hline(Rangef::new(cap.left() + 5.0, cap.right() - 5.0), cap.center().y, Stroke::new(2.0, if f.mute { DIM } else { color }));
    if r.has_focus() {
        p.rect_stroke(cap.expand(2.0), 7.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
    }
    let db = if f.level < 0.02 { "silent".into() } else { format!("{:.1} dB", 40.0 * f.level.log10() + 0.0) };
    r.on_hover_cursor(CursorIcon::ResizeVertical).on_hover_text(format!("{db}. Drag or scroll; double-click for 100%."))
}

// ---- settings ----

pub fn switch(ui: &mut Ui, on: &mut bool, color: Color32, name: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let (value, enabled) = (*on, ui.is_enabled());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, value, name));
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let color = if enabled { color } else { EDGE };
    let p = ui.painter();
    p.rect_filled(rect, 11.0, surface(ui, &r, RAISED).lerp_to_gamma(color, t));
    if t < 1.0 {
        p.rect_stroke(rect, 11.0, Stroke::new(1.0, EDGE.gamma_multiply(1.0 - t)), StrokeKind::Inside);
    }
    let x = lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    p.circle_filled(pos2(x, rect.center().y), 7.5, DIM.lerp_to_gamma(Color32::WHITE, t));
    ring(ui, &r, 11.0);
    r
}

/// A switch with its words beside it, all of it clickable.
pub fn switch_row(ui: &mut Ui, on: &mut bool, color: Color32, label: &str) -> bool {
    ui.horizontal(|ui| {
        let mut changed = switch(ui, on, color, label).changed();
        if ui.add(Label::new(RichText::new(label).size(14.0)).sense(Sense::click())).clicked() {
            *on = !*on;
            changed = true;
        }
        changed
    })
    .inner
}

/// Label, slider and value on one line.
pub fn slide(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, color: Color32, fmt: impl Fn(f32) -> String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let name = ui.painter().layout_no_wrap(label.into(), plain(14.0), DIM);
        let room = name.size().x.max(if ui.available_width() < 250.0 { 0.0 } else { 74.0 }) + 4.0;
        let (r, _) = ui.allocate_exact_size(vec2(room, 26.0), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.center().y - name.size().y / 2.0), name, DIM);
        let w = (ui.available_width() - 64.0).max(50.0);
        let (rect, mut r) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click_and_drag());
        let (lo, hi) = (*range.start(), *range.end());
        let track = Rect::from_center_size(rect.center(), vec2(w - 16.0, 4.0));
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
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
            let d = ui.input(|i| i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32);
            if d != 0 {
                *v = (*v + d as f32 * (hi - lo) / 50.0).clamp(lo, hi);
                r.mark_changed();
            }
        }
        let shown = *v as f64;
        let enabled = ui.is_enabled();
        r.widget_info(|| WidgetInfo::slider(enabled, shown, label));
        let x = |v: f32| track.left() + track.width() * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let c = if enabled { color } else { FAINT };
        let from = x(if lo < 0.0 && hi > 0.0 { 0.0 } else { lo });
        let p = ui.painter();
        p.rect_filled(track, 2.0, Color32::from_rgb(44, 50, 61));
        p.rect_filled(Rect::from_x_y_ranges(Rangef::new(from.min(x(*v)), from.max(x(*v))), track.y_range()), 2.0, c);
        let held = ui.ctx().animate_bool_responsive(r.id.with("held"), r.hovered() || r.dragged() || r.has_focus());
        let at = pos2(x(*v), track.center().y);
        p.circle_filled(at, 10.0 * held, c.gamma_multiply(0.25));
        p.circle_filled(at, 6.5, if enabled { TEXT } else { FAINT });
        changed = r.changed();
        let (t, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        ui.painter().text(t.right_center(), Align2::RIGHT_CENTER, fmt(*v), strong(13.5), TEXT);
    });
    changed
}

pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn decibels(v: f32) -> String {
    if v.abs() < 0.05 { "0 dB".into() } else { format!("{v:+.1} dB") }
}

/// A row of mutually exclusive choices sharing one track.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, options: &[(T, &str, &str)], width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, WELL);
    let w = (width - 6.0) / options.len() as f32;
    for (i, (value, glyph, label)) in options.iter().enumerate() {
        let cell = Rect::from_min_size(rect.min + vec2(3.0 + i as f32 * w, 3.0), vec2(w, 28.0));
        let r = ui.interact(cell, ui.scope_id().with((label, i)), Sense::click());
        if r.clicked() {
            *v = *value;
        }
        let on = *v == *value;
        let enabled = ui.is_enabled();
        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, *label));
        let t = ui.ctx().animate_bool_responsive(r.id, on);
        let color = if enabled { color } else { EDGE };
        let p = ui.painter();
        p.rect_filled(cell.shrink(0.5), 6.0, surface(ui, &r, WELL).lerp_to_gamma(color, t));
        let ink = if on && enabled { ink_on(color) } else if on { TEXT } else { DIM };
        let g = p.layout_no_wrap((*label).into(), strong(13.5), ink);
        let pad = if glyph.is_empty() { 0.0 } else { 22.0 };
        let left = cell.center().x - (g.size().x + pad) / 2.0;
        if !glyph.is_empty() {
            icon(p, pos2(left + 8.0, cell.center().y), glyph, 16.0, ink);
        }
        p.galley(pos2(left + pad, cell.center().y - g.size().y / 2.0), g, ink);
        ring(ui, &r, 6.0);
    }
}

// ---- cards ----

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(ROUND)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Icon, title and explanation, with something at the right-hand end.
pub fn heading(ui: &mut Ui, glyph: &str, title: &str, hint: &str, color: Color32, end: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        ui.painter().rect_filled(rect, 9.0, color.gamma_multiply(0.15));
        icon(ui.painter(), rect.center(), glyph, 20.0, color);
        ui.add_space(4.0);
        let end_width = 46.0;
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - end_width);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(strong(15.5)));
            if !hint.is_empty() {
                caption(ui, hint);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Min), end);
    });
}

/// An effect: heading with a switch, and controls that grey out while off.
pub fn feature(ui: &mut Ui, glyph: &str, title: &str, hint: &str, on: &mut bool, color: Color32, body: impl FnOnce(&mut Ui)) {
    let shade = if *on { color } else { DIM };
    heading(ui, glyph, title, hint, shade, |ui| {
        switch(ui, on, color, title);
    });
    ui.add_space(2.0);
    ui.add_enabled_ui(*on, body);
}

pub type Card<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

/// Cards in rows. All cards in a row are as tall as the tallest one.
pub fn grid(ui: &mut Ui, key: &str, columns: usize, cards: Vec<Card>) {
    let full = ui.available_width();
    let mut left = cards.len();
    let mut cards = cards.into_iter().peekable();
    let mut row = 0;
    while cards.peek().is_some() {
        // A last row with fewer cards still fills the page.
        let across = left.min(columns);
        left -= across;
        let width = (full - GAP * (across - 1) as f32) / across as f32;
        let id = Id::unique((key, columns, row));
        let known: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let mut tallest = 0.0f32;
        let top = ui.cursor().min;
        for (i, add) in cards.by_ref().take(columns).enumerate() {
            let at = Rect::from_min_size(top + vec2(i as f32 * (width + GAP), 0.0), vec2(width, known.max(1.0)));
            if known > 0.0 {
                ui.painter().rect(at, ROUND, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
            }
            let mut ui = ui.new_child(UiBuilder::new().id_salt((key, row, i)).max_rect(at.shrink(16.0)).layout(Layout::top_down(Align::Min)));
            add(&mut ui);
            tallest = tallest.max(ui.min_rect().height() + 32.0);
        }
        if (tallest - known).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, tallest));
            ui.ctx().request_repaint();
        }
        ui.allocate_space(vec2(ui.available_width(), tallest.max(known)));
        ui.add_space(GAP - ui.spacing().item_spacing.y);
        row += 1;
    }
}

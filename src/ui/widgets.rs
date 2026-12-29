use super::icons;
use super::theme::*;
use crate::config::DeviceRef;
use crate::params::Fader;
use crate::looks::Bars;
use eframe::egui::*;

// ---- drawing ----

pub fn icon(p: &Painter, at: Pos2, glyph: &str, size: f32, color: Color32) {
    // Thin strokes have no inside to fill; theirs is a box around them.
    if two_tone() && ![icons::CHECK, icons::ADD, icons::CLOSE, icons::POWER].contains(&glyph) {
        p.text(at, Align2::CENTER_CENTER, glyph, symbol_filled(size), color.gamma_multiply(0.3));
    }
    p.text(at, Align2::CENTER_CENTER, glyph, symbol(glyph, size), color);
}

/// An icon that stands out: in the outline set, the filled version.
pub fn mark(p: &Painter, at: Pos2, glyph: &str, size: f32, color: Color32) {
    if stands_out() {
        p.text(at, Align2::CENTER_CENTER, glyph, symbol_filled(size), color);
    } else {
        icon(p, at, glyph, size, color);
    }
}

/// An icon in a row of text.
pub fn glyph(ui: &mut Ui, glyph: &str, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let color = if ui.is_enabled() { color } else { color.gamma_multiply(0.5) };
    icon(ui.painter(), rect.center(), glyph, size, color);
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
    mark(p, at, glyph, size * 0.54, color);
}

pub fn ring(ui: &Ui, r: &Response, round: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(1.0), rd(round) + 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Outside);
    }
}

/// Fill for something clickable, easing between its states.
pub fn surface(ui: &Ui, r: &Response, rest: Color32) -> Color32 {
    let t = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
    if r.is_pointer_button_down_on() { pal().pressed } else { rest.lerp_to_gamma(pal().hover, t) }
}

pub fn hairline(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, pal().line));
}

pub fn caption(ui: &mut Ui, text: &str) -> Response {
    // Its own layout, because in columns everything is stretched, text too.
    ui.with_layout(Layout::top_down(Align::Min), |ui| ui.add(Label::new(RichText::new(text).size(13.0).color(pal().dim)).wrap())).inner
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
    let g = ui.painter().layout_no_wrap(label.into(), strong(14.0), pal().text);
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
        Look::Main => (pal().accent.lerp_to_gamma(Color32::WHITE, 0.3 * t), ink_on(pal().accent)),
        Look::Plain => (pal().raised.lerp_to_gamma(pal().hover, t), pal().text),
        Look::Quiet => (pal().hover.gamma_multiply(t), pal().dim.lerp_to_gamma(pal().text, t)),
    };
    let p = ui.painter();
    p.rect_filled(rect, rd(8.0), if down { fill.gamma_multiply(0.8) } else { fill });
    if look == Look::Plain {
        frame(p, rect, 8.0);
    }
    let g = p.layout_no_wrap(label.into(), strong(14.0), ink);
    let pad = if glyph.is_empty() { 0.0 } else { 24.0 };
    let left = rect.center().x - (g.size().x + pad) / 2.0;
    if !glyph.is_empty() {
        icon(p, pos2(left + 8.0, rect.center().y), glyph, 18.0, ink);
    }
    p.galley(pos2(left + pad, rect.center().y - g.size().y / 2.0), g, ink);
    ring(ui, r, 8.0);
}

/// The edge that buttons and fields have in the outline style.
fn frame(p: &Painter, rect: Rect, round: f32) {
    if pal().outlined {
        p.rect_stroke(rect, rd(round), Stroke::new(1.0, pal().edge), StrokeKind::Inside);
    }
}

/// Icon on its own; the tip says what it does.
pub fn icon_button(ui: &mut Ui, glyph: &str, tip: &str, size: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    icon_button_at(ui, rect, r, glyph, tip)
}

pub fn icon_button_at(ui: &Ui, rect: Rect, r: Response, glyph: &str, tip: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    let t = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
    ui.painter().rect_filled(rect, rd(7.0), pal().hover.gamma_multiply(t));
    icon(ui.painter(), rect.center(), glyph, 18.0, pal().dim.lerp_to_gamma(pal().text, t));
    ring(ui, &r, 7.0);
    r.on_hover_text(tip)
}

/// A key on the console: lights up in a colour while on.
pub fn console_key(ui: &mut Ui, rect: Rect, id: Id, glyph: &str, on: Option<Color32>, tip: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on.is_some(), tip));
    let t = ui.ctx().animate_bool_responsive(id.with("on"), on.is_some());
    let rest = surface(ui, &r, pal().raised);
    let color = on.unwrap_or(pal().raised);
    ui.painter().rect_filled(rect, rd(7.0), rest.lerp_to_gamma(color, t));
    if on.is_none() {
        frame(ui.painter(), rect, 7.0);
    }
    let ink = pal().dim.lerp_to_gamma(pal().text, if r.hovered() { 1.0 } else { 0.4 });
    icon(ui.painter(), rect.center(), glyph, 18.0, if on.is_some() { ink_on(color) } else { ink });
    ring(ui, &r, 7.0);
    r.on_hover_text(tip)
}

/// A row in a menu.
pub fn menu_row(ui: &mut Ui, glyph: &str, label: &str, chosen: bool) -> Response {
    let wide = ui.painter().layout_no_wrap(label.into(), plain(14.5), pal().text).size().x + 62.0;
    let (rect, r) = ui.allocate_exact_size(vec2(wide.max(ui.available_width()), 32.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, chosen, label));
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect, rd(6.0), pal().hover);
    }
    icon(p, pos2(rect.left() + 17.0, rect.center().y), glyph, 17.0, if chosen { pal().accent } else { pal().dim });
    p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, plain(14.5), pal().text);
    if chosen {
        icon(p, pos2(rect.right() - 15.0, rect.center().y), icons::CHECK, 15.0, pal().accent);
    }
    r
}

/// Makes a menu just wide enough for its rows.
pub fn menu_fit<'a>(ui: &mut Ui, least: f32, labels: impl IntoIterator<Item = &'a str>) {
    let p = ui.painter();
    let widest = labels.into_iter().map(|l| p.layout_no_wrap(l.into(), plain(14.5), pal().text).size().x + 66.0).fold(least, f32::max);
    ui.set_width(widest.min(520.0));
    ui.spacing_mut().item_spacing.y = 2.0;
}

pub fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(strong(12.5)).color(pal().dim));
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
    p.rect_filled(rect, rd(8.0), surface(ui, &r, pal().raised));
    frame(p, rect, 8.0);
    let mid = rect.center().y;
    icon(p, pos2(rect.left() + 19.0, mid), glyph, 19.0, color);
    icon(p, pos2(rect.right() - 15.0, mid), icons::DOWN, 13.0, pal().dim);
    let text = Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(28.0, 0.0));
    let cut = match title {
        Some(t) => {
            line(p, Rect::from_min_max(text.min + vec2(0.0, 5.0), pos2(text.right(), mid)), Align::Min, t, plain(12.0), pal().dim);
            line(p, Rect::from_min_max(pos2(text.left(), mid - 1.0), text.max - vec2(0.0, 5.0)), Align::Min, value, strong(14.0), pal().text)
        }
        None => line(p, text, Align::Min, value, plain(14.0), pal().text),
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
    let color = if gone { pal().warn } else if chosen.is_some() { pal().text } else { pal().faint };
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

/// Colour of the meter at a height: calm, loud, too loud.
fn hue(v: f32, color: Color32) -> Color32 {
    if v > height_of(-2.0) { pal().mute } else if v > height_of(-8.0) { pal().warn } else { color }
}

/// The moving bar that shows how loud something is.
pub fn level_bar(p: &Painter, r: Rect, look: Bars, meter: Meter, color: Color32) {
    let y = |v: f32| r.bottom() - r.height() * v;
    let part = |a: f32, b: f32| Rect::from_min_max(pos2(r.left(), y(b)), pos2(r.right(), y(a)));
    let level = if meter.level > 0.012 { meter.level } else { 0.0 };
    let peak = (meter.hold > 0.04).then_some(meter.hold);
    let tick = |v: f32| {
        let at = y(v).clamp(r.top() + 1.0, r.bottom() - 1.0);
        p.rect_filled(Rect::from_center_size(pos2(r.center().x, at), vec2(r.width(), 2.0)), 0.0, hue(v, color));
    };
    match look {
        Bars::Segments | Bars::Dots => {
            let dots = look == Bars::Dots;
            let lamps = (r.height() / if dots { r.width().max(6.0) + 2.0 } else { 5.0 }).floor().max(1.0) as usize;
            let pitch = r.height() / lamps as f32;
            let hold = (meter.hold * lamps as f32).ceil() as usize;
            for i in 0..lamps {
                let v = i as f32 / lamps as f32;
                let on = v < level || (i + 1 == hold && peak.is_some());
                let c = if on { hue(v, color) } else { pal().lamp };
                let foot = r.bottom() - i as f32 * pitch;
                if dots {
                    p.circle_filled(pos2(r.center().x, foot - pitch / 2.0), r.width().min(pitch - 1.5) / 2.0, c);
                } else {
                    p.rect_filled(Rect::from_min_max(pos2(r.left(), foot - pitch + 1.5), pos2(r.right(), foot)), 1.0, c);
                }
            }
        }
        Bars::Smooth => {
            p.rect_filled(r, rd(3.0), pal().lamp);
            if level > 0.0 {
                p.rect_filled(part(0.0, level), rd(3.0), hue(level, color));
            }
            peak.into_iter().for_each(tick);
        }
        Bars::Gradient => {
            p.rect_filled(r, 0.0, pal().lamp);
            let stops = [(0.0, color.gamma_multiply(0.45)), (0.45, color), (height_of(-8.0), pal().warn), (height_of(-2.0), pal().mute), (1.0, pal().mute)];
            let mut m = Mesh::default();
            for (a, b) in stops.iter().zip(&stops[1..]) {
                if level <= a.0 {
                    break;
                }
                let end = b.0.min(level);
                let cut = a.1.lerp_to_gamma(b.1, (end - a.0) / (b.0 - a.0));
                let n = m.vertices.len() as u32;
                for (v, c) in [(a.0, a.1), (end, cut)] {
                    m.colored_vertex(pos2(r.left(), y(v)), c);
                    m.colored_vertex(pos2(r.right(), y(v)), c);
                }
                m.add_triangle(n, n + 1, n + 2);
                m.add_triangle(n + 1, n + 2, n + 3);
            }
            p.add(m);
            peak.into_iter().for_each(tick);
        }
        Bars::Line => {
            let x = r.center().x;
            p.vline(x, r.y_range(), Stroke::new(1.0, pal().edge));
            if level > 0.0 {
                p.vline(x, Rangef::new(y(level), r.bottom()), Stroke::new(3.0, hue(level, color)));
            }
            peak.into_iter().for_each(tick);
        }
    }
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
        p.hline(Rangef::new(mid - 17.0 * big, mid - 9.0 * big), at, Stroke::new(1.0, pal().edge));
        if scale {
            let label = if db == 0.0 { "0".into() } else { format!("{:.0}", -db) };
            p.text(pos2(mid - 17.0 * big - 5.0, at), Align2::RIGHT_CENTER, label, plain(11.0), pal().faint);
        }
    }
    let lit = if f.mute { pal().faint } else { color };
    let slot = Rect::from_min_max(pos2(mid - 2.0 * big, top), pos2(mid + 2.0 * big, bottom));
    p.rect_filled(slot, 2.0, pal().well);
    p.rect_filled(Rect::from_min_max(pos2(slot.left(), y(f.level)), slot.max), 2.0, lit.gamma_multiply(0.7));

    let column = Rect::from_min_max(pos2(mid + 14.0 * big, top), pos2(mid + 21.0 * big, bottom));
    level_bar(p, column, bars(), if f.mute { Meter::default() } else { meter }, color);

    let held = ui.ctx().animate_bool_responsive(id.with("held"), r.hovered() || r.dragged());
    let cap = Rect::from_center_size(pos2(mid, y(f.level)), vec2(30.0, 17.0) * big + vec2(3.0, 1.5) * held);
    p.rect_filled(cap.translate(vec2(0.0, 3.0)).expand(1.0), rd(6.0), Color32::from_black_alpha(pal().shadow));
    p.rect_filled(cap, rd(5.0), pal().cap.lerp_to_gamma(pal().cap_hot, held));
    p.rect_filled(Rect::from_min_max(cap.min + vec2(1.0, 1.0), pos2(cap.right() - 1.0, cap.center().y)), 4.0, Color32::from_white_alpha(16));
    let mark = if f.mute { pal().dim } else { color };
    p.hline(Rangef::new(cap.left() + 5.0, cap.right() - 5.0), cap.center().y, Stroke::new(2.0, readable(mark, pal().cap, 1.8)));
    if r.has_focus() {
        p.rect_stroke(cap.expand(2.0), rd(7.0), Stroke::new(1.5, pal().accent), StrokeKind::Outside);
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
    let color = if enabled { color } else { pal().edge };
    let p = ui.painter();
    p.rect_filled(rect, 11.0, surface(ui, &r, pal().raised).lerp_to_gamma(color, t));
    if t < 1.0 {
        p.rect_stroke(rect, 11.0, Stroke::new(1.0, pal().edge.gamma_multiply(1.0 - t)), StrokeKind::Inside);
    }
    let x = lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    p.circle_filled(pos2(x, rect.center().y), 7.5, pal().dim.lerp_to_gamma(Color32::WHITE, t));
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

/// How a slider runs.
pub struct Scale<'a> {
    pub range: std::ops::RangeInclusive<f32>,
    /// Even steps to the ear, as for a pitch in Hz.
    pub log: bool,
    /// Where a double-click takes it.
    pub rest: f32,
    /// Least width of the label, so that sliders line up.
    pub room: f32,
    pub hint: &'a str,
}

/// Label, slider and value on one line.
pub fn slide(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, color: Color32, fmt: impl Fn(f32) -> String) -> bool {
    let rest = if *range.start() < 0.0 { 0.0 } else { f32::NAN };
    slide_on(ui, label, v, Scale { range, log: false, rest, room: 74.0, hint: "" }, color, fmt)
}

pub fn slide_on(ui: &mut Ui, label: &str, v: &mut f32, scale: Scale, color: Color32, fmt: impl Fn(f32) -> String) -> bool {
    let mut changed = false;
    let range = scale.range;
    ui.horizontal(|ui| {
        let name = ui.painter().layout_no_wrap(label.into(), plain(14.0), pal().dim);
        let room = name.size().x.max(if ui.available_width() < 250.0 { 0.0 } else { scale.room }) + 4.0;
        let (r, name_r) = ui.allocate_exact_size(vec2(room, 26.0), Sense::hover());
        if !scale.hint.is_empty() {
            name_r.on_hover_text(scale.hint);
        }
        ui.painter().galley(pos2(r.left(), r.center().y - name.size().y / 2.0), name, pal().dim);
        let w = (ui.available_width() - 64.0).max(50.0);
        let (rect, mut r) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click_and_drag());
        let (lo, hi) = (*range.start(), *range.end());
        let track = Rect::from_center_size(rect.center(), vec2(w - 16.0, 4.0));
        let part = |v: f32| if scale.log { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) };
        let value = |t: f32| if scale.log { lo * (hi / lo).powf(t) } else { lo + (hi - lo) * t };
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
            let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let new = value(t);
            // Three digits are enough for anyone.
            let step = if scale.log { 10f32.powf(new.log10().floor() - 2.0) } else if hi - lo > 5.0 { 0.5 } else { 0.01 };
            *v = ((new / step).round() * step).clamp(lo, hi);
            r.mark_changed();
        }
        if r.double_clicked() && !scale.rest.is_nan() {
            *v = scale.rest;
            r.mark_changed();
        }
        if r.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
            let d = ui.input(|i| i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32);
            if d != 0 {
                *v = value((part(*v) + d as f32 / 50.0).clamp(0.0, 1.0)).clamp(lo, hi);
                r.mark_changed();
            }
        }
        let shown = *v as f64;
        let enabled = ui.is_enabled();
        r.widget_info(|| WidgetInfo::slider(enabled, shown, label));
        let x = |v: f32| track.left() + track.width() * part(v).clamp(0.0, 1.0);
        let c = if enabled { color } else { pal().faint };
        let from = x(if lo < 0.0 && hi > 0.0 { 0.0 } else { lo });
        let p = ui.painter();
        p.rect_filled(track, 2.0, pal().track);
        p.rect_filled(Rect::from_x_y_ranges(Rangef::new(from.min(x(*v)), from.max(x(*v))), track.y_range()), 2.0, c);
        let held = ui.ctx().animate_bool_responsive(r.id.with("held"), r.hovered() || r.dragged() || r.has_focus());
        let at = pos2(x(*v), track.center().y);
        p.circle_filled(at, 10.0 * held, c.gamma_multiply(0.25));
        p.circle_filled(at, 6.5, if enabled { pal().text } else { pal().faint });
        changed = r.changed();
        let (t, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        ui.painter().text(t.right_center(), Align2::RIGHT_CENTER, fmt(*v), strong(13.5), pal().text);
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
    ui.painter().rect_filled(rect, rd(8.0), pal().well);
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
        let color = if enabled { color } else { pal().edge };
        let p = ui.painter();
        p.rect_filled(cell.shrink(0.5), rd(6.0), surface(ui, &r, pal().well).lerp_to_gamma(color, t));
        let ink = if on && enabled { ink_on(color) } else if on { pal().text } else { pal().dim };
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
        .fill(pal().panel)
        .stroke(Stroke::new(1.0, pal().card_edge))
        .corner_radius(rd(10.0))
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
        ui.painter().rect_filled(rect, rd(9.0), color.gamma_multiply(0.15));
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
    let shade = if *on { color } else { pal().dim };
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
        let width = (full - gap() * (across - 1) as f32) / across as f32;
        let id = Id::unique((key, columns, row));
        let known: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let mut tallest = 0.0f32;
        let top = ui.cursor().min;
        for (i, add) in cards.by_ref().take(columns).enumerate() {
            let at = Rect::from_min_size(top + vec2(i as f32 * (width + gap()), 0.0), vec2(width, known.max(1.0)));
            if known > 0.0 {
                ui.painter().rect(at, rd(10.0), pal().panel, Stroke::new(1.0, pal().card_edge), StrokeKind::Inside);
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
        ui.add_space(gap() - ui.spacing().item_spacing.y);
        row += 1;
    }
}

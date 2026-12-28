//! The equalizer graph: live spectrum, response curve, draggable bands.
use super::icons;
use super::theme::*;
use super::widgets::*;
use crate::dsp::eq::response_db;
use crate::engine::TAP;
use crate::looks::EqLook;
use crate::params::*;
use eframe::egui::*;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

const RANGE: f32 = 18.0;
const POINTS: usize = 160;

pub struct EqView {
    pub band: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    bars: Vec<f32>,
}

impl Default for EqView {
    fn default() -> Self {
        Self { band: 5, fft: RealFftPlanner::new().plan_fft_forward(TAP), bars: vec![0.0; POINTS] }
    }
}

fn freq_at(t: f32) -> f32 {
    20.0 * 1000f32.powf(t)
}

fn pos_of(freq: f32) -> f32 {
    (freq / 20.0).ln() / 1000f32.ln()
}

fn hz(f: f32) -> String {
    if f >= 10_000.0 {
        format!("{:.1} kHz", f / 1000.0)
    } else if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else {
        format!("{f:.0} Hz")
    }
}

impl EqView {
    fn analyse(&mut self, tap: &[f32], dt: f32) {
        let mut time: Vec<f32> = tap
            .iter()
            .enumerate()
            .map(|(i, s)| s * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / TAP as f32).cos()))
            .collect();
        let mut spec = self.fft.make_output_vec();
        if self.fft.process(&mut time, &mut spec).is_err() {
            return;
        }
        let bin = |f: f32| f * TAP as f32 / 48_000.0;
        for (i, bar) in self.bars.iter_mut().enumerate() {
            let a = bin(freq_at(i as f32 / POINTS as f32)).floor().max(1.0) as usize;
            let b = (bin(freq_at((i + 1) as f32 / POINTS as f32)).ceil() as usize).clamp(a + 1, spec.len());
            let peak = spec[a.min(b - 1)..b].iter().fold(0.0f32, |m, c| m.max(c.norm())) * 4.0 / TAP as f32;
            // A gentle tilt so that music looks level rather than bass-heavy.
            let db = 20.0 * peak.max(1e-7).log10() + 4.5 * (freq_at(i as f32 / POINTS as f32) / 1000.0).log2();
            let v = ((db + 78.0) / 78.0).clamp(0.0, 1.0);
            *bar = v.max(*bar - dt * 1.1);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, eq: &mut Eq, tap: &[f32], color: Color32, height: f32) {
        let look = eq_look();
        if matches!(look, EqLook::Filled | EqLook::Spectrum | EqLook::Lamps) {
            self.analyse(tap, ui.input(|i| i.stable_dt).min(0.1));
        }
        let (outer, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(outer);
        p.rect_filled(outer, rd(8.0), pal().well);
        let plot = Rect::from_min_max(outer.min + vec2(38.0, 10.0), outer.max - vec2(12.0, 24.0));
        let x = |f: f32| plot.left() + plot.width() * pos_of(f);
        let y = |db: f32| plot.center().y - plot.height() * 0.5 * (db / RANGE).clamp(-1.05, 1.05);
        let small = FontId::proportional(12.0);
        for db in [-12, -6, 0, 6, 12] {
            let c = if db == 0 { pal().line } else { pal().line.gamma_multiply(0.45) };
            p.hline(plot.x_range(), y(db as f32), Stroke::new(1.0, c));
            p.text(pos2(plot.left() - 8.0, y(db as f32)), Align2::RIGHT_CENTER, format!("{db:+}").replace("+0", "0"), small.clone(), pal().faint);
        }
        for (f, label) in [(50., "50"), (100., "100"), (200., "200"), (500., "500"), (1000., "1k"), (2000., "2k"), (5000., "5k"), (10_000., "10k")] {
            p.vline(x(f), plot.y_range(), Stroke::new(1.0, pal().line.gamma_multiply(0.45)));
            p.text(pos2(x(f), plot.bottom() + 6.0), Align2::CENTER_TOP, label, small.clone(), pal().faint);
        }
        spectrum(&p, &self.bars, plot, look, color);

        let spot = |b: &Band| pos2(x(b.freq), y(if b.kind.has_gain() { b.gain } else { 0.0 }));
        if r.drag_started() || r.clicked() {
            if let Some(m) = r.interact_pointer_pos().or(r.hover_pos()) {
                let near = |i: &usize| (spot(&eq.bands[*i]).distance(m) * 100.0) as i32;
                self.band = (0..BANDS).min_by_key(near).unwrap_or(0);
            }
        }
        let mut touched = false;
        if r.dragged() {
            let d = r.drag_delta();
            let b = &mut eq.bands[self.band];
            b.freq = freq_at(pos_of(b.freq) + d.x / plot.width()).clamp(20.0, 20_000.0);
            if b.kind.has_gain() {
                b.gain = (b.gain - d.y / plot.height() * 2.0 * RANGE).clamp(-RANGE, RANGE);
            }
            b.on = true;
            touched = true;
        }
        if r.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let b = &mut eq.bands[self.band];
                b.q = (b.q * (scroll * 0.004).exp()).clamp(0.2, 12.0);
                touched = true;
            }
        }
        if r.double_clicked() {
            eq.bands[self.band].gain = 0.0;
            touched = true;
        }
        if touched {
            eq.preset = "Custom".into();
            eq.on = true;
        }

        let on = if eq.on { color } else { pal().faint };
        response(&p, plot, look, on, |t| response_db(eq, freq_at(t)));
        for (i, b) in eq.bands.iter().enumerate() {
            let at = spot(b);
            let chosen = i == self.band;
            let c = if b.on { on } else { pal().faint };
            p.circle(at, if chosen { 11.0 } else { 9.0 }, if chosen { c } else { pal().panel }, Stroke::new(1.5, c));
            p.text(at, Align2::CENTER_CENTER, i + 1, strong(12.0), if chosen { pal().back } else { c });
        }
        r.on_hover_cursor(CursorIcon::Grab);
    }

    /// Settings for the selected band, on one line.
    pub fn band_row(&mut self, ui: &mut Ui, eq: &mut Eq, color: Color32) {
        let before = eq.bands;
        ui.horizontal(|ui| {
            let b = &mut eq.bands[self.band];
            switch(ui, &mut b.on, color, "Band on");
            ui.label(RichText::new(format!("Band {}", self.band + 1)).font(strong(15.0)));
            let kind = field(ui, 132.0, icons::EQUALIZER, None, b.kind.label(), pal().dim);
            Popup::menu(&kind).show(|ui| {
                menu_fit(ui, 140.0, []);
                for k in BandKind::ALL {
                    if menu_row(ui, icons::EQUALIZER, k.label(), b.kind == k).clicked() {
                        b.kind = k;
                    }
                }
            });
            ui.label(RichText::new("Frequency").color(pal().dim));
            let speed = b.freq * 0.005;
            ui.add(DragValue::new(&mut b.freq).range(20.0..=20_000.0).speed(speed).custom_formatter(|v, _| hz(v as f32)).custom_parser(parse_hz).update_while_editing(false));
            ui.add_enabled_ui(b.kind.has_gain(), |ui| {
                ui.label(RichText::new("Gain").color(pal().dim));
                ui.add(DragValue::new(&mut b.gain).range(-RANGE..=RANGE).update_while_editing(false).speed(0.1).fixed_decimals(1).suffix(" dB"));
            });
            ui.label(RichText::new("Width (Q)").color(pal().dim));
            ui.add(DragValue::new(&mut b.q).range(0.2..=12.0).update_while_editing(false).speed(0.02).fixed_decimals(2));
        });
        if eq.bands != before {
            eq.preset = "Custom".into();
        }
    }
}

/// An example for the Appearance page.
pub fn sample(p: &Painter, r: Rect, look: EqLook, color: Color32, time: f32) {
    let bars: Vec<f32> = (0..POINTS)
        .map(|i| {
            let x = i as f32 / POINTS as f32;
            (0.5 + 0.2 * (x * 9.0 + time).sin() + 0.12 * (x * 31.0 - time * 1.7).sin()) * (1.1 - 0.6 * x)
        })
        .collect();
    spectrum(p, &bars, r, look, color);
    response(p, r, look, color, |t| 9.0 * (t * 8.0 + 0.6).sin() * (1.0 - 0.4 * t));
}

/// The sound that is playing right now, behind the curve.
fn spectrum(p: &Painter, bars: &[f32], plot: Rect, look: EqLook, color: Color32) {
    // Small pictures get fewer, or they would blur together.
    let columns = match look {
        EqLook::Curve | EqLook::Bars => return,
        EqLook::Filled | EqLook::Spectrum => POINTS,
        EqLook::Lamps => POINTS / 4,
    };
    let w = plot.width() / columns as f32;
    for (i, part) in bars.chunks(POINTS / columns).enumerate() {
        let v = part.iter().copied().fold(0.0, f32::max);
        let left = plot.left() + i as f32 * w;
        let column = |from: f32, to: f32| Rect::from_min_max(pos2(left, to), pos2(left + w - if w > 6.0 { 2.0 } else { 1.0 }, from));
        if look == EqLook::Lamps {
            let lamps = (plot.height() / 7.0) as usize;
            for n in 0..(v * lamps as f32).round() as usize {
                let foot = plot.bottom() - n as f32 * 7.0;
                p.rect_filled(column(foot, foot - 5.0), 1.0, color.gamma_multiply(0.18 + 0.3 * n as f32 / lamps as f32));
            }
        } else {
            p.rect_filled(column(plot.bottom(), plot.bottom() - plot.height() * v), 0.0, color.gamma_multiply(0.16));
        }
    }
}

/// What the equalizer does, as a curve or as bars. `db` takes a position from 0
/// to 1. Also draws the small examples on the Appearance page.
pub fn response(p: &Painter, plot: Rect, look: EqLook, color: Color32, db: impl Fn(f32) -> f32) {
    let y = |db: f32| plot.center().y - plot.height() * 0.5 * (db / RANGE).clamp(-1.05, 1.05);
    let zero = y(0.0);
    if matches!(look, EqLook::Bars | EqLook::Spectrum) {
        const BARS: usize = 31;
        let w = plot.width() / BARS as f32;
        for i in 0..BARS {
            let top = y(db((i as f32 + 0.5) / BARS as f32));
            let left = plot.left() + i as f32 * w;
            let gap = (w * 0.18).min(4.0);
            // A flat equalizer still shows a row of thin marks.
            let bar = Rect::from_min_max(pos2(left + gap, top.min(zero) - 1.0), pos2(left + w - gap, top.max(zero) + 1.0));
            p.rect_filled(bar, rd(2.0), color.gamma_multiply(0.7));
        }
        return;
    }
    let steps = (plot.width() / 3.0).clamp(30.0, 300.0) as usize;
    let curve: Vec<Pos2> = (0..=steps).map(|i| i as f32 / steps as f32).map(|t| pos2(plot.left() + plot.width() * t, y(db(t)))).collect();
    if look == EqLook::Filled {
        let mut fill = Mesh::default();
        for (i, c) in curve.iter().enumerate() {
            fill.colored_vertex(*c, color.gamma_multiply(0.20));
            fill.colored_vertex(pos2(c.x, zero), color.gamma_multiply(0.04));
            if i > 0 {
                let n = i as u32 * 2;
                fill.add_triangle(n - 2, n - 1, n);
                fill.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(Shape::mesh(fill));
    }
    p.line(curve, Stroke::new(2.0, color));
}

fn parse_hz(s: &str) -> Option<f64> {
    let s = s.to_lowercase().replace("hz", "");
    match s.trim().strip_suffix('k') {
        Some(k) => k.trim().parse::<f64>().ok().map(|v| v * 1000.0),
        None => s.trim().parse().ok(),
    }
}

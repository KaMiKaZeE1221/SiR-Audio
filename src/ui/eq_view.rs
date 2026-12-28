//! The equalizer graph: live spectrum, response curve, draggable bands.
use super::icons;
use super::theme::*;
use super::widgets::*;
use crate::dsp::eq::response_db;
use crate::engine::TAP;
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
        self.analyse(tap, ui.input(|i| i.stable_dt).min(0.1));
        let (outer, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 8.0, WELL);
        let plot = Rect::from_min_max(outer.min + vec2(38.0, 10.0), outer.max - vec2(12.0, 24.0));
        let x = |f: f32| plot.left() + plot.width() * pos_of(f);
        let y = |db: f32| plot.center().y - plot.height() * 0.5 * (db / RANGE).clamp(-1.05, 1.05);
        let small = FontId::proportional(12.0);
        for db in [-12, -6, 0, 6, 12] {
            let c = if db == 0 { LINE } else { LINE.gamma_multiply(0.45) };
            p.hline(plot.x_range(), y(db as f32), Stroke::new(1.0, c));
            p.text(pos2(plot.left() - 8.0, y(db as f32)), Align2::RIGHT_CENTER, format!("{db:+}").replace("+0", "0"), small.clone(), FAINT);
        }
        for (f, label) in [(50., "50"), (100., "100"), (200., "200"), (500., "500"), (1000., "1k"), (2000., "2k"), (5000., "5k"), (10_000., "10k")] {
            p.vline(x(f), plot.y_range(), Stroke::new(1.0, LINE.gamma_multiply(0.45)));
            p.text(pos2(x(f), plot.bottom() + 6.0), Align2::CENTER_TOP, label, small.clone(), FAINT);
        }
        let w = plot.width() / POINTS as f32;
        for (i, bar) in self.bars.iter().enumerate() {
            let left = plot.left() + i as f32 * w;
            let top = plot.bottom() - plot.height() * bar;
            p.rect_filled(Rect::from_min_max(pos2(left, top), pos2(left + w - 1.0, plot.bottom())), 0.0, color.gamma_multiply(0.16));
        }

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

        let on = if eq.on { color } else { FAINT };
        let curve: Vec<Pos2> = (0..=300)
            .map(|i| i as f32 / 300.0)
            .map(|t| pos2(plot.left() + plot.width() * t, y(response_db(eq, freq_at(t)))))
            .collect();
        let zero = y(0.0);
        let mut fill = Mesh::default();
        for (i, c) in curve.iter().enumerate() {
            fill.colored_vertex(*c, on.gamma_multiply(0.20));
            fill.colored_vertex(pos2(c.x, zero), on.gamma_multiply(0.04));
            if i > 0 {
                let n = i as u32 * 2;
                fill.add_triangle(n - 2, n - 1, n);
                fill.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(Shape::mesh(fill));
        p.line(curve, Stroke::new(2.0, on));
        for (i, b) in eq.bands.iter().enumerate() {
            let at = spot(b);
            let chosen = i == self.band;
            let c = if b.on { on } else { FAINT };
            p.circle(at, if chosen { 11.0 } else { 9.0 }, if chosen { c } else { PANEL }, Stroke::new(1.5, c));
            p.text(at, Align2::CENTER_CENTER, i + 1, strong(12.0), if chosen { BACK } else { c });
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
            let kind = field(ui, 132.0, icons::EQUALIZER, None, b.kind.label(), DIM);
            Popup::menu(&kind).show(|ui| {
                menu_fit(ui, 140.0, []);
                for k in BandKind::ALL {
                    if menu_row(ui, icons::EQUALIZER, k.label(), b.kind == k).clicked() {
                        b.kind = k;
                    }
                }
            });
            ui.label(RichText::new("Frequency").color(DIM));
            let speed = b.freq * 0.005;
            ui.add(DragValue::new(&mut b.freq).range(20.0..=20_000.0).speed(speed).custom_formatter(|v, _| hz(v as f32)).custom_parser(parse_hz).update_while_editing(false));
            ui.add_enabled_ui(b.kind.has_gain(), |ui| {
                ui.label(RichText::new("Gain").color(DIM));
                ui.add(DragValue::new(&mut b.gain).range(-RANGE..=RANGE).update_while_editing(false).speed(0.1).fixed_decimals(1).suffix(" dB"));
            });
            ui.label(RichText::new("Width (Q)").color(DIM));
            ui.add(DragValue::new(&mut b.q).range(0.2..=12.0).update_while_editing(false).speed(0.02).fixed_decimals(2));
        });
        if eq.bands != before {
            eq.preset = "Custom".into();
        }
    }
}

fn parse_hz(s: &str) -> Option<f64> {
    let s = s.to_lowercase().replace("hz", "");
    match s.trim().strip_suffix('k') {
        Some(k) => k.trim().parse::<f64>().ok().map(|v| v * 1000.0),
        None => s.trim().parse().ok(),
    }
}

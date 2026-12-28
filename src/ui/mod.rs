mod eq_view;
mod mixer;
mod settings;
mod strip;
pub mod theme;
mod widgets;

use crate::config::*;
use crate::engine::{MASTER_METER, MIC, STREAM_METER};
use crate::params::*;
use eframe::egui::*;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
use theme::*;
use widgets::Meter;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Mixer,
    /// 0..CHANNELS, or MIC
    Source(usize),
    Settings,
}

pub struct App {
    state: Arc<State>,
    pub page: Page,
    eq: eq_view::EqView,
    meters: [Meter; CHANNELS + 3],
    preset_name: String,
    preset_import: String,
    notice: Option<(String, f64)>,
    capturing: Option<Action>,
}

pub fn source_name(i: usize) -> &'static str {
    if i == MIC { "Mic" } else { CHANNEL_NAMES[i] }
}

impl App {
    pub fn new(ctx: &Context, state: Arc<State>) -> Self {
        theme::apply(ctx);
        Self {
            state,
            page: Page::Mixer,
            eq: Default::default(),
            meters: Default::default(),
            preset_name: String::new(),
            preset_import: String::new(),
            notice: None,
            capturing: None,
        }
    }

    fn say(&mut self, ui: &Ui, text: impl Into<String>) {
        self.notice = Some((text.into(), ui.input(|i| i.time) + 4.0));
    }

    fn nav(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.add_space(18.0);
        ui.label(RichText::new("SiR Audio").font(strong(23.0)));
        ui.add_space(18.0);
        let pages = [(Page::Mixer, "Mixer", MASTER)]
            .into_iter()
            .chain((0..=MIC).map(|i| (Page::Source(i), source_name(i), HUES[i])))
            .chain([(Page::Settings, "Settings", MASTER)]);
        for (page, name, color) in pages {
            if page == Page::Settings {
                ui.add_space(12.0);
            }
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            let on = self.page == page;
            let p = ui.painter();
            if on || r.hovered() || r.has_focus() {
                p.rect_filled(rect, 6.0, if on { RAISED } else { PANEL });
            }
            let dot = pos2(rect.left() + 16.0, rect.center().y);
            p.circle_filled(dot, 4.5, if on { color } else { color.gamma_multiply(0.55) });
            p.text(dot + vec2(16.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(16.0), if on { TEXT } else { DIM });
            if r.clicked() {
                self.page = page;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(14.0);
            let problem = c.device_problem();
            let (label, fill, ink) = if c.running { ("Stop mixer", RAISED, TEXT) } else { ("Start mixer", HUES[3], BACK) };
            let b = Button::new(RichText::new(label).font(strong(16.0)).color(ink)).fill(fill).min_size(vec2(ui.available_width(), 38.0));
            let r = ui
                .allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::centered_and_justified(Direction::TopDown), |ui| {
                    ui.add_enabled(c.running || problem.is_none(), b)
                })
                .inner;
            if let Some(p) = problem {
                r.on_disabled_hover_text(p);
            } else if r.clicked() {
                c.running = !c.running;
            }
            let (color, text) = match (c.running, status.live) {
                (false, _) => (FAINT, "Mixer is off"),
                (true, true) => (HUES[3], "Mixer is on"),
                (true, false) => (WARN, "Starting"),
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, color);
                ui.label(RichText::new(text).size(13.0).color(DIM));
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.state.save(true);
    }
}

impl App {
    pub fn draw(&mut self, ui: &mut Ui) {
        let before = self.state.get();
        let mut c = before.clone();
        #[cfg(windows)]
        if c.close_to_tray && ui.input(|i| i.viewport().close_requested()) && crate::win::system::hide_window() {
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let status = self.state.status.lock().unwrap().clone();
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        for (i, m) in self.meters.iter_mut().enumerate() {
            m.feed(self.state.shared.take_meter(i), dt);
        }
        if let Page::Source(i) = self.page {
            self.state.shared.tap_source.store(i, Relaxed);
        }
        if !status.outputs.is_empty() {
            suggest(&mut c.devices, &status.outputs, &status.inputs, status.default_output.as_deref());
        }

        Panel::left("nav")
            .exact_size(172.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(WELL).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| self.nav(ui, &mut c, &status));
        CentralPanel::default().frame(Frame::new().fill(BACK).inner_margin(Margin::same(20))).show(ui, |ui| match self.page {
            Page::Mixer => self.mixer(ui, &mut c, &status),
            Page::Source(i) => self.source(ui, &mut c, &status, i),
            Page::Settings => self.settings(ui, &mut c, &status),
        });

        let now = ui.input(|i| i.time);
        self.notice.take_if(|n| n.1 < now);
        if let Some((text, _)) = &self.notice {
            Area::new(Id::unique("notice")).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(80.0, -22.0)).show(ui.ctx(), |ui| {
                Frame::new().fill(TEXT).corner_radius(6.0).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.label(RichText::new(text).color(BACK));
                });
            });
        }
        if c != before {
            // A hotkey or the audio side may have written meanwhile; only the
            // parts it owns are kept from there.
            self.state.edit(|live| {
                c.undo = live.undo.clone();
                c.moved = live.moved.clone();
                if live.params != before.params {
                    c.params = live.params.clone();
                }
                *live = c;
            });
        }
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }

    fn master_meter(&self, stream: bool) -> Meter {
        self.meters[if stream { STREAM_METER } else { MASTER_METER }]
    }
}

/// Three fader caps at different heights.
pub fn icon() -> IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    let mut put = |x0: usize, y0: usize, x1: usize, y1: usize, c: Color32| {
        for y in y0..y1 {
            for x in x0..x1 {
                rgba[(y * N + x) * 4..][..4].copy_from_slice(&c.to_array());
            }
        }
    };
    put(4, 4, 60, 60, PANEL);
    for (i, (y, c)) in [(36, HUES[0]), (16, HUES[1]), (28, HUES[2])].into_iter().enumerate() {
        let x = 14 + i * 14;
        put(x + 2, 12, x + 6, 52, LINE);
        put(x + 2, y, x + 6, 52, c);
        put(x - 1, y, x + 9, y + 8, c);
    }
    IconData { rgba, width: N as u32, height: N as u32 }
}

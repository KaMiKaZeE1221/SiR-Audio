use super::theme::*;
use super::widgets::*;
use super::*;

/// What is being dragged: an exe name.
struct Dragged(String);

/// Closed apps that still have to be put back.
fn waiting(c: &Config) -> String {
    let names: Vec<_> = c.moved.keys().map(|p| p.rsplit('\\').next().unwrap_or(p).trim_end_matches(".exe")).collect();
    if names.is_empty() {
        return String::new();
    }
    format!(" Still to go back to their old output: {}. Open them while SiR Audio is running and it does that by itself.", names.join(", "))
}

impl App {
    pub(super) fn mixer(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mixer").font(strong(26.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                switch(ui, &mut c.params.streamer_mode, HUES[2], "Streamer mode");
                ui.label("Streamer mode").on_hover_text("Adds a second fader to every channel for what your stream hears.");
            });
        });
        self.banner(ui, c, status);
        ui.add_space(4.0);

        let bottom = 196.0;
        let height = (ui.available_height() - bottom).max(300.0);
        let streamer = c.params.streamer_mode;
        ui.spacing_mut().item_spacing.x = 10.0;
        let width = (ui.available_width() - 5.0 * 10.0) / 6.0;
        ui.horizontal_top(|ui| {
            for i in 0..CHANNELS + 2 {
                // Master, four channels, mic
                let source = i.checked_sub(1);
                let (name, color) = source.map_or(("Master", MASTER), |s| (source_name(s), HUES[s]));
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let accepts = source.is_some_and(|s| s < CHANNELS);
                let hot = accepts && DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) && ui.rect_contains_pointer(rect);
                ui.painter().rect_filled(rect, 8.0, if hot { RAISED } else { PANEL });
                if hot {
                    ui.painter().rect_stroke(rect, 8.0, Stroke::new(2.0, color), StrokeKind::Inside);
                    if ui.input(|i| i.pointer.any_released()) {
                        if let Some(d) = DragAndDrop::take_payload::<Dragged>(ui.ctx()) {
                            c.rules.insert(d.0.to_lowercase(), source);
                        }
                    }
                }
                let mut ui = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect.shrink(12.0)).layout(Layout::top_down(Align::Center)));
                let title = ui.add(Label::new(RichText::new(name).font(strong(17.0)).color(color)).sense(Sense::click()));
                if let Some(s) = source {
                    if title.on_hover_text("Open its equalizer and effects").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.page = Page::Source(s);
                    }
                }
                let apps_height = if accepts { 92.0 } else { 0.0 };
                let tall = (rect.height() - 24.0 - 24.0 - 72.0 - apps_height - if streamer { 22.0 } else { 0.0 }).max(90.0);
                let meter = source.map_or(self.master_meter(false), |s| self.meters[s]);
                let p = &mut c.params;
                let (mine, stream) = match source {
                    None => (&mut p.master, &mut p.stream_master),
                    Some(MIC) => (&mut p.mic.out, &mut p.mic.stream),
                    Some(s) => {
                        let s = &mut p.strips[s];
                        (&mut s.monitor, &mut s.stream)
                    }
                };
                let mut faders = vec![(mine, if source == Some(MIC) { "Apps" } else { "You" }, meter)];
                if streamer {
                    let m = if source.is_none() { self.master_meter(true) } else { meter };
                    faders.push((stream, "Stream", m));
                }
                let n = faders.len() as f32;
                let inner = ui.available_width();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_space(((inner - n * 56.0) * 0.5).max(0.0));
                    for (f, who, meter) in faders {
                        ui.allocate_ui_with_layout(vec2(52.0, tall + 100.0), Layout::top_down(Align::Center), |ui| {
                            ui.push_id(who, |ui| {
                                if streamer {
                                    ui.label(RichText::new(who).size(12.0).color(DIM));
                                }
                                fader(ui, f, meter, color, tall, &format!("{name} volume, {who}"));
                                ui.label(RichText::new(percent(f.level)).font(strong(15.0)).color(if f.mute { FAINT } else { TEXT }));
                                let (fill, ink, word) = if f.mute { (HUES[MIC], BACK, "Muted") } else { (RAISED, DIM, "Mute") };
                                let b = Button::new(RichText::new(word).size(13.0).color(ink)).fill(fill).min_size(vec2(52.0, 26.0));
                                if ui.add(b).clicked() {
                                    f.mute = !f.mute;
                                }
                            });
                        });
                    }
                });
                if accepts {
                    let bottom = Rect::from_min_max(pos2(rect.left() + 8.0, rect.bottom() - apps_height), rect.max - vec2(8.0, 8.0));
                    let mut ui = ui.new_child(UiBuilder::new().id_salt("apps").max_rect(bottom).layout(Layout::top_down(Align::Min)));
                    self.app_list(&mut ui, c, status, source, color);
                }
            }
        });
        ui.add_space(4.0);
        self.chatmix(ui, c);
        self.unassigned(ui, c, status);
    }

    fn banner(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let text = if let Some(e) = &status.error {
            e.clone()
        } else if !c.running {
            match c.device_problem() {
                Some(p) => p.to_string(),
                None => {
                    let n = |d: &Option<DeviceRef>| d.as_ref().map_or(String::new(), |d| d.name.clone());
                    format!("Ready. You'll listen on {}. The mixer will use {} behind the scenes and mute it.{}", n(&c.devices.output), n(&c.devices.spare), waiting(c))
                }
            }
        } else if status.other_mixer {
            "SteelSeries GG is running too. Two mixers will fight over your apps, so close GG while you use this one.".into()
        } else {
            return;
        };
        let mut open = false;
        Frame::new().fill(RAISED).corner_radius(6.0).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new("Devices").fill(CAP)).clicked() {
                        open = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(text).wrap()));
                });
            });
        });
        if open {
            self.page = Page::Settings;
        }
    }

    fn chip(&self, ui: &mut Ui, app: &AppInfo, color: Color32) {
        let name = app.exe.strip_suffix(".exe").unwrap_or(&app.exe);
        let ink = if app.stuck { WARN } else if app.playing { TEXT } else { DIM };
        let id = ui.scope_id().with(&app.exe);
        let shown: String = if name.chars().count() > 16 { name.chars().take(15).chain(['…']).collect() } else { name.into() };
        let b = Button::new(RichText::new(shown).size(13.0).color(ink)).fill(RAISED).min_size(vec2(0.0, 24.0)).wrap_mode(TextWrapMode::Extend);
        let r = ui.push_id(id, |ui| ui.add(b.sense(Sense::click_and_drag()))).inner;
        if app.playing && !app.stuck {
            ui.painter().circle_filled(r.rect.right_top() + vec2(-3.0, 3.0), 3.0, color);
        }
        r.dnd_set_drag_payload(Dragged(app.exe.clone()));
        if r.dragged() {
            if let Some(at) = ui.input(|i| i.pointer.interact_pos()) {
                let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, id));
                let g = p.layout_no_wrap(name.to_string(), FontId::proportional(14.0), BACK);
                let rect = Rect::from_min_size(at + vec2(10.0, 6.0), g.size() + vec2(16.0, 8.0));
                p.rect_filled(rect, 5.0, TEXT);
                p.galley(rect.min + vec2(8.0, 4.0), g, BACK);
            }
        }
        let hint = if app.stuck {
            format!("{name} is still playing on its old output. Restart it. If that doesn't help, set its output to Default in its own settings.")
        } else {
            format!("{name}: drag it to another channel")
        };
        r.on_hover_text(hint).on_hover_cursor(CursorIcon::Grab);
    }

    fn app_list(&self, ui: &mut Ui, _c: &Config, status: &Status, channel: Option<usize>, color: Color32) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let apps: Vec<_> = status.apps.iter().filter(|a| a.channel == channel).collect();
            if apps.is_empty() {
                ui.label(RichText::new("Drop an app here").size(13.0).color(FAINT));
            }
            ui.horizontal_wrapped(|ui| apps.iter().for_each(|a| self.chip(ui, a, color)));
        });
    }

    fn chatmix(&mut self, ui: &mut Ui, c: &mut Config) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("ChatMix").font(strong(16.0)));
                ui.label(RichText::new("Game").color(HUES[GAME]));
                let w = (ui.available_width() - 50.0).max(100.0);
                let (rect, mut r) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click_and_drag());
                let track = Rect::from_center_size(rect.center(), vec2(w - 20.0, 8.0));
                let v = &mut c.params.chatmix;
                if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
                    let t = ((p.x - track.left()) / track.width() * 2.0 - 1.0).clamp(-1.0, 1.0);
                    *v = if t.abs() < 0.04 { 0.0 } else { (t * 50.0).round() / 50.0 };
                    r.mark_changed();
                }
                if r.double_clicked() {
                    *v = 0.0;
                }
                let now = *v as f64;
                r.widget_info(|| WidgetInfo::slider(true, now, "ChatMix"));
                let (g, ch) = (chatmix_gain(*v, GAME).sqrt(), chatmix_gain(*v, CHAT).sqrt());
                let p = ui.painter();
                p.rect_filled(track, 4.0, WELL);
                let mid = track.center().x;
                p.rect_filled(Rect::from_x_y_ranges(Rangef::new(mid - track.width() * 0.5 * g, mid), track.y_range()), 4.0, HUES[GAME].gamma_multiply(0.75));
                p.rect_filled(Rect::from_x_y_ranges(Rangef::new(mid, mid + track.width() * 0.5 * ch), track.y_range()), 4.0, HUES[CHAT].gamma_multiply(0.75));
                p.vline(mid, Rangef::new(track.top() - 4.0, track.bottom() + 4.0), Stroke::new(1.0, CAP_EDGE));
                let x = mid + *v * track.width() * 0.5;
                p.circle(pos2(x, track.center().y), 10.0, CAP, Stroke::new(1.5, TEXT));
                r.on_hover_text("Balance game against voices. Double-click to centre.");
                ui.label(RichText::new("Chat").color(HUES[CHAT]));
            });
        });
    }

    fn unassigned(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let r = ui.scope(|ui| {
            card(ui, |ui| {
                ui.set_min_height(46.0);
                ui.label(RichText::new("Left alone").font(strong(15.0)))
                    .on_hover_text("These apps play straight to their usual Windows output.");
                let apps: Vec<_> = status.apps.iter().filter(|a| a.channel.is_none()).collect();
                if apps.is_empty() {
                    ui.label(RichText::new("Drop an app here to keep it out of the mixer.").size(13.0).color(FAINT));
                }
                ui.horizontal_wrapped(|ui| apps.iter().for_each(|a| self.chip(ui, a, DIM)));
            })
        });
        let rect = r.response.rect;
        if DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) && ui.rect_contains_pointer(rect) {
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(2.0, TEXT), StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(d) = DragAndDrop::take_payload::<Dragged>(ui.ctx()) {
                    c.rules.insert(d.0.to_lowercase(), None);
                }
            }
        }
    }
}

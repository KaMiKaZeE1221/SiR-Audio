use super::theme::*;
use super::widgets::*;
use super::*;
use crate::presets::{self, Preset};

impl App {
    pub(super) fn source(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, i: usize) {
        let color = HUES[i];
        ui.horizontal(|ui| {
            ui.label(RichText::new(source_name(i)).font(strong(26.0)).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.preset_menu(ui, c, i));
        });
        let tap = self.state.shared.read_tap();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let height = (ui.available_height() * 0.42).clamp(210.0, 340.0);
            let eq = if i == MIC { &mut c.params.mic.eq } else { &mut c.params.strips[i].eq };
            self.eq.show(ui, eq, &tap, color, height);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    self.eq.band_row(ui, eq, color);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        switch(ui, &mut eq.on, color, "Equalizer");
                        ui.label("Equalizer");
                    });
                });
                let before = (eq.bass, eq.voice, eq.treble);
                ui.columns(3, |cols| {
                    slide(&mut cols[0], "Bass", &mut eq.bass, -12.0..=12.0, color, decibels);
                    slide(&mut cols[1], "Voice", &mut eq.voice, -12.0..=12.0, color, decibels);
                    slide(&mut cols[2], "Treble", &mut eq.treble, -12.0..=12.0, color, decibels);
                });
                if before != (eq.bass, eq.voice, eq.treble) {
                    eq.preset = "Custom".into();
                }
            });
            if i == MIC {
                self.mic_effects(ui, c, status, color);
            } else {
                self.channel_effects(ui, &mut c.params.strips[i], i, color);
            }
        });
    }

    fn channel_effects(&mut self, ui: &mut Ui, s: &mut Strip, i: usize, color: Color32) {
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            let sp = &mut s.spatial;
            feature(ui, "Spatial audio", "Surround sound for headphones.", &mut sp.on, color, |ui| {
                slide(ui, "Immersion", &mut sp.immersion, 0.0..=1.0, color, percent);
                slide(ui, "Distance", &mut sp.distance, 0.0..=1.0, color, percent);
            });
            if i == CHAT {
                noise_card(ui, &mut s.denoise, "Removes background noise from other people's mics.", color);
                compressor_card(ui, &mut s.compressor, color);
            }
            let ui = &mut cols[1];
            smart_card(ui, &mut s.smart, color);
            card(ui, |ui| {
                ui.label(RichText::new("Volume boost").font(strong(16.0)));
                ui.label(RichText::new("Extra loudness. A limiter stops it from clipping.").size(13.0).color(DIM));
                slide(ui, "Boost", &mut s.boost_db, 0.0..=12.0, color, decibels);
            });
            if i == CHAT {
                gate_card(ui, &mut s.gate, None, color);
            }
        });
    }

    fn mic_effects(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, color: Color32) {
        let level = f32::from_bits(self.state.shared.gate_level.load(Relaxed));
        let open = self.state.shared.gate_open.load(Relaxed);
        let (d, m) = (&mut c.devices, &mut c.params.mic);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            card(ui, |ui| {
                ui.label(RichText::new("Input").font(strong(16.0)));
                settings::device_pick(ui, "mic in", &mut d.mic, &status.inputs, "None");
                slide(ui, "Gain", &mut m.gain_db, -20.0..=20.0, color, decibels);
            });
            noise_card(ui, &mut m.denoise, "Keeps your voice and removes everything else.", color);
            card(ui, |ui| {
                ui.label(RichText::new("Noise reduction").font(strong(16.0)));
                ui.label(RichText::new("A lighter touch than AI noise cancellation.").size(13.0).color(DIM));
                for (t, name, hint) in [(&mut m.background, "Background", "Fans and hum"), (&mut m.impact, "Impact", "Keyboard and mouse clicks")] {
                    ui.horizontal(|ui| {
                        switch(ui, &mut t.on, color, name);
                        ui.label(name);
                        ui.label(RichText::new(hint).size(13.0).color(DIM));
                    });
                    ui.add_enabled_ui(t.on, |ui| slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent));
                }
            });
            feature(ui, "Hear yourself", "Plays your processed voice in your headphones.", &mut m.sidetone.on, color, |ui| {
                slide(ui, "Level", &mut m.sidetone.amount, 0.0..=1.0, color, percent);
            });
            let ui = &mut cols[1];
            card(ui, |ui| {
                ui.label(RichText::new("Send to apps").font(strong(16.0)));
                settings::device_pick(ui, "mic out", &mut d.mic_out, &status.outputs, "Not sent");
                let hint = "Pick a virtual cable here, then choose the same cable as the microphone in Discord or your game.";
                ui.add(Label::new(RichText::new(hint).size(13.0).color(DIM)).wrap().halign(Align::Min));
            });
            gate_card(ui, &mut m.gate, Some((level, open)), color);
            compressor_card(ui, &mut m.compressor, color);
            smart_card(ui, &mut m.smart, color);
        });
    }

    fn preset_menu(&mut self, ui: &mut Ui, c: &mut Config, i: usize) {
        let kind = presets::kind_of(i);
        let mut chosen: Option<Preset> = None;
        let mut remove = None;
        let mut notice = None;
        let eq = if i == MIC { &mut c.params.mic.eq } else { &mut c.params.strips[i].eq };
        ui.menu_button("Save or share", |ui| {
            ui.set_width(270.0);
            ui.label(RichText::new("Save these settings as").color(DIM));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.preset_name).hint_text("Preset name").char_limit(40).desired_width(180.0));
                let name = self.preset_name.trim().to_string();
                if ui.add_enabled(!name.is_empty(), Button::new("Save")).clicked() {
                    eq.preset = name.clone();
                    c.presets.retain(|p| !(p.kind == kind && p.name == name));
                    c.presets.push(Preset { name: name.clone(), kind, eq: eq.clone() });
                    notice = Some(format!("Saved {name}"));
                    self.preset_name.clear();
                    ui.close();
                }
            });
            ui.separator();
            if ui.button("Copy as text to share").clicked() {
                let p = Preset { name: eq.preset.clone(), kind, eq: eq.clone() };
                ui.ctx().copy_text(presets::to_text(&p));
                notice = Some("Copied. Paste it anywhere.".into());
                ui.close();
            }
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.preset_import).hint_text("Paste a shared preset").desired_width(180.0));
                if ui.add_enabled(!self.preset_import.trim().is_empty(), Button::new("Add")).clicked() {
                    match presets::from_text(&self.preset_import, kind) {
                        Some(p) => {
                            c.presets.retain(|o| !(o.kind == kind && o.name == p.name));
                            c.presets.push(p.clone());
                            notice = Some(format!("Added {}", p.name));
                            chosen = Some(p);
                            self.preset_import.clear();
                            ui.close();
                        }
                        None => notice = Some("That text isn't a SiR Audio preset.".into()),
                    }
                }
            });
        });
        ComboBox::from_id_salt("preset").width(220.0).height(420.0).selected_text(eq.preset.clone()).show_ui(ui, |ui| {
            let mine: Vec<_> = c.presets.iter().filter(|p| p.kind == kind).collect();
            if !mine.is_empty() {
                ui.label(RichText::new("Yours").size(13.0).color(DIM));
            }
            for p in mine {
                ui.horizontal(|ui| {
                    if ui.selectable_label(eq.preset == p.name, &p.name).clicked() {
                        chosen = Some(p.clone());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            remove = Some(p.name.clone());
                        }
                    });
                });
            }
            ui.label(RichText::new("Built in").size(13.0).color(DIM));
            for p in presets::built_in(kind) {
                if ui.selectable_label(eq.preset == p.name, &p.name).clicked() {
                    chosen = Some(p);
                }
            }
        });
        ui.label(RichText::new("Preset").color(DIM));
        if let Some(p) = chosen {
            *eq = p.eq;
            eq.preset = p.name;
        }
        if let Some(name) = remove {
            c.presets.retain(|p| !(p.kind == kind && p.name == name));
        }
        if let Some(n) = notice {
            self.say(ui, n);
        }
    }
}

fn noise_card(ui: &mut Ui, t: &mut Toggle, hint: &str, color: Color32) {
    feature(ui, "AI noise cancellation", hint, &mut t.on, color, |ui| {
        slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent);
    });
}

fn compressor_card(ui: &mut Ui, t: &mut Toggle, color: Color32) {
    feature(ui, "Compressor", "Evens out shouting and whispering.", &mut t.on, color, |ui| {
        slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent);
    });
}

fn smart_card(ui: &mut Ui, s: &mut Smart, color: Color32) {
    feature(ui, "Smart volume", "Brings quiet and loud moments closer together.", &mut s.on, color, |ui| {
        segments(ui, &mut s.mode, &[(0, "Quiet"), (1, "Balanced"), (2, "Loud")], color);
    });
}

/// `live` is the current mic level and whether the gate is open.
fn gate_card(ui: &mut Ui, g: &mut Gate, live: Option<(f32, bool)>, color: Color32) {
    let on = &mut g.on;
    let (auto, threshold) = (&mut g.auto, &mut g.threshold_db);
    feature(ui, "Noise gate", "Goes silent when nobody is talking.", on, color, |ui| {
        ui.horizontal(|ui| {
            switch(ui, auto, color, "Automatic threshold");
            ui.label("Automatic");
        });
        ui.add_enabled_ui(!*auto, |ui| slide(ui, "Threshold", threshold, -80.0..=0.0, color, |v| format!("{v:.0} dB")));
        if let Some((level, open)) = live {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            let t = ((level + 80.0) / 80.0).clamp(0.0, 1.0);
            ui.painter().rect_filled(rect, 4.0, WELL);
            let c = if open && ui.is_enabled() { color } else { FAINT };
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * t, 8.0)), 4.0, c);
        }
    });
}

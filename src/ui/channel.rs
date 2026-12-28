//! The page of one channel, or of the mic: equalizer, effects, shortcuts.
use super::*;
use crate::presets::{self, Kind, Preset};

fn columns(ui: &Ui) -> usize {
    if ui.available_width() >= 1080.0 { 3 } else { 2 }
}

fn noise<'a>(t: &'a mut Toggle, hint: &'a str, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::DENOISE, "AI noise cancellation", hint, &mut t.on, color, |ui| {
            slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent);
        })
    })
}

fn compressor<'a>(t: &'a mut Toggle, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::COMPRESS, "Compressor", "Evens out shouting and whispering.", &mut t.on, color, |ui| {
            slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent);
        })
    })
}

fn smart<'a>(s: &'a mut Smart, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::SMART, "Smart volume", "Brings quiet and loud moments closer together.", &mut s.on, color, |ui| {
            let w = ui.available_width();
            segments(ui, &mut s.mode, &[(0, "", "Quiet"), (1, "", "Balanced"), (2, "", "Loud")], w, color);
        })
    })
}

/// `live` is the current mic level and whether the gate is open.
fn gate<'a>(g: &'a mut Gate, live: Option<(f32, bool)>, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        let (auto, threshold) = (&mut g.auto, &mut g.threshold_db);
        feature(ui, icons::GATE, "Noise gate", "Goes silent when nobody is talking.", &mut g.on, color, |ui| {
            switch_row(ui, auto, color, "Find the level by itself");
            ui.add_enabled_ui(!*auto, |ui| slide(ui, "Opens at", threshold, -80.0..=0.0, color, |v| format!("{v:.0} dB")));
            if let Some((level, open)) = live {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                let t = ((level + 80.0) / 80.0).clamp(0.0, 1.0);
                ui.painter().rect_filled(rect, 3.0, WELL);
                let c = if open && ui.is_enabled() { LIVE } else { FAINT };
                ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * t, 6.0)), 3.0, c);
            }
        })
    })
}

impl App {
    pub(super) fn channel(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId) {
        let target = target_of(id);
        self.channel_head(ui, c, id);
        // It may just have been removed.
        if id != MIC && c.params.channel(id).is_none() {
            return;
        }
        let (_, color) = look(target, &c.params);
        ui.add_space(4.0);
        let tap = self.state.shared.read_tap();
        ScrollArea::vertical().auto_shrink(false).id_salt(id).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            let height = (ui.available_height() * 0.40).clamp(200.0, 340.0);
            let eq = match c.params.channel_mut(id) {
                Some(ch) => &mut ch.strip.eq,
                None => &mut c.params.mic.eq,
            };
            card(ui, |ui| self.equalizer(ui, eq, &tap, color, height));
            if id == MIC {
                self.mic_cards(ui, c, status, color);
            } else {
                self.channel_cards(ui, c, status, id, color);
            }
        });
    }

    fn channel_head(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        let (glyph, color) = look(target_of(id), &c.params);
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            if id == MIC {
                badge(ui.painter(), rect.center(), 44.0, glyph, color);
                ui.add_space(4.0);
                ui.label(RichText::new("Mic").font(strong(24.0)));
            } else {
                self.identity(ui, c, id, rect, glyph, color);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if id != MIC {
                    let more = icon_button(ui, icons::MORE, "More", 34.0);
                    Popup::menu(&more).show(|ui| self.channel_menu(ui, c, id));
                }
                if id == MIC || c.params.channel(id).is_some() {
                    self.preset_menu(ui, c, id);
                }
            });
        });
    }

    /// Icon and name, both of which can be changed right here.
    fn identity(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId, rect: Rect, glyph: &str, color: Color32) {
        let Some(ch) = c.params.channel_mut(id) else { return };
        let r = ui.interact(rect, ui.scope_id().with("identity"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Change icon and colour"));
        let t = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
        badge(ui.painter(), rect.center(), 44.0, glyph, color);
        let pen = rect.right_bottom() - vec2(7.0, 7.0);
        ui.painter().circle(pen, 9.0, RAISED.lerp_to_gamma(HOVER, t), Stroke::new(2.0, BACK));
        icon(ui.painter(), pen, icons::EDIT, 11.0, DIM.lerp_to_gamma(TEXT, t));
        ring(ui, &r, 23.0);
        let r = r.on_hover_text("Change icon and colour");
        Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            menu_heading(ui, "Colour");
            for row in COLORS.chunks(6) {
                ui.horizontal(|ui| {
                    for shade in row {
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        let on = ch.color == *shade;
                        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("Colour {shade:?}")));
                        let grow = if r.hovered() { 1.5 } else { 0.0 };
                        ui.painter().circle_filled(rect.center(), 12.0 + grow, rgb(*shade));
                        if on || r.has_focus() {
                            ui.painter().circle_stroke(rect.center(), 16.0, Stroke::new(2.0, TEXT));
                        }
                        if r.clicked() {
                            ch.color = *shade;
                        }
                    }
                });
            }
            menu_heading(ui, "Icon");
            for row in icons::CHOICES.chunks(6) {
                ui.horizontal(|ui| {
                    for (key, name, glyph) in row {
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        let on = ch.icon == *key;
                        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *name));
                        let fill = if on { rgb(ch.color) } else { surface(ui, &r, Color32::TRANSPARENT) };
                        ui.painter().rect_filled(rect, 8.0, fill);
                        super::icon(ui.painter(), rect.center(), glyph, 20.0, if on { ink_on(fill) } else { TEXT });
                        ring(ui, &r, 8.0);
                        if r.on_hover_text(*name).clicked() {
                            ch.icon = key.to_string();
                        }
                    }
                });
            }
        });

        ui.add_space(2.0);
        let field = ui.scope_id().with(("name", id));
        let editing = ui.memory(|m| m.has_focus(field));
        let g = ui.painter().layout_no_wrap(ch.name.clone(), strong(24.0), TEXT);
        let width = (g.size().x + 30.0).clamp(120.0, (ui.available_width() - 330.0).max(140.0));
        let edit = TextEdit::singleline(&mut ch.name)
            .id(field)
            .font(strong(24.0))
            .char_limit(32)
            .desired_width(width)
            .frame(Frame::new().fill(if editing { WELL } else { Color32::TRANSPARENT }).corner_radius(8.0).inner_margin(Margin::symmetric(8, 4)));
        let r = ui.add(edit);
        if r.hovered() && !editing {
            ui.painter().rect_stroke(r.rect, 8.0, Stroke::new(1.0, EDGE), StrokeKind::Inside);
        }
        if std::mem::take(&mut self.naming) {
            r.request_focus();
            let mut s = text_edit::TextEditState::load(ui.ctx(), field).unwrap_or_default();
            let all = text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(ch.name.chars().count()));
            s.cursor.set_char_range(Some(all));
            s.store(ui.ctx(), field);
        }
        if r.lost_focus() && ch.name.trim().is_empty() {
            ch.name = "Channel".into();
        }
        r.on_hover_text("Click to rename");
    }

    fn equalizer(&mut self, ui: &mut Ui, eq: &mut Eq, tap: &[f32], color: Color32, height: f32) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::EQUALIZER).font(symbol(20.0)).color(if eq.on { color } else { DIM }));
            ui.label(RichText::new("Equalizer").font(strong(15.5)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                switch(ui, &mut eq.on, color, "Equalizer");
                ui.label(RichText::new("Drag the dots. Scroll to make them wider or narrower.").size(13.0).color(FAINT));
            });
        });
        self.eq.show(ui, eq, tap, color, height);
        self.eq.band_row(ui, eq, color);
        hairline(ui);
        let before = (eq.bass, eq.voice, eq.treble);
        ui.spacing_mut().item_spacing.x = 28.0;
        ui.columns(3, |cols| {
            cols.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = 8.0);
            slide(&mut cols[0], "Bass", &mut eq.bass, -12.0..=12.0, color, decibels);
            slide(&mut cols[1], "Voice", &mut eq.voice, -12.0..=12.0, color, decibels);
            slide(&mut cols[2], "Treble", &mut eq.treble, -12.0..=12.0, color, decibels);
        });
        if before != (eq.bass, eq.voice, eq.treble) {
            eq.preset = "Custom".into();
        }
    }

    fn channel_cards(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId, color: Color32) {
        let n = columns(ui);
        let Some(ch) = c.params.channel_mut(id) else { return };
        let s = &mut ch.strip;
        let sp = &mut s.spatial;
        let (level, boost) = (&mut s.monitor, &mut s.boost_db);
        grid(ui, "effects", n, vec![
            Box::new(move |ui| {
                heading(ui, icons::SOUND, "Volume", "Boost adds loudness; a limiter keeps it from clipping.", color, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::hover());
                    let tip = if level.mute { "Unmute" } else { "Mute" };
                    let glyph = if level.mute { icons::MUTED } else { icons::SOUND };
                    if console_key(ui, rect, ui.scope_id().with("mute"), glyph, level.mute.then_some(MUTE), tip).clicked() {
                        level.mute = !level.mute;
                    }
                });
                ui.add_space(2.0);
                slide(ui, "Volume", &mut level.level, 0.0..=1.0, color, percent);
                slide(ui, "Boost", boost, 0.0..=12.0, color, decibels);
            }),
            Box::new(move |ui| {
                feature(ui, icons::SPATIAL, "Spatial audio", "Surround sound for headphones.", &mut sp.on, color, |ui| {
                    slide(ui, "Immersion", &mut sp.immersion, 0.0..=1.0, color, percent);
                    slide(ui, "Distance", &mut sp.distance, 0.0..=1.0, color, percent);
                })
            }),
            smart(&mut s.smart, color),
            compressor(&mut s.compressor, color),
            noise(&mut s.denoise, "Cleans up other people's mics. Not for music.", color),
            gate(&mut s.gate, None, color),
        ]);
        self.card_card(ui, c, status, CardKey::Channel(id), color);
        self.shortcut_card(ui, c, status, Target::Channel(id), color);
    }

    /// One of our own sound devices, on the page of what it belongs to.
    fn card_card(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, key: CardKey, color: Color32) {
        let hint = match key {
            CardKey::Channel(_) => "Its own output in Windows. Choose it in an app, and that app always plays into this channel.",
            _ => "Your treated voice as a microphone in Windows. Choose it in Discord, OBS and games.",
        };
        let mut on = card_wanted(c, key);
        let mut ask = None;
        card(ui, |ui| {
            heading(ui, icons::CARD, "Own sound device", hint, if on { color } else { DIM }, |ui| {
                ui.add_enabled_ui(c.cards.on, |ui| switch(ui, &mut on, color, "Own sound device"));
            });
            if !on && c.cards.on {
                return;
            }
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                card_line(ui, c, status, key);
                let there = status.cards.get(&key) == Some(&CardState::On);
                let Some(id) = status.card_ids.get(&key).filter(|_| there) else { return };
                let default = if key.records() { &status.default_input } else { &status.default_output };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if default.as_ref() == Some(id) {
                        ui.label(RichText::new("It's the Windows default until the mixer stops.").size(13.0).color(DIM));
                        ui.label(RichText::new(icons::CHECK).font(symbol(15.0)).color(LIVE));
                    } else if button(ui, icons::CHECK, "Make it the Windows default", Look::Plain).clicked() {
                        ask = Some(id.clone());
                    }
                });
            });
        });
        if on != card_wanted(c, key) {
            c.want_card(key, on);
        }
        if let Some(id) = ask {
            c.cards.chosen.insert(id.clone());
            self.make_default(ui, &id);
        }
    }

    fn shortcut_card(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, target: Target, color: Color32) {
        card(ui, |ui| {
            heading(ui, icons::KEYS, "Keyboard shortcuts", "These work while you're in a game. Hold the volume keys to keep going.", color, |_| {});
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 2.0 * GAP) / 3.0;
                ui.spacing_mut().item_spacing.x = GAP;
                for (label, action) in [("Mute", Action::Mute(target)), ("Volume up", Action::Up(target)), ("Volume down", Action::Down(target))] {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(RichText::new(label).size(13.0).color(DIM));
                        self.key_button(ui, c, status, action, w);
                    });
                }
            });
        });
    }

    fn mic_cards(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, color: Color32) {
        let read = |v: &std::sync::atomic::AtomicU32| f32::from_bits(v.load(Relaxed));
        let shared = &self.state.shared;
        let live = (read(&shared.gate_level), shared.gate_open.load(Relaxed));
        let (whine, ceiling) = (read(&shared.whine), read(&shared.howl_ceiling));
        let (d, m) = (&mut c.devices, &mut c.params.mic);
        let n = columns(ui);
        let (mic, mic_out, gain, out) = (&mut d.mic, &mut d.mic_out, &mut m.gain_db, &mut m.out);
        let (background, impact) = (&mut m.background, &mut m.impact);
        let (dewhine, sidetone) = (&mut m.dewhine, &mut m.sidetone);
        grid(ui, "mic", n, vec![
            Box::new(move |ui| {
                heading(ui, icons::MIC, "Input", "The microphone you speak into.", color, |_| {});
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::MIC, title: None, none: "None" }, mic, &status.inputs);
                slide(ui, "Gain", gain, -20.0..=20.0, color, decibels);
            }),
            Box::new(move |ui| {
                heading(ui, icons::SEND, "Send to apps", "Only needed without SiR Mic: a virtual cable that apps use as their microphone.", color, |_| {});
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::SEND, title: None, none: "Not sent" }, mic_out, &status.outputs);
                slide(ui, "Volume", &mut out.level, 0.0..=1.0, color, percent);
            }),
            Box::new(move |ui| {
                feature(ui, icons::WHINE, "Whine filter", "Takes out the steady high tone some USB microphones pick up from the PC.", dewhine, color, |ui| {
                    // About -70 dB, below which nobody hears it.
                    let text = if whine > 0.0003 { "Removing a whine right now." } else { "No whine at the moment." };
                    ui.label(RichText::new(text).size(13.0).color(if whine > 0.0003 { LIVE } else { DIM }));
                })
            }),
            noise(&mut m.denoise, "Keeps your voice and removes everything else.", color),
            Box::new(move |ui| {
                heading(ui, icons::REDUCE, "Noise reduction", "A lighter touch than AI noise cancellation.", color, |_| {});
                for (t, label) in [(background, "Fans and hum"), (impact, "Keyboard and mouse clicks")] {
                    switch_row(ui, &mut t.on, color, label);
                    ui.add_enabled_ui(t.on, |ui| slide(ui, "Strength", &mut t.amount, 0.0..=1.0, color, percent));
                }
            }),
            gate(&mut m.gate, Some(live), color),
            compressor(&mut m.compressor, color),
            smart(&mut m.smart, color),
            Box::new(move |ui| {
                feature(ui, icons::EAR, "Hear yourself", "Plays your voice in your headphones.", &mut sidetone.on, color, |ui| {
                    slide(ui, "Volume", &mut sidetone.amount, 0.0..=1.0, color, percent);
                });
                let warning = if sidetone.on && ceiling < 0.99 {
                    "Turned down for now, because it started to howl. The mic can hear your speakers."
                } else if status.speakers {
                    "Your output looks like speakers. The mic would hear them and could start to howl, so use this with headphones."
                } else {
                    return;
                };
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(icons::WARN).font(symbol(16.0)).color(theme::WARN));
                    ui.add(Label::new(RichText::new(warning).size(13.0).color(theme::WARN)).wrap().halign(Align::Min));
                });
            }),
        ]);
        self.card_card(ui, c, status, CardKey::Mic, color);
        self.shortcut_card(ui, c, status, Target::Mic, color);
    }

    // ---- presets ----

    fn preset_menu(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        let mic = id == MIC;
        let kind = match id {
            MIC => Kind::Mic,
            CHAT => Kind::Chat,
            MEDIA => Kind::Media,
            _ => Kind::Game,
        };
        let fits = |p: &Preset| p.kind.is_mic() == mic;
        let mut chosen: Option<Preset> = None;
        let mut remove = None;
        let mut notice = None;
        let presets = &mut c.presets;
        let eq = match c.params.channels.iter_mut().find(|ch| ch.id == id) {
            Some(ch) => &mut ch.strip.eq,
            None => &mut c.params.mic.eq,
        };
        let share = icon_button(ui, icons::SHARE, "Save or share these settings", 34.0);
        Popup::menu(&share).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(290.0);
            let entry = |ui: &mut Ui, text: &mut String, hint: &str, glyph: &str, label: &str| {
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 106.0;
                    ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(w).margin(Margin::symmetric(8, 7)));
                    ui.add_enabled_ui(!text.trim().is_empty(), |ui| wide_button(ui, glyph, label, Look::Plain, 32.0).clicked()).inner
                })
                .inner
            };
            menu_heading(ui, "Save as a preset");
            if self.preset_name.chars().count() > 40 {
                self.preset_name = self.preset_name.chars().take(40).collect();
            }
            if entry(ui, &mut self.preset_name, "Name", icons::SAVE, "Save") {
                let name = std::mem::take(&mut self.preset_name).trim().to_string();
                eq.preset = name.clone();
                presets.retain(|p| !(fits(p) && p.name == name));
                presets.push(Preset { name: name.clone(), kind, eq: eq.clone() });
                notice = Some((icons::SAVE, format!("Saved {name}")));
                ui.close();
            }
            menu_heading(ui, "Share");
            if wide_button(ui, icons::COPY, "Copy as text", Look::Plain, 32.0).clicked() {
                let p = Preset { name: eq.preset.clone(), kind, eq: eq.clone() };
                ui.ctx().copy_text(presets::to_text(&p));
                notice = Some((icons::COPY, "Copied. Paste it anywhere.".to_string()));
                ui.close();
            }
            if entry(ui, &mut self.preset_import, "Paste a shared preset", icons::PASTE, "Add") {
                match presets::from_text(&self.preset_import, kind) {
                    Some(p) => {
                        presets.retain(|o| !(fits(o) && o.name == p.name));
                        presets.push(p.clone());
                        notice = Some((icons::CHECK, format!("Added {}", p.name)));
                        chosen = Some(p);
                        self.preset_import.clear();
                        ui.close();
                    }
                    None => notice = Some((icons::INFO, "That text isn't a SiR Audio preset.".into())),
                }
            }
        });
        let w = 220.0f32.min(ui.available_width());
        let r = field(ui, w, icons::PRESET, Some("Preset"), &eq.preset, DIM);
        Popup::menu(&r).show(|ui| {
            menu_fit(ui, w - 16.0, presets.iter().map(|p| p.name.as_str()));
            ScrollArea::vertical().max_height(440.0).show(ui, |ui| {
                if presets.iter().any(fits) {
                    menu_heading(ui, "Yours");
                }
                for p in presets.iter().filter(|p| fits(p)) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let w = ui.available_width().max(200.0);
                        ui.allocate_ui(vec2(w - 32.0, 32.0), |ui| {
                            if menu_row(ui, icons::PRESET, &p.name, eq.preset == p.name).clicked() {
                                chosen = Some(p.clone());
                            }
                        });
                        if icon_button(ui, icons::REMOVE, "Delete this preset", 30.0).clicked() {
                            remove = Some(p.name.clone());
                        }
                    });
                }
                let kinds: &[Kind] = if mic { &[Kind::Mic] } else { &[Kind::Game, Kind::Media, Kind::Chat] };
                for (i, k) in kinds.iter().enumerate() {
                    menu_heading(ui, k.label());
                    // "Flat" once is enough.
                    for p in presets::built_in(*k).into_iter().skip((i > 0) as usize) {
                        if menu_row(ui, icons::EQUALIZER, &p.name, eq.preset == p.name).clicked() {
                            chosen = Some(p);
                        }
                    }
                }
            });
        });
        if let Some(p) = chosen {
            *eq = p.eq;
            eq.preset = p.name;
        }
        if let Some(name) = remove {
            presets.retain(|p| !(fits(p) && p.name == name));
        }
        if let Some((glyph, text)) = notice {
            self.say(ui, glyph, text);
        }
    }
}

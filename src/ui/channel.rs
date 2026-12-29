//! The page of one channel, or of the mic: equalizer, effects, shortcuts.
use super::*;
use crate::presets::{self, Kind, Preset};

pub(super) fn columns(ui: &Ui) -> usize {
    if ui.available_width() >= 1080.0 { 3 } else { 2 }
}

fn noise<'a>(t: &'a mut Toggle, hint: &'a str, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::DENOISE, "AI noise cancellation", hint, &mut t.on, color, |ui| {
            slide(ui, "Strength", &mut t.amount, range::PART, color, percent);
        })
    })
}

pub(super) fn compressor<'a>(t: &'a mut Toggle, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::COMPRESS, "Compressor", "Evens out shouting and whispering.", &mut t.on, color, |ui| {
            slide(ui, "Strength", &mut t.amount, range::PART, color, percent);
        })
    })
}

pub(super) fn smart<'a>(s: &'a mut Smart, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        feature(ui, icons::SMART, "Smart volume", "Brings quiet and loud moments closer together.", &mut s.on, color, |ui| {
            let w = ui.available_width();
            segments(ui, &mut s.mode, &[(0, "", "Quiet"), (1, "", "Balanced"), (2, "", "Loud")], w, color);
        })
    })
}

/// `live` is the current mic level and whether the gate is open.
pub(super) fn gate<'a>(g: &'a mut Gate, live: Option<(f32, bool)>, color: Color32) -> Card<'a> {
    Box::new(move |ui| {
        let (auto, threshold) = (&mut g.auto, &mut g.threshold_db);
        let (attack, hold, release) = (&mut g.attack_ms, &mut g.hold_ms, &mut g.release_ms);
        feature(ui, icons::GATE, "Noise gate", "Goes silent below a certain loudness. Also shuts out quieter voices in the room, which the AI keeps.", &mut g.on, color, |ui| {
            switch_row(ui, auto, color, "Find the level by itself");
            ui.add_enabled_ui(!*auto, |ui| slide(ui, "Opens at", threshold, range::OPENS_AT, color, |v| format!("{v:.0} dB")));
            let ms = |v: f32| format!("{v:.0} ms");
            slide(ui, "Attack", attack, range::ATTACK, color, ms);
            slide(ui, "Hold", hold, range::HOLD, color, ms);
            slide(ui, "Release", release, range::RELEASE, color, ms);
            if let Some((level, open)) = live {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                let t = ((level + 80.0) / 80.0).clamp(0.0, 1.0);
                ui.painter().rect_filled(rect, 3.0, pal().well);
                let c = if open && ui.is_enabled() { pal().live } else { pal().faint };
                ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * t, 6.0)), 3.0, c);
            }
        })
    })
}

/// AI noise cancellation for your own mic, with everything there is to set.
pub(super) fn clean_voice(ui: &mut Ui, d: &mut Denoise, color: Color32) {
    let (mut on, was) = (d.on, *d);
    feature(ui, icons::DENOISE, "AI noise cancellation", "Keeps your voice and removes everything else. It can't tell your voice from others, so for people talking in the room, add the noise gate.", &mut on, color, |ui| {
        let chosen = Denoise::PRESETS.iter().position(|p| Denoise { on: was.on, ..p.1 } == was).unwrap_or(9);
        let mut now = chosen;
        ui.horizontal(|ui| {
            let names: Vec<_> = Denoise::PRESETS.iter().enumerate().map(|(i, p)| (i, "", p.0)).collect();
            segments(ui, &mut now, &names, (ui.available_width() - 110.0).min(480.0), color);
            if button(ui, icons::UNDO, "Reset", Look::Plain).on_hover_text("Back to Balanced, the standard.").clicked() {
                now = 2;
            }
        });
        if now != chosen {
            *d = Denoise::PRESETS[now].1;
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.x = 28.0;
        ui.columns(2, |cols| {
            for c in cols.iter_mut() {
                c.spacing_mut().item_spacing = vec2(8.0, 6.0);
            }
            let ui = &mut cols[0];
            let w = ui.available_width();
            segments(ui, &mut d.engine, &[(Engine::Strong, "", "Strong engine"), (Engine::Light, "", "Light engine")], w, color);
            caption(ui, match d.engine {
                Engine::Strong => "Removes key clicks too. Uses more processor, and your voice arrives 20 ms later than with Light. If there is a loud hum, your voice gets quieter; try Light then.",
                Engine::Light => "Uses the least processor and is the quickest, but lets key clicks through.",
            });
            switch_row(ui, &mut d.cleanup, color, "Extra cleanup");
            caption(ui, "A second pass for what's left of fans and hiss. Your voice can sound a little thinner.");
            switch_row(ui, &mut d.smooth, color, "Keep my voice smooth");
            caption(ui, "Fills the short gaps that loud key presses and knocks would tear into your voice. Keys can be faintly heard under a word, but not between words. Your voice arrives 5 ms later.");
            let ui = &mut cols[1];
            slide(ui, "Strength", &mut d.amount, range::PART, color, percent);
            let most = -20.0 * (1.0 - d.amount).max(1e-6).log10();
            caption(ui, &if d.amount >= 0.995 { "No limit: nothing of the original sound is mixed back in.".to_string() } else { format!("Noise gets at most {most:.0} dB quieter, because some of the original sound stays in.") });
            slide(ui, "Voice detection", &mut d.voice, range::PART, color, |v| if v < 0.005 { "Off".into() } else { percent(v) });
            caption(ui, "Closes the mic while nobody speaks. Higher is stricter; too high cuts off quiet words.");
            ui.add_enabled_ui(d.voice >= 0.005, |ui| slide(ui, "Stay open for", &mut d.hold_ms, range::STAY_OPEN, color, |v| format!("{v:.0} ms")));
        });
    });
    d.on = on;
}

/// The quality of one of our devices, or with `None` of all that have none of
/// their own.
pub(super) fn format_pick(ui: &mut Ui, c: &mut Config, key: Option<CardKey>, width: f32) {
    let own = key.and_then(|k| c.cards.formats.iter().find(|f| f.0 == k)).map(|f| f.1);
    let all = c.cards.format;
    let now = own.unwrap_or(all);
    let text = if key.is_some() && own.is_none() { format!("{} (as all)", now.name()) } else { now.name() };
    let r = field(ui, width, icons::QUALITY, None, &text, if own.is_some() || key.is_none() { pal().text } else { pal().dim });
    let mut new = None;
    Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menu_fit(ui, width.max(210.0), []);
        if key.is_some() && menu_row(ui, icons::UNDO, &format!("As all: {}", all.name()), own.is_none()).clicked() {
            new = Some(None);
        }
        menu_heading(ui, "Bit depth");
        for bits in Format::BITS {
            if menu_row(ui, icons::QUALITY, &format!("{bits}-bit"), now.bits == bits).clicked() {
                new = Some(Some(Format { bits, ..now }));
            }
        }
        menu_heading(ui, "Sample rate");
        for rate in Format::rates(key.is_some_and(CardKey::records)) {
            if menu_row(ui, icons::QUALITY, &Format::rate_name(rate), now.rate == rate).clicked() {
                new = Some(Some(Format { rate, ..now }));
            }
        }
    });
    match (key, new) {
        (Some(key), Some(f)) => c.cards.set_format(key, f),
        (None, Some(Some(f))) => c.cards.format = f,
        _ => {}
    }
}

impl App {
    pub(super) fn channel(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId) {
        self.channel_head(ui, c, id);
        // It may just have been removed.
        let voice = c.params.voice(id).is_some();
        if id != MIC && !voice && c.params.channel(id).is_none() {
            return;
        }
        let target = target_of(&c.params, id);
        let (_, color) = look(target, &c.params);
        ui.add_space(4.0);
        let tap = self.state.shared.read_tap();
        ScrollArea::vertical().auto_shrink(false).id_salt(id).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            let height = (ui.available_height() * 0.40).clamp(200.0, 340.0);
            if voice {
                self.voice_top(ui, c, status, id, color);
            }
            card(ui, |ui| self.equalizer(ui, eq_of(&mut c.params, id), &tap, color, height));
            if voice {
                self.voice_cards(ui, c, status, id, color);
            } else if id == MIC {
                self.mic_cards(ui, c, status, color);
            } else {
                self.channel_cards(ui, c, status, id, color);
            }
        });
    }

    fn channel_head(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        let (glyph, color) = look(target_of(&c.params, id), &c.params);
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            if id == MIC {
                face(ui, rect, &mut c.params.mic_mark, glyph, color, true);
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
                if id == MIC || c.params.channel(id).is_some() || c.params.voice(id).is_some() {
                    self.preset_menu(ui, c, id);
                }
            });
        });
    }

    /// Icon and name, both of which can be changed right here.
    fn identity(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId, rect: Rect, glyph: &str, color: Color32) {
        let p = &mut c.params;
        let (name, icon, shade, usual) = match p.voices.iter().position(|v| v.id == id) {
            Some(i) => {
                let v = &mut p.voices[i];
                (&mut v.name, &mut v.icon, &mut v.color, "Voice")
            }
            None => {
                let Some(ch) = p.channel_mut(id) else { return };
                (&mut ch.name, &mut ch.icon, &mut ch.color, "Channel")
            }
        };
        debug_assert!((icons::channel(icon), rgb(*shade)) == (glyph, color));
        self.face_and_name(ui, ("name", id), rect, (name, icon, shade), usual);
    }

    /// The round mark and the name of anything that has both. `usual` is what it
    /// is called if the name is left empty.
    pub(super) fn face_and_name(&mut self, ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, rect: Rect, (name, icon, shade): (&mut String, &mut String, &mut [u8; 3]), usual: &str) {
        let (glyph, color) = (icons::channel(icon), rgb(*shade));
        let mut m = Mark { icon: Some(icon.clone()), color: Some(*shade) };
        face(ui, rect, &mut m, glyph, color, false);
        (*icon, *shade) = (m.icon.unwrap_or_default(), m.color.unwrap_or(*shade));

        ui.add_space(2.0);
        let field = Id::unique(("named", key));
        let editing = ui.memory(|m| m.has_focus(field));
        let g = ui.painter().layout_no_wrap(name.clone(), strong(24.0), pal().text);
        let width = (g.size().x + 30.0).clamp(120.0, (ui.available_width() - 330.0).max(140.0));
        let edit = TextEdit::singleline(name)
            .id(field)
            .font(strong(24.0))
            .char_limit(40)
            .desired_width(width)
            .frame(Frame::new().fill(if editing { pal().well } else { Color32::TRANSPARENT }).corner_radius(rd(8.0)).inner_margin(Margin::symmetric(8, 4)));
        let r = ui.add(edit);
        if r.hovered() && !editing {
            ui.painter().rect_stroke(r.rect, rd(8.0), Stroke::new(1.0, pal().edge), StrokeKind::Inside);
        }
        if std::mem::take(&mut self.naming) {
            r.request_focus();
            let mut s = text_edit::TextEditState::load(ui.ctx(), field).unwrap_or_default();
            let all = text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(name.chars().count()));
            s.cursor.set_char_range(Some(all));
            s.store(ui.ctx(), field);
        }
        if r.lost_focus() && name.trim().is_empty() {
            *name = usual.into();
        }
        r.on_hover_text("Click to rename");
    }

    fn equalizer(&mut self, ui: &mut Ui, eq: &mut Eq, tap: &[f32], color: Color32, height: f32) {
        ui.horizontal(|ui| {
            glyph(ui, icons::EQUALIZER, 20.0, if eq.on { color } else { pal().dim });
            ui.label(RichText::new("Equalizer").font(strong(15.5)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                switch(ui, &mut eq.on, color, "Equalizer");
                let mut advanced = eq.advanced;
                segments(ui, &mut advanced, &[(false, "", "Basic"), (true, "", "Advanced")], 190.0, color);
                eq.choose(advanced);
                let hint = if eq.advanced { "32 bands. The 10 of Basic are kept." } else { "Drag the dots. Scroll to make them wider or narrower." };
                ui.add(Label::new(RichText::new(hint).size(13.0).color(pal().faint)).truncate());
            });
        });
        self.eq.show(ui, eq, tap, color, height);
        self.eq.band_row(ui, eq, color);
        self.eq.room(ui, eq, color);
        if eq.advanced {
            return;
        }
        hairline(ui);
        let before = (eq.bass, eq.voice, eq.treble);
        ui.spacing_mut().item_spacing.x = 28.0;
        ui.columns(3, |cols| {
            cols.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = 8.0);
            slide(&mut cols[0], "Bass", &mut eq.bass, range::QUICK, color, decibels);
            slide(&mut cols[1], "Voice", &mut eq.voice, range::QUICK, color, decibels);
            slide(&mut cols[2], "Treble", &mut eq.treble, range::QUICK, color, decibels);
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
                    if console_key(ui, rect, ui.scope_id().with("mute"), glyph, level.mute.then_some(pal().mute), tip).clicked() {
                        level.mute = !level.mute;
                    }
                });
                ui.add_space(2.0);
                slide(ui, "Volume", &mut level.level, range::PART, color, percent);
                slide(ui, "Boost", boost, range::BOOST, color, decibels);
            }),
            Box::new(move |ui| {
                feature(ui, icons::SPATIAL, "Spatial audio", "Surround sound for headphones.", &mut sp.on, color, |ui| {
                    slide(ui, "Immersion", &mut sp.immersion, range::PART, color, percent);
                    slide(ui, "Distance", &mut sp.distance, range::PART, color, percent);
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
    pub(super) fn card_card(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, key: CardKey, color: Color32) {
        let hint = match key {
            CardKey::Channel(_) => "Its own output in Windows. Choose it in an app, and that app always plays into this channel.",
            CardKey::Return(_) => "An output in Windows that goes only into this mic. Choose it in the voice changer. You don't hear it unless \u{201c}Hear yourself\u{201d} is on.",
            CardKey::Voice(_) => "What apps choose as their microphone to use this one.",
            _ => "Your treated voice as a microphone in Windows. Choose it in Discord, OBS and games.",
        };
        let on = card_wanted(c, key);
        let mut switched = None;
        card(ui, |ui| {
            heading(ui, icons::CARD, if let CardKey::Return(_) = key { "Its output for a voice changer" } else { "Own sound device" }, hint, if on { color } else { pal().dim }, |ui| {
                // Channels can't work without theirs.
                if key == CardKey::Mic {
                    // No switch: this is no effect, and nobody should turn it
                    // off while meaning to.
                    let (label, look) = if on { ("Turn off\u{2026}", Look::Quiet) } else { ("Turn it on", Look::Main) };
                    if ui.add_enabled_ui(c.cards.on, |ui| button(ui, if on { "" } else { icons::POWER }, label, look)).inner.clicked() {
                        switched = Some(!on);
                    }
                }
            });
            if !on && c.cards.on {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    glyph(ui, icons::WARN, 15.0, pal().warn);
                    ui.label(RichText::new("SiR Mic is turned off, so no app can choose it.").size(13.5).color(pal().warn));
                });
                return;
            }
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                let there = status.cards.get(&key) == Some(&CardState::On);
                let default = if key.records() { &status.default_input } else { &status.default_output };
                let is_default = there && default.is_some() && default.as_ref() == status.card_ids.get(&key);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if is_default {
                        ui.label(RichText::new("The Windows default for now").size(13.0).color(pal().dim));
                        glyph(ui, icons::CHECK, 15.0, pal().live);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| card_line(ui, c, status, key));
                });
            });
            if c.cards.on {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Quality").color(pal().dim));
                    format_pick(ui, c, Some(key), 230.0);
                });
            }
        });
        if let Some(on) = switched {
            self.switch_card(c, key, on);
        }
    }

    pub(super) fn shortcut_card(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, target: Target, color: Color32) {
        card(ui, |ui| {
            heading(ui, icons::KEYS, "Keyboard shortcuts", "These work while you're in a game. Hold the volume keys to keep going.", color, |_| {});
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 2.0 * gap()) / 3.0;
                ui.spacing_mut().item_spacing.x = gap();
                for (label, action) in [("Mute", Action::Mute(target)), ("Volume up", Action::Up(target)), ("Volume down", Action::Down(target))] {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(RichText::new(label).size(13.0).color(pal().dim));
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
        let m = &mut c.params.mic;
        card(ui, |ui| clean_voice(ui, &mut m.denoise, color));
        self.disguise_card(ui, c, Target::Mic, color);
        let (d, m) = (&mut c.devices, &mut c.params.mic);
        let n = columns(ui);
        let (mic, mic_out, gain, out) = (&mut d.mic, &mut d.mic_out, &mut m.gain_db, &mut m.out);
        let (background, impact) = (&mut m.background, &mut m.impact);
        let sidetone = &mut m.sidetone;
        grid(ui, "mic", n, vec![
            Box::new(move |ui| {
                heading(ui, icons::MIC, "Input", "The microphone you speak into.", color, |_| {});
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::MIC, title: None, none: "None" }, mic, &status.inputs);
                slide(ui, "Gain", gain, range::GAIN, color, decibels);
            }),
            Box::new(move |ui| {
                heading(ui, icons::SEND, "Send to apps", "Only needed without SiR Mic: a virtual cable that apps use as their microphone.", color, |_| {});
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::SEND, title: None, none: "Not sent" }, mic_out, &status.outputs);
                slide(ui, "Volume", &mut out.level, range::PART, color, percent);
            }),
            Box::new(move |ui| {
                heading(ui, icons::REDUCE, "Noise reduction", "Older and simpler than AI noise cancellation. Rarely needed next to it.", color, |_| {});
                for (t, label) in [(background, "Fans and hum"), (impact, "Keyboard and mouse clicks")] {
                    switch_row(ui, &mut t.on, color, label);
                    ui.add_enabled_ui(t.on, |ui| slide(ui, "Strength", &mut t.amount, range::PART, color, percent));
                }
            }),
            gate(&mut m.gate, Some(live), color),
            compressor(&mut m.compressor, color),
            smart(&mut m.smart, color),
            Box::new(move |ui| {
                feature(ui, icons::EAR, "Hear yourself", "Plays your voice in your headphones.", &mut sidetone.on, color, |ui| {
                    slide(ui, "Volume", &mut sidetone.amount, range::PART, color, percent);
                });
            }),
        ]);
        self.card_card(ui, c, status, CardKey::Mic, color);
        self.shortcut_card(ui, c, status, Target::Mic, color);
    }

    // ---- presets ----

    fn preset_menu(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        let mic = id == MIC || c.params.voice(id).is_some();
        let kind = match id {
            _ if mic => Kind::Mic,
            CHAT => Kind::Chat,
            MEDIA => Kind::Media,
            _ => Kind::Game,
        };
        let fits = |p: &Preset| p.kind.is_mic() == mic;
        let mut chosen: Option<Preset> = None;
        let mut remove = None;
        let mut notice = None;
        let presets = &mut c.presets;
        let eq = eq_of(&mut c.params, id);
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
        let r = field(ui, w, icons::PRESET, Some("Preset"), &eq.preset, pal().dim);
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
            eq.load(Eq { preset: p.name, ..p.eq });
        }
        if let Some(name) = remove {
            presets.retain(|p| !(fits(p) && p.name == name));
        }
        if let Some((glyph, text)) = notice {
            self.say(ui, glyph, text);
        }
    }
}

/// The round mark with a pencil on it, which opens the choice of colours and icons.
fn face(ui: &mut Ui, rect: Rect, m: &mut Mark, glyph: &str, color: Color32, own: bool) {
    let r = ui.interact(rect, ui.scope_id().with("identity"), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Change icon and colour"));
    let t = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
    badge(ui.painter(), rect.center(), 44.0, glyph, color);
    let pen = rect.right_bottom() - vec2(7.0, 7.0);
    ui.painter().circle(pen, 9.0, pal().raised.lerp_to_gamma(pal().hover, t), Stroke::new(2.0, pal().back));
    icon(ui.painter(), pen, icons::EDIT, 11.0, pal().dim.lerp_to_gamma(pal().text, t));
    ring(ui, &r, 23.0);
    let r = r.on_hover_text("Change icon and colour");
    Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| face_menu(ui, m, glyph, color, own));
}

/// Colours and icons to choose from. `own` adds a way back to the theme's.
pub(super) fn face_menu(ui: &mut Ui, m: &mut Mark, glyph: &str, color: Color32, own: bool) {
    ui.set_max_width(234.0);
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    menu_heading(ui, "Colour");
    for row in COLORS.chunks(6) {
        ui.horizontal(|ui| {
            for shade in row {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                let on = m.color == Some(*shade);
                r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("Colour {shade:?}")));
                let grow = if r.hovered() { 1.5 } else { 0.0 };
                ui.painter().circle_filled(rect.center(), 12.0 + grow, rgb(*shade));
                if on || r.has_focus() {
                    ui.painter().circle_stroke(rect.center(), 16.0, Stroke::new(2.0, pal().text));
                }
                if r.clicked() {
                    m.color = Some(*shade);
                }
            }
        });
    }
    menu_heading(ui, "Icon");
    for row in icons::CHOICES.chunks(9) {
        ui.horizontal(|ui| {
            for (key, name, sign) in row {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                let on = glyph == *sign;
                r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *name));
                let fill = if on { color } else { surface(ui, &r, Color32::TRANSPARENT) };
                ui.painter().rect_filled(rect, rd(8.0), fill);
                icon(ui.painter(), rect.center(), sign, 20.0, if on { ink_on(fill) } else { pal().text });
                ring(ui, &r, 8.0);
                if r.on_hover_text(*name).clicked() {
                    m.icon = Some(key.to_string());
                }
            }
        });
    }
    if own && *m != Mark::default() && menu_row(ui, icons::UNDO, "Use the usual ones again", false).clicked() {
        *m = Mark::default();
    }
}

//! Added mics: choosing what one is made from, setting up a voice changer, and
//! the parts of a mic's page that only added ones have.
use super::channel::*;
use super::mixer::app_name;
use super::*;

/// Why a mic's own output is shut, and what to do about it.
pub fn loop_text(exe: &str, device: &str) -> String {
    let app = app_name(exe);
    format!("{app} records from {device} and plays into it, so it would hear itself, louder and louder. Its sound is left out until you choose another microphone in {app}, such as SiR Mic.")
}

/// What a source is called.
pub fn source_name(from: &Source, c: &Config) -> String {
    match from {
        Source::Sir => "SiR Mic, with its effects".into(),
        Source::Raw => match &c.devices.mic {
            Some(m) => format!("Your mic, untouched ({})", m.name),
            None => "Your mic, untouched".into(),
        },
        Source::Own => "What a voice changer plays into it".into(),
        Source::Mic(id) => c.params.voice(*id).map_or("A mic that is gone".into(), |v| format!("SiR {}", v.name)),
        Source::Device(d) => d.name.clone(),
    }
}

pub fn source_glyph(from: &Source) -> &'static str {
    match from {
        Source::Sir | Source::Raw => icons::MIC,
        Source::Own => icons::CHANGER,
        Source::Mic(_) => icons::VOICE,
        Source::Device(_) => icons::SEND,
    }
}

/// Everything that a mic could be made from, with the reason if it can't.
pub fn choices(c: &Config, status: &Status, id: ChannelId) -> Vec<(Source, Option<&'static str>)> {
    let own = c.devices.mic.as_ref().map(|m| &m.id);
    let others = c.params.voices.iter().filter(|v| v.id != id).map(|v| Source::Mic(v.id));
    let inputs = status.inputs.iter().filter(|d| Some(&d.id) != own).map(|d| Source::Device(d.clone()));
    let used: Vec<_> = c.params.voice(id).into_iter().flat_map(|v| &v.feeds).map(|f| f.from.key()).collect();
    [Source::Sir, Source::Raw, Source::Own].into_iter().chain(others).chain(inputs)
        .filter(|s| !used.contains(&s.key()))
        .map(|s| {
            let why = c.params.feed_problem(id, &s);
            (s, why)
        })
        .collect()
}

/// One numbered line of instructions, with a tick once it is done.
fn step(ui: &mut Ui, n: usize, done: bool, color: Color32, text: &str, now: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
        let fill = if done { pal().live } else { color };
        ui.painter().circle_filled(rect.center(), 12.0, fill.gamma_multiply(0.2));
        if done {
            icon(ui.painter(), rect.center(), icons::CHECK, 15.0, pal().live);
        } else {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, n, strong(13.5), pal().text);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(Label::new(text).wrap());
            if !now.is_empty() {
                ui.add(Label::new(RichText::new(now).size(13.0).color(if done { pal().live } else { pal().dim })).wrap());
            }
        });
    });
}

fn names<'a>(list: impl Iterator<Item = &'a String>) -> String {
    list.map(|e| app_name(e)).collect::<Vec<_>>().join(", ")
}

impl App {
    fn add_voice(&mut self, ui: &Ui, c: &mut Config, name: &str, from: Source, changer: bool) {
        match c.params.add_voice(name, from) {
            Some(id) => {
                if let Some(v) = c.params.voice_mut(id) {
                    v.changer = changer;
                    if changer {
                        v.icon = "mask".into();
                    }
                }
                self.page = Page::Channel(id);
                self.naming = true;
            }
            None => self.say(ui, icons::INFO, format!("{MAX_MICS} added mics is the most there can be.")),
        }
    }

    /// The page that asks what the new mic is for.
    pub(super) fn new_mic(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            if icon_button(ui, icons::LEFT, "Back to the mixer", 34.0).clicked() {
                self.page = Page::Mixer;
            }
            ui.label(RichText::new("Add a mic").font(strong(24.0)));
        });
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            if !c.own_devices(&status.driver) {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        glyph(ui, icons::WARN, 18.0, pal().warn);
                        ui.add(Label::new(RichText::new("Apps can't see an added mic yet, because SiR Audio's own sound devices are off or not installed. Settings, Devices shows how to change that.").color(pal().warn)).wrap());
                    });
                });
            }
            card(ui, |ui| ui.label("An added mic is one more microphone in Windows, called \u{201c}SiR\u{201d} and the name you give it. It has its own sound, volume and effects. Apps go on using SiR Mic until you choose the new one in their settings."));
            let add = std::cell::RefCell::new(None);
            {
                let color = pal().mic;
                let input = status.inputs.iter().filter(|d| c.devices.mic.as_ref().is_none_or(|m| m.id != d.id)).cloned().collect::<Vec<_>>();
                let (one, other) = (input.clone(), input);
                let cell = &add;
                let pick = move |ui: &mut Ui, glyph: &'static str, what: &'static str, list: &[DeviceRef], changer: bool| {
                    let w = ui.available_width();
                    let r = field(ui, w, glyph, None, what, pal().text);
                    Popup::menu(&r).show(|ui| {
                        menu_fit(ui, w - 16.0, list.iter().map(|d| d.name.as_str()));
                        if list.is_empty() {
                            ui.label(RichText::new("Windows has no other microphone right now.").color(pal().dim));
                        }
                        for d in list {
                            if menu_row(ui, glyph, &d.name, false).clicked() {
                                *cell.borrow_mut() = Some((if changer { "Voice" } else { "Mic 2" }, Source::Device(d.clone()), changer));
                            }
                        }
                    });
                };
                let button_of = move |ui: &mut Ui, label: &'static str, name: &'static str, from: Source, changer: bool| {
                    if button(ui, icons::ADD, label, Look::Main).clicked() {
                        *cell.borrow_mut() = Some((name, from, changer));
                    }
                };
                grid(ui, "new mic", 2, vec![
                    Box::new(move |ui: &mut Ui| {
                        heading(ui, icons::CHANGER, "Voice changer that asks where to play", "It has a setting for its output or speaker. SiR Audio adds an output just for it, and what it plays there becomes the new mic. If you aren't sure, start here.", color, |_| {});
                        button_of(ui, "Set it up", "Voice", Source::Own, true);
                    }) as Card,
                    Box::new(move |ui: &mut Ui| {
                        heading(ui, icons::CHANGER, "Voice changer with a microphone of its own", "It added its own microphone to Windows, which you would choose in Discord. Pass that on through SiR Audio, for the volume and effects here.", color, |_| {});
                        pick(ui, icons::CHANGER, "Choose its microphone", &one, true);
                    }),
                    Box::new(move |ui: &mut Ui| {
                        heading(ui, icons::MIC, "A second SiR Mic", "Sounds like SiR Mic, but with its own volume, mute and effects on top. For another app, or for a different sound.", color, |_| {});
                        button_of(ui, "Add it", "Mic 2", Source::Sir, false);
                    }),
                    Box::new(move |ui: &mut Ui| {
                        heading(ui, icons::SEND, "Another microphone", "A second one that is plugged in, or a webcam's. You can mix several into one mic later.", color, |_| {});
                        pick(ui, icons::SEND, "Choose a microphone", &other, false);
                    }),
                ]);
            }
            if let Some((name, from, changer)) = add.into_inner() {
                self.add_voice(ui, c, name, from, changer);
            }
        });
    }

    /// Everything that can be done to an added mic as a whole.
    pub(super) fn voice_menu(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        menu_fit(ui, 200.0, []);
        let n = c.params.voices.len();
        let Some(at) = c.params.voices.iter().position(|v| v.id == id) else { return };
        if menu_row(ui, icons::EDIT, "Name, icon and colour", false).clicked() {
            self.page = Page::Channel(id);
            self.naming = true;
        }
        ui.add_enabled_ui(n < MAX_MICS, |ui| {
            if menu_row(ui, icons::COPY, "Duplicate", false).clicked() {
                c.params.duplicate_voice(id);
            }
        });
        ui.add_enabled_ui(at > 0, |ui| {
            if menu_row(ui, icons::LEFT, "Move left", false).clicked() {
                c.params.move_voice(id, at - 1);
            }
        });
        ui.add_enabled_ui(at + 1 < n, |ui| {
            if menu_row(ui, icons::RIGHT, "Move right", false).clicked() {
                c.params.move_voice(id, at + 1);
            }
        });
        if menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
            self.remove_voice(ui, c, id);
        }
    }

    /// Above the equalizer: what to do for a voice changer, and the sources.
    pub(super) fn voice_top(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId, color: Color32) {
        let Some(v) = c.params.voice(id).cloned() else { return };
        let wanted = c.wanted_cards();
        let name_of = |key: CardKey, usual: String| wanted.iter().find(|w| w.0 == key).map_or(usual, |w| w.1.clone());
        let mic = name_of(CardKey::Voice(id), format!("SiR {}", v.name));
        let output = name_of(CardKey::Return(id), format!("To SiR {}", v.name));
        if let Some(exe) = status.loops.get(&id) {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, icons::LOOP, 20.0, pal().warn);
                    ui.add(Label::new(RichText::new(loop_text(exe, &mic)).color(pal().warn)).wrap());
                });
            });
        }
        if v.changer {
            let players = status.voice_players.get(&id);
            let users: Vec<_> = status.mic_apps.iter().filter(|a| a.voice == Some(id) && a.active).map(|a| a.exe.clone()).collect();
            let mut done = false;
            card(ui, |ui| {
                heading(ui, icons::CHANGER, "Setting up your voice changer", "Leave Discord until last. The ticks appear by themselves while the mixer is on.", color, |ui| {
                    done = icon_button(ui, icons::CLOSE, "Hide this", 28.0).clicked();
                });
                ui.add_space(2.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                step(ui, 1, false, color, "In the voice changer, choose SiR Mic as its microphone or input.", &format!("Never choose {mic} there: it would hear itself."));
                if v.has_own() {
                    let now = players.map_or("Nothing plays into it yet.".to_string(), |p| format!("{} plays into it.", names(p.iter())));
                    step(ui, 2, players.is_some(), color, &format!("In the voice changer, choose {output} as its output or speaker."), &now);
                } else {
                    let source = v.feeds.iter().find(|f| matches!(f.from, Source::Device(_)));
                    let there = source.is_some_and(|f| matches!(&f.from, Source::Device(d) if status.inputs.iter().any(|i| i.id == d.id)));
                    let now = match source {
                        Some(f) if there => format!("{} is connected.", source_name(&f.from, c)),
                        Some(f) => format!("{} isn't there. Start the voice changer.", source_name(&f.from, c)),
                        None => "Add the voice changer's microphone under \u{201c}Made from\u{201d}.".into(),
                    };
                    step(ui, 2, there, color, "Keep the voice changer's own microphone under \u{201c}Made from\u{201d} below.", &now);
                }
                let now = if users.is_empty() { "No app is using it yet.".into() } else { format!("{} is using it.", names(users.iter())) };
                step(ui, 3, !users.is_empty(), color, &format!("In Discord, choose {mic} as the input device, and turn off Discord's own noise suppression if your voice sounds thin."), &now);
            });
            if done {
                c.params.voice_mut(id).into_iter().for_each(|v| v.changer = false);
            }
        }
        card(ui, |ui| self.sources(ui, c, status, id, color));
    }

    fn sources(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId, color: Color32) {
        heading(ui, icons::VOICE, "Made from", "One source or a mix of several. A mic can't be made from itself, not even by way of another.", color, |_| {});
        let feeds = c.params.voice(id).map(|v| v.feeds.clone()).unwrap_or_default();
        if feeds.is_empty() {
            ui.label(RichText::new("Nothing yet, so this mic is silent.").color(pal().warn));
        }
        let mut gone = None;
        for (i, f) in feeds.iter().enumerate() {
            let name = source_name(&f.from, c);
            let missing = match &f.from {
                Source::Device(d) => !status.inputs.is_empty() && !status.inputs.iter().any(|l| l.id == d.id),
                Source::Raw => c.devices.mic.is_none(),
                _ => false,
            };
            let mut level = f.level;
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.45).max(200.0), 34.0), Sense::hover());
                icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), source_glyph(&f.from), 19.0, if missing { pal().warn } else { color });
                let text = if missing { format!("{name} (unplugged)") } else { name.clone() };
                if line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, &text, plain(14.5), if missing { pal().warn } else { pal().text }) {
                    ui.interact(rect, ui.scope_id().with(("source", i)), Sense::hover()).on_hover_text(&text);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, icons::REMOVE, "Take this source away", 30.0).clicked() {
                        gone = Some(i);
                    }
                    let (key, _) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::hover());
                    let tip = if level.mute { "Unmute this source" } else { "Mute this source" };
                    if console_key(ui, key, ui.scope_id().with(("mute source", i)), if level.mute { icons::MUTED } else { icons::SOUND }, level.mute.then_some(pal().mute), tip).clicked() {
                        level.mute = !level.mute;
                    }
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::top_down(Align::Min), |ui| slide(ui, "Volume", &mut level.level, range::PART, color, percent));
                });
            });
            if level != f.level {
                if let Some(f) = c.params.voice_mut(id).and_then(|v| v.feeds.get_mut(i)) {
                    f.level = level;
                }
            }
        }
        let add = button(ui, icons::ADD, "Add a source", Look::Plain);
        let list = choices(c, status, id);
        let mut new = None;
        Popup::menu(&add).show(|ui| {
            let labels: Vec<_> = list.iter().map(|(s, _)| source_name(s, c)).collect();
            menu_fit(ui, 260.0, labels.iter().map(String::as_str));
            ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for ((s, why), label) in list.iter().zip(&labels) {
                    let r = ui.add_enabled_ui(why.is_none(), |ui| menu_row(ui, source_glyph(s), label, false)).inner;
                    if r.clicked() {
                        new = Some(s.clone());
                    }
                    if let Some(why) = why {
                        r.on_disabled_hover_text(*why);
                    }
                }
            });
        });
        if let Some(v) = c.params.voice_mut(id) {
            if let Some(i) = gone {
                v.feeds.remove(i);
            }
            v.feeds.extend(new.map(Feed::new));
        }
    }

    pub(super) fn voice_cards(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: ChannelId, color: Color32) {
        let Some(v) = c.params.voice_mut(id) else { return };
        let (own, device) = (v.has_own(), format!("SiR {}", v.name));
        let treated = !v.feeds.is_empty() && v.feeds.iter().all(|f| f.from.treated());
        card(ui, |ui| {
            clean_voice(ui, &mut v.mic.denoise, color);
            if treated {
                caption(ui, "SiR mics bring their own noise cancellation, so it isn't done again for them. This is for other sources.");
            }
        });
        self.disguise_card(ui, c, Target::Voice(id), color);
        let Some(v) = c.params.voice_mut(id) else { return };
        let n = columns(ui);
        let m = &mut v.mic;
        let (gain, out, sidetone) = (&mut m.gain_db, &mut m.out, &mut m.sidetone);
        let (background, impact) = (&mut m.background, &mut m.impact);
        grid(ui, "voice", n, vec![
            Box::new(move |ui: &mut Ui| {
                heading(ui, icons::SOUND, "Volume", "What apps hear.", color, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::hover());
                    if console_key(ui, rect, ui.scope_id().with("mute"), if out.mute { icons::MIC_MUTED } else { icons::MIC }, out.mute.then_some(pal().mute), if out.mute { "Unmute" } else { "Mute" }).clicked() {
                        out.mute = !out.mute;
                    }
                });
                slide(ui, "Volume", &mut out.level, range::PART, color, percent);
                slide(ui, "Gain", gain, range::GAIN, color, decibels);
            }) as Card,
            Box::new(move |ui| {
                feature(ui, icons::EAR, "Hear yourself", "Plays this mic in your headphones. Off unless you want it.", &mut sidetone.on, color, |ui| {
                    slide(ui, "Volume", &mut sidetone.amount, range::PART, color, percent);
                });
            }),
            Box::new(move |ui| {
                heading(ui, icons::REDUCE, "Noise reduction", "Older and simpler than AI noise cancellation. Rarely needed next to it.", color, |_| {});
                for (t, label) in [(background, "Fans and hum"), (impact, "Keyboard and mouse clicks")] {
                    switch_row(ui, &mut t.on, color, label);
                    ui.add_enabled_ui(t.on, |ui| slide(ui, "Strength", &mut t.amount, range::PART, color, percent));
                }
            }),
            gate(&mut m.gate, None, color),
            compressor(&mut m.compressor, color),
            smart(&mut m.smart, color),
        ]);
        card(ui, |ui| {
            heading(ui, icons::CHAT_APPS, "Used by", "Apps that have this microphone open.", color, |_| {});
            ui.allocate_ui(vec2(ui.available_width(), 84.0), |ui| {
                ui.set_height(84.0);
                self.mic_list(ui, status, Some(id), &device, color);
            });
        });
        self.card_card(ui, c, status, CardKey::Voice(id), color);
        if own {
            self.card_card(ui, c, status, CardKey::Return(id), color);
        }
        self.shortcut_card(ui, c, status, Target::Voice(id), color);
    }
}

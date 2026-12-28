use super::*;

impl App {
    pub(super) fn settings(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, tab: Tab) {
        let mut now = tab;
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.label(RichText::new("Settings").font(strong(24.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tabs = [
                    (Tab::Devices, icons::OUTPUT, "Devices"),
                    (Tab::Appearance, icons::LOOKS, "Appearance"),
                    (Tab::Shortcuts, icons::KEYS, "Shortcuts"),
                    (Tab::Dashboard, icons::PHONE, "Dashboard"),
                    (Tab::General, icons::SETTINGS, "General"),
                ];
                segments(ui, &mut now, &tabs, 640.0f32.min(ui.available_width()), pal().accent);
            });
        });
        if now != tab {
            self.page = Page::Settings(now);
        }
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).id_salt(tab as u8).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            match tab {
                Tab::Devices => self.devices(ui, c, status),
                Tab::Shortcuts => self.shortcuts(ui, c, status),
                Tab::Appearance => self.appearance(ui, c),
                Tab::Dashboard => self.dashboard(ui, c),
                Tab::General => self.general(ui, c),
            }
        });
    }

    fn devices(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let own = c.own_devices(&status.driver);
        if let Some(p) = c.device_problem(own) {
            ui.horizontal(|ui| {
                glyph(ui, icons::WARN, 18.0, pal().warn);
                ui.label(RichText::new(p).color(pal().warn));
            });
        }
        let default = status.default_output.clone();
        let d = &mut c.devices;
        let mut make_default = None;
        let pick = |glyph: &'static str, title: &'static str, hint: &'static str, chosen, list, none| -> Card {
            Box::new(move |ui: &mut Ui| {
                heading(ui, glyph, title, hint, pal().accent, |_| {});
                ui.add_space(2.0);
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph, title: None, none }, chosen, list);
            })
        };
        let (outs, ins) = (&status.outputs, &status.inputs);
        let (output, asked) = (&mut d.output, &mut make_default);
        let mut cards = vec![
            Box::new(move |ui: &mut Ui| {
                heading(ui, icons::OUTPUT, "You listen on", "Your headphones or speakers.", pal().accent, |_| {});
                ui.add_space(2.0);
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::OUTPUT, title: None, none: "Choose an output" }, output, outs);
                if let Some(o) = output {
                    if own {
                        return;
                    }
                    if default.as_ref() == Some(&o.id) {
                        ui.horizontal(|ui| {
                            glyph(ui, icons::CHECK, 15.0, pal().live);
                            ui.label(RichText::new("Windows plays here by default too.").size(13.0).color(pal().dim));
                        });
                    } else if cfg!(windows) && button(ui, icons::OUTPUT, "Make it the Windows default", Look::Plain).clicked() {
                        *asked = Some(o.id.clone());
                    }
                }
            }) as Card,
            pick(icons::MIC, "Your mic", "The microphone you speak into.", &mut d.mic, ins, "None"),
            pick(icons::SEND, "Send mic to", "Only needed without SiR Mic: a virtual cable that apps use as their microphone.", &mut d.mic_out, outs, "Not sent"),
            pick(icons::STREAM, "Send stream mix to", "Only needed without SiR Stream: a virtual cable, or another output, that OBS records.", &mut d.stream_out, outs, "Not sent"),
        ];
        if !own {
            cards.insert(1, pick(icons::SPARE, "Spare output", "Only needed without our own sound devices: any output you don't listen on, such as a monitor without speakers. Apps play into it, muted, and the mixer picks the sound up from there.", &mut d.spare, outs, "Choose an output"));
        }
        grid(ui, "devices", 2, cards);
        self.card_list(ui, c, status);
        if let Some(id) = make_default {
            self.make_default(ui, &id);
        }
    }

    /// Our own sound devices, all in one place.
    fn card_list(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        card(ui, |ui| {
            let shade = if c.cards.on { pal().accent } else { pal().dim };
            heading(ui, icons::CARD, "SiR Audio's own sound devices", "One for every channel, in Windows while the mixer is on. Apps play straight into them, and your treated mic is one too.", shade, |ui| {
                switch(ui, &mut c.cards.on, pal().accent, "SiR Audio's own sound devices");
            });
            if !c.cards.on {
                return;
            }
            if let Some(p) = driver_problem(status) {
                ui.horizontal(|ui| {
                    glyph(ui, icons::INFO, 16.0, pal().dim);
                    ui.add(Label::new(RichText::new(p).size(13.5).color(pal().dim)).wrap());
                });
                return;
            }
            ui.add_space(2.0);
            switch_row(ui, &mut c.cards.take_defaults, pal().accent, "Make them the Windows defaults while the mixer is on");
            caption(ui, "The channel for new apps becomes the default output, Chat the one for calls, and SiR Mic the default microphone. When the mixer stops, Windows gets your own devices back.");
            if status.defaults_left && c.cards.take_defaults {
                ui.horizontal(|ui| {
                    glyph(ui, icons::WARN, 16.0, pal().warn);
                    ui.label(RichText::new("You or another program chose another Windows default, so it was left alone.").size(13.5).color(pal().warn));
                    if button(ui, icons::UNDO, "Use ours again", Look::Plain).clicked() {
                        self.state.retake.store(true, Relaxed);
                    }
                });
            }
            ui.add_space(4.0);
            let channels = c.params.channels.iter().map(|ch| (CardKey::Channel(ch.id), icons::channel(&ch.icon), rgb(ch.color), ch.name.clone()));
            let rows: Vec<_> = channels.chain([{
                let (glyph, color) = look(Target::Mic, &c.params);
                (CardKey::Mic, glyph, color, "Mic".into())
            }, (CardKey::Stream, icons::STREAM, pal().accent, "Stream mix".into())]).collect();
            ui.spacing_mut().item_spacing.y = 2.0;
            for (key, glyph, color, name) in rows {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.28).clamp(130.0, 260.0), 34.0), Sense::hover());
                    icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), glyph, 19.0, color);
                    line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, &name, plain(14.5), pal().text);
                    let mut on = card_wanted(c, key);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Channels can't work without theirs.
                        if key.records() {
                            switch(ui, &mut on, color, &format!("Sound device for {name}"));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if on {
                                card_line(ui, c, status, key);
                            }
                        });
                    });
                    if on != card_wanted(c, key) {
                        c.want_card(key, on);
                    }
                });
            }
        });
    }

    fn shortcuts(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        card(ui, |ui| {
            heading(ui, icons::KEYS, "Keyboard shortcuts", "Click a box and press the keys. They work everywhere, also while you're in a game. Letters and other typing keys need Ctrl or Alt. Keys on the number pad, F1 to F24 and media keys work alone too, and still do their normal job.", pal().accent, |_| {});
            ui.add_space(4.0);
            let name_w = (ui.available_width() * 0.28).clamp(130.0, 260.0);
            let w = ((ui.available_width() - name_w - 3.0 * gap()) / 3.0).floor();
            ui.spacing_mut().item_spacing = vec2(gap(), 6.0);
            let head = |ui: &mut Ui, labels: [&str; 4]| {
                ui.horizontal(|ui| {
                    for (label, w) in labels.into_iter().zip([name_w, w, w, w]) {
                        let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                        let align = if label == labels[0] { Align::Min } else { Align::Center };
                        line(ui.painter(), rect, align, label, strong(12.5), pal().faint);
                    }
                });
            };
            let name = |ui: &mut Ui, glyph: &str, color: Color32, text: &str| {
                let (rect, _) = ui.allocate_exact_size(vec2(name_w, 32.0), Sense::hover());
                icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), glyph, 19.0, color);
                line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, text, plain(14.5), pal().text);
            };
            head(ui, ["", "Mute", "Volume up", "Volume down"]);
            let targets: Vec<_> = [Target::Master, Target::Mic].into_iter().chain(c.params.channels.iter().map(|ch| Target::Channel(ch.id))).collect();
            for t in targets {
                ui.horizontal(|ui| {
                    let (glyph, color) = look(t, &c.params);
                    name(ui, glyph, color, &t.name(&c.params));
                    for action in [Action::Mute(t), Action::Up(t), Action::Down(t)] {
                        self.key_button(ui, c, status, action, w);
                    }
                });
            }
            ui.add_space(4.0);
            hairline(ui);
            head(ui, ["", "To the left", "To the right", ""]);
            ui.horizontal(|ui| {
                name(ui, icons::CHATMIX, pal().dim, "ChatMix");
                self.key_button(ui, c, status, Action::MixLeft, w);
                self.key_button(ui, c, status, Action::MixRight, w);
            });
            if !c.lost_keys.is_empty() {
                let names: Vec<_> = c.lost_keys.iter().map(|a| a.label(&c.params)).collect();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    glyph(ui, icons::WARN, 16.0, pal().warn);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, icons::CHECK, "Got it", Look::Plain).clicked() {
                            c.lost_keys.clear();
                        }
                        let text = format!("These were on a single typing key, which blocked it everywhere. Set them again with Ctrl or Alt: {}.", names.join(", "));
                        ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| ui.add(Label::new(RichText::new(text).size(13.0).color(pal().warn)).wrap()));
                    });
                });
            }
            if c.hotkeys.iter().any(|h| status.refused.contains(&h.0)) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    glyph(ui, icons::WARN, 16.0, pal().warn);
                    ui.label(RichText::new("The ones in yellow don't work, because another program already uses those keys.").size(13.0).color(pal().warn));
                });
            }
        });
        card(ui, |ui| {
            let shade = if c.show_volume { pal().accent } else { pal().dim };
            heading(ui, icons::SOUND, "Show the volume on screen", "A small display appears for a moment when you use a shortcut. It never takes the focus away from your game, but some full-screen games hide it.", shade, |ui| {
                switch(ui, &mut c.show_volume, pal().accent, "Show the volume on screen");
            });
        });
    }

    fn general(&mut self, ui: &mut Ui, c: &mut Config) {
        let (catch_all, rules, channels) = (&mut c.catch_all, &mut c.rules, &c.params.channels);
        let tray = &mut c.close_to_tray;
        grid(ui, "general", 2, vec![
            Box::new(move |ui| {
                heading(ui, icons::DROP, "New apps go to", "Discord and similar start in Chat; browsers and music players start in Media.", pal().accent, |_| {});
                let at = catch_all.and_then(|id| channels.iter().find(|ch| ch.id == id));
                let (glyph, color, name) = at.map_or((icons::LEFT_OUT, pal().dim, "Not in the mixer"), |ch| (icons::channel(&ch.icon), rgb(ch.color), ch.name.as_str()));
                let w = ui.available_width();
                let r = field(ui, w, glyph, None, name, color);
                Popup::menu(&r).show(|ui| {
                    menu_fit(ui, w - 16.0, []);
                    ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for ch in channels {
                            if menu_row(ui, icons::channel(&ch.icon), &ch.name, *catch_all == Some(ch.id)).clicked() {
                                *catch_all = Some(ch.id);
                            }
                        }
                        if menu_row(ui, icons::LEFT_OUT, "Not in the mixer", catch_all.is_none()).clicked() {
                            *catch_all = None;
                        }
                    });
                });
                if !rules.is_empty() && button(ui, icons::UNDO, "Forget where I moved apps", Look::Plain).clicked() {
                    rules.clear();
                }
            }),
            Box::new(move |ui| {
                heading(ui, icons::POWER, "Starting and closing", "", pal().accent, |_| {});
                switch_row(ui, tray, pal().accent, "Keep running in the tray when closed");
                #[cfg(windows)]
                {
                    use crate::win::system;
                    let mut auto = system::autostart();
                    if switch_row(ui, &mut auto, pal().accent, "Start with Windows") {
                        system::set_autostart(auto);
                    }
                }
            }),
        ]);
        card(ui, |ui| {
            heading(ui, icons::LOG, "Log", "Notes for finding out what went wrong. They stay on this PC, never contain sound or what you type, and old ones are deleted.", pal().accent, |_| {});
            ui.horizontal(|ui| {
                use crate::log::Level;
                let levels = [(Level::Off, "", "Off"), (Level::Normal, "", "Normal"), (Level::Advanced, "", "Advanced")];
                segments(ui, &mut c.logging, &levels, 330.0, pal().accent);
                #[cfg(windows)]
                if let Some(folder) = self.state.log_folder() {
                    if button(ui, icons::FOLDER, "Open log folder", Look::Plain).clicked() && !crate::win::system::open_folder(&folder) {
                        self.say(ui, icons::WARN, "Windows couldn't open that folder.");
                    }
                }
            });
            caption(ui, match c.logging {
                crate::log::Level::Off => "Nothing is written down.",
                crate::log::Level::Normal => "Starting and stopping, changes of devices and channels, and errors with their reason.",
                crate::log::Level::Advanced => "Also every app, every attempt to move one, and timing. Choose this to track down a problem.",
            });
        });
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Image::new((self.mark.id(), Vec2::splat(44.0))));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(format!("SiR Audio {}", env!("CARGO_PKG_VERSION"))).font(strong(15.5)));
                    caption(ui, "Icons by Phosphor (MIT). Barlow typeface (SIL Open Font License). Noise cancellation by DeepFilterNet (MIT) and RNNoise (BSD). Sound devices by usbip-audio (MIT) and usbip-win2 (BSD). QR codes by Project Nayuki (MIT).");
                });
            });
        });
    }
}

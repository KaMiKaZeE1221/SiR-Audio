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
                    (Tab::Shortcuts, icons::KEYS, "Shortcuts"),
                    (Tab::General, icons::SETTINGS, "General"),
                ];
                segments(ui, &mut now, &tabs, 390.0f32.min(ui.available_width()), ACCENT);
            });
        });
        if now != tab {
            self.page = Page::Settings(now);
        }
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).id_salt(tab as u8).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            match tab {
                Tab::Devices => self.devices(ui, c, status),
                Tab::Shortcuts => self.shortcuts(ui, c, status),
                Tab::General => self.general(ui, c),
            }
        });
    }

    fn devices(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        if let Some(p) = c.device_problem() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::WARN).font(symbol(18.0)).color(theme::WARN));
                ui.label(RichText::new(p).color(theme::WARN));
            });
        }
        let default = status.default_output.clone();
        let d = &mut c.devices;
        let mut make_default = None;
        let pick = |glyph: &'static str, title: &'static str, hint: &'static str, chosen, list, none| -> Card {
            Box::new(move |ui: &mut Ui| {
                heading(ui, glyph, title, hint, ACCENT, |_| {});
                ui.add_space(2.0);
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph, title: None, none }, chosen, list);
            })
        };
        let (outs, ins) = (&status.outputs, &status.inputs);
        let (output, asked) = (&mut d.output, &mut make_default);
        let cards = vec![
            Box::new(move |ui: &mut Ui| {
                heading(ui, icons::OUTPUT, "You listen on", "Your headphones or speakers.", ACCENT, |_| {});
                ui.add_space(2.0);
                let w = ui.available_width();
                device_pick(ui, w, Pick { glyph: icons::OUTPUT, title: None, none: "Choose an output" }, output, outs);
                if let Some(o) = output {
                    if default.as_ref() == Some(&o.id) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icons::CHECK).font(symbol(15.0)).color(LIVE));
                            ui.label(RichText::new("Windows plays here by default too.").size(13.0).color(DIM));
                        });
                    } else if cfg!(windows) && button(ui, icons::OUTPUT, "Make it the Windows default", Look::Plain).clicked() {
                        *asked = Some(o.id.clone());
                    }
                }
            }) as Card,
            pick(icons::SPARE, "Spare output", "Any output you don't listen on, such as a monitor without speakers. Your apps play into it, muted, and the mixer picks the sound up from there.", &mut d.spare, outs, "Choose an output"),
            pick(icons::MIC, "Your mic", "The microphone you speak into.", &mut d.mic, ins, "None"),
            pick(icons::SEND, "Send mic to", "Only needed without SiR Mic: a virtual cable that apps use as their microphone.", &mut d.mic_out, outs, "Not sent"),
            pick(icons::STREAM, "Send stream mix to", "Only needed without SiR Stream: a virtual cable, or another output, that OBS records.", &mut d.stream_out, outs, "Not sent"),
        ];
        grid(ui, "devices", 2, cards);
        self.card_list(ui, c, status);
        if let Some(id) = make_default {
            self.make_default(ui, &id);
        }
    }

    /// Our own sound devices, all in one place.
    fn card_list(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        card(ui, |ui| {
            let shade = if c.cards.on { ACCENT } else { DIM };
            heading(ui, icons::CARD, "SiR Audio's own sound devices", "They appear in Windows while the mixer is on, so apps can pick a channel themselves and use your treated mic.", shade, |ui| {
                switch(ui, &mut c.cards.on, ACCENT, "SiR Audio's own sound devices");
            });
            if !c.cards.on {
                return;
            }
            if let Some(p) = driver_problem(status) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons::INFO).font(symbol(16.0)).color(DIM));
                    ui.add(Label::new(RichText::new(p).size(13.5).color(DIM)).wrap());
                });
                return;
            }
            ui.add_space(2.0);
            let channels = c.params.channels.iter().map(|ch| (CardKey::Channel(ch.id), icons::channel(&ch.icon), rgb(ch.color), ch.name.clone()));
            let rows: Vec<_> = channels.chain([(CardKey::Mic, icons::MIC, look(Target::Mic, &c.params).1, "Mic".into()), (CardKey::Stream, icons::STREAM, ACCENT, "Stream mix".into())]).collect();
            ui.spacing_mut().item_spacing.y = 2.0;
            for (key, glyph, color, name) in rows {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.28).clamp(130.0, 260.0), 34.0), Sense::hover());
                    icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), glyph, 19.0, color);
                    line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, &name, plain(14.5), TEXT);
                    let mut on = card_wanted(c, key);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        switch(ui, &mut on, color, &format!("Sound device for {name}"));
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
            heading(ui, icons::KEYS, "Keyboard shortcuts", "Click a box and press the keys. They work everywhere, also while you're in a game. Hold the volume keys to keep going.", ACCENT, |_| {});
            ui.add_space(4.0);
            let name_w = (ui.available_width() * 0.28).clamp(130.0, 260.0);
            let w = ((ui.available_width() - name_w - 3.0 * GAP) / 3.0).floor();
            ui.spacing_mut().item_spacing = vec2(GAP, 6.0);
            let head = |ui: &mut Ui, labels: [&str; 4]| {
                ui.horizontal(|ui| {
                    for (label, w) in labels.into_iter().zip([name_w, w, w, w]) {
                        let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                        let align = if label == labels[0] { Align::Min } else { Align::Center };
                        line(ui.painter(), rect, align, label, strong(12.5), FAINT);
                    }
                });
            };
            let name = |ui: &mut Ui, glyph: &str, color: Color32, text: &str| {
                let (rect, _) = ui.allocate_exact_size(vec2(name_w, 32.0), Sense::hover());
                icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), glyph, 19.0, color);
                line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, text, plain(14.5), TEXT);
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
                name(ui, icons::CHATMIX, DIM, "ChatMix");
                self.key_button(ui, c, status, Action::MixLeft, w);
                self.key_button(ui, c, status, Action::MixRight, w);
            });
            if c.hotkeys.iter().any(|h| status.refused.contains(&h.0)) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons::WARN).font(symbol(16.0)).color(theme::WARN));
                    ui.label(RichText::new("The ones in yellow don't work, because another program already uses those keys.").size(13.0).color(theme::WARN));
                });
            }
        });
        card(ui, |ui| {
            let shade = if c.show_volume { ACCENT } else { DIM };
            heading(ui, icons::SOUND, "Show the volume on screen", "A small display appears for a moment when you use a shortcut. It never takes the focus away from your game, but some full-screen games hide it.", shade, |ui| {
                switch(ui, &mut c.show_volume, ACCENT, "Show the volume on screen");
            });
        });
    }

    fn general(&mut self, ui: &mut Ui, c: &mut Config) {
        let (catch_all, rules, channels) = (&mut c.catch_all, &mut c.rules, &c.params.channels);
        let tray = &mut c.close_to_tray;
        grid(ui, "general", 2, vec![
            Box::new(move |ui| {
                heading(ui, icons::DROP, "New apps go to", "Discord and similar start in Chat; browsers and music players start in Media.", ACCENT, |_| {});
                let at = catch_all.and_then(|id| channels.iter().find(|ch| ch.id == id));
                let (glyph, color, name) = at.map_or((icons::LEFT_OUT, DIM, "Not in the mixer"), |ch| (icons::channel(&ch.icon), rgb(ch.color), ch.name.as_str()));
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
                heading(ui, icons::POWER, "Starting and closing", "", ACCENT, |_| {});
                switch_row(ui, tray, ACCENT, "Keep running in the tray when closed");
                #[cfg(windows)]
                {
                    use crate::win::system;
                    let mut auto = system::autostart();
                    if switch_row(ui, &mut auto, ACCENT, "Start with Windows") {
                        system::set_autostart(auto);
                    }
                }
            }),
        ]);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Image::new((self.mark.id(), Vec2::splat(44.0))));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(format!("SiR Audio {}", env!("CARGO_PKG_VERSION"))).font(strong(15.5)));
                    caption(ui, "Icons by Phosphor (MIT). Barlow typeface (SIL Open Font License). Noise cancellation by RNNoise (BSD). Sound devices by usbip-audio (MIT) and usbip-win2 (BSD).");
                });
            });
        });
    }
}

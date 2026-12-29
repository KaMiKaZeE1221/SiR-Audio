use super::*;

impl App {
    pub(super) fn settings(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, tab: Tab) {
        let mut now = tab;
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.label(RichText::new("Settings").font(strong(24.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tabs = [
                    (Tab::General, icons::SETTINGS, "General"),
                    (Tab::Devices, icons::OUTPUT, "Devices"),
                    (Tab::Appearance, icons::LOOKS, "Appearance"),
                    (Tab::Shortcuts, icons::KEYS, "Shortcuts"),
                    (Tab::Dashboard, icons::PHONE, "Dashboard"),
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
                Tab::General => self.general(ui, c),
                Tab::Devices => self.devices(ui, c, status),
                Tab::Shortcuts => self.shortcuts(ui, c, status),
                Tab::Appearance => self.appearance(ui, c),
                Tab::Dashboard => self.dashboard(ui, c),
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
                let mut on = c.cards.on;
                switch(ui, &mut on, pal().accent, "SiR Audio's own sound devices");
                if on {
                    c.cards.on = true;
                } else if c.cards.on {
                    self.turning_off = Some(None);
                }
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
            ui.horizontal(|ui| {
                ui.set_height(34.0);
                ui.label(RichText::new("Quality").font(strong(14.5)));
                super::channel::format_pick(ui, c, None, 230.0);
                ui.label(RichText::new("For all that have none of their own below.").size(13.0).color(pal().dim));
            });
            caption(ui, "24-bit and 48 kHz is best for nearly everything. The mixer and the AI noise cancellation work at 48 kHz, so a higher rate is converted and adds no detail; it is there for programs that insist on one. The same goes for 32-bit. Lower ones save a little work. After a change, that device is gone from Windows for a moment, and an app that was using it may need a restart.");
            ui.add_space(4.0);
            let channels = c.params.channels.iter().map(|ch| (CardKey::Channel(ch.id), icons::channel(&ch.icon), rgb(ch.color), ch.name.clone()));
            let rows: Vec<_> = channels.chain([{
                let (glyph, color) = look(Target::Mic, &c.params);
                (CardKey::Mic, glyph, color, "Mic".into())
            }, (CardKey::Stream, icons::STREAM, pal().accent, "Stream mix".into())]).chain(c.params.voices.iter().flat_map(|v| {
                let (glyph, color) = look(Target::Voice(v.id), &c.params);
                let own = v.has_own().then(|| (CardKey::Return(v.id), icons::CHANGER, color, format!("To {}", v.name)));
                [Some((CardKey::Voice(v.id), glyph, color, v.name.clone())), own].into_iter().flatten()
            })).collect();
            ui.spacing_mut().item_spacing.y = 2.0;
            for (key, glyph, color, name) in rows {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.28).clamp(130.0, 260.0), 34.0), Sense::hover());
                    icon(ui.painter(), pos2(rect.left() + 12.0, rect.center().y), glyph, 19.0, color);
                    line(ui.painter(), Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max), Align::Min, &name, plain(14.5), pal().text);
                    let mut on = card_wanted(c, key);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Channels can't work without theirs.
                        if matches!(key, CardKey::Mic | CardKey::Stream) {
                            switch(ui, &mut on, color, &format!("Sound device for {name}"));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if on {
                                let w = (ui.available_width() * 0.45).clamp(120.0, 240.0);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    super::channel::format_pick(ui, c, Some(key), w);
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| card_line(ui, c, status, key));
                                });
                            }
                        });
                    });
                    if on != card_wanted(c, key) {
                        self.switch_card(c, key, on);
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
            let targets: Vec<_> = [Target::Master, Target::Mic].into_iter().chain(c.params.channels.iter().map(|ch| Target::Channel(ch.id))).chain(c.params.voices.iter().map(|v| Target::Voice(v.id))).collect();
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
            ui.add_space(4.0);
            hairline(ui);
            let held = c.hotkeys.iter().any(|h| matches!(h.0, Action::Wear(_) | Action::WearHeld(_)));
            head(ui, ["", "Press", if held { "Only while held" } else { "" }, ""]);
            ui.horizontal(|ui| {
                name(ui, icons::BOARD, pal().dim, "Stop all sounds");
                self.key_button(ui, c, status, Action::StopSounds, w);
            });
            let mics: Vec<_> = std::iter::once(Target::Mic).chain(c.params.voices.iter().map(|v| Target::Voice(v.id))).collect();
            for t in mics {
                ui.horizontal(|ui| {
                    name(ui, icons::CHANGER, pal().dim, &if t == Target::Mic { "Voice changer".into() } else { format!("Voice changer, {}", t.name(&c.params)) });
                    self.key_button(ui, c, status, Action::Disguise(t), w);
                });
            }
            // Those of sounds and voices are set on their own pages.
            let of_voice = |a: &Action| if let Action::Wear(id) | Action::WearHeld(id) = a { c.params.disguise(*id).cloned() } else { None };
            let mut voices: Vec<Disguise> = Vec::new();
            for d in c.hotkeys.iter().filter_map(|h| of_voice(&h.0)) {
                if voices.iter().all(|v| v.id != d.id) {
                    voices.push(d);
                }
            }
            for d in voices {
                ui.horizontal(|ui| {
                    name(ui, icons::channel(&d.icon), rgb(d.color), &d.name);
                    self.key_button(ui, c, status, Action::Wear(d.id), w);
                    self.key_button(ui, c, status, Action::WearHeld(d.id), w);
                });
            }
            let sounds: Vec<Sound> = c.hotkeys.iter().filter_map(|h| if let Action::Play(id) = h.0 { c.sounds.sound(id).cloned() } else { None }).collect();
            for s in sounds {
                ui.horizontal(|ui| {
                    name(ui, icons::channel(&s.icon), rgb(s.color), &s.name);
                    self.key_button(ui, c, status, Action::Play(s.id), w);
                });
            }
            caption(ui, "Every sound and every voice can have its own shortcut. Set it on its page.");
            if !c.lost_keys.is_empty() {
                let names: Vec<_> = c.lost_keys.iter().map(|a| c.label(*a)).collect();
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
            let set = |a: &Action| c.hotkeys.iter().any(|h| h.0 == *a);
            let taken = status.refused.iter().any(set).then_some("Yellow keys with Ctrl or Alt don't work, because another program already uses them.");
            let deaf = (status.deaf && c.hotkeys.iter().any(|h| h.1.shared())).then_some("Yellow single keys don't work, because Windows doesn't let SiR Audio listen for them right now. It keeps trying.");
            for why in [taken, deaf].into_iter().flatten() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    glyph(ui, icons::WARN, 16.0, pal().warn);
                    ui.label(RichText::new(why).size(13.0).color(pal().warn));
                });
            }
        });
    }

    /// The volume display that shortcuts bring up.
    pub(super) fn popup_card(&mut self, ui: &mut Ui, c: &mut Config) {
        card(ui, |ui| {
            let shade = if c.show_volume { pal().accent } else { pal().dim };
            heading(ui, icons::SOUND, "Show the volume on screen", "A small display appears for a moment when you use a shortcut. It never takes the focus away from your game, but some full-screen games hide it.", shade, |ui| {
                switch(ui, &mut c.show_volume, pal().accent, "Show the volume on screen");
            });
            if c.show_volume {
                self.popup(ui, &mut c.popup);
            }
        });
    }

    /// Where the volume display goes and how long it stays.
    fn popup(&mut self, ui: &mut Ui, p: &mut VolumePopup) {
        let before = p.clone();
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            // A small screen with the nine places on it.
            let (rect, _) = ui.allocate_exact_size(vec2(230.0, 130.0), Sense::hover());
            let painter = ui.painter().clone();
            painter.rect(rect, rd(8.0), pal().well, Stroke::new(1.0, pal().edge), StrokeKind::Inside);
            let names = [["Top left", "Top", "Top right"], ["Left", "Centre", "Right"], ["Bottom left", "Bottom", "Bottom right"]];
            let cell = rect.size() / 3.0;
            for (y, row) in names.iter().enumerate() {
                for (x, name) in row.iter().enumerate() {
                    let area = Rect::from_min_size(rect.min + vec2(cell.x * x as f32, cell.y * y as f32), cell);
                    let r = ui.interact(area, ui.scope_id().with(("spot", x, y)), Sense::click()).on_hover_text(*name);
                    let on = p.spot == Spot::At(x as u8, y as u8);
                    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *name));
                    if r.clicked() {
                        p.spot = Spot::At(x as u8, y as u8);
                    }
                    let mark = Rect::from_center_size(area.center(), vec2(44.0, 12.0));
                    let color = if on { pal().accent } else if r.hovered() || r.has_focus() { pal().hover } else { pal().raised };
                    painter.rect_filled(mark, rd(4.0), color);
                }
            }
            if let Spot::Own(x, y) = p.spot {
                let size = vec2(44.0, 12.0);
                let at = rect.min + vec2(6.0, 6.0) + (rect.size() - size - Vec2::splat(12.0)) * vec2(x, y);
                painter.rect_filled(Rect::from_min_size(at, size), rd(4.0), pal().accent);
            }
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                #[cfg(windows)]
                {
                    use crate::win::osd;
                    let all = osd::screens();
                    let label = match &p.screen {
                        None => "The screen in use".to_string(),
                        Some(id) => all.iter().find(|s| s.id == *id).map_or("Not connected, so the one in use".to_string(), |s| s.label.clone()),
                    };
                    let w = ui.available_width().min(380.0);
                    let r = field(ui, w, icons::SCREEN, None, &label, pal().dim);
                    Popup::menu(&r).show(|ui| {
                        menu_fit(ui, w - 16.0, all.iter().map(|s| s.label.as_str()));
                        if menu_row(ui, icons::SCREEN, "The screen in use", p.screen.is_none()).clicked() {
                            p.screen = None;
                        }
                        for s in &all {
                            if menu_row(ui, icons::SCREEN, &s.label, p.screen.as_ref() == Some(&s.id)).clicked() {
                                p.screen = Some(s.id.clone());
                            }
                        }
                    });
                }
                ui.scope(|ui| {
                    ui.set_max_width(380.0);
                    slide(ui, "Stays for", &mut p.seconds, range::STAYS, pal().accent, |v| format!("{v:.1} s"));
                });
                #[cfg(windows)]
                ui.horizontal(|ui| {
                    use crate::win::osd;
                    if osd::being_placed() {
                        if button(ui, icons::CHECK, "Done", Look::Main).clicked() {
                            osd::let_drag(false);
                        }
                        caption(ui, "Drag it to where you want it.");
                    } else {
                        if button(ui, icons::MOVE, "Drag it into place", Look::Plain).clicked() {
                            osd::let_drag(true);
                            ui.ctx().request_repaint_after_secs(0.2);
                        }
                        if button(ui, icons::PLAY, "Show it", Look::Plain).clicked() {
                            osd::preview();
                        }
                    }
                });
            });
        });
        // Choosing a place shows it there right away.
        #[cfg(windows)]
        if (p.spot, &p.screen) != (before.spot, &before.screen) {
            crate::win::osd::preview();
        }
        #[cfg(not(windows))]
        let _ = before;
    }

    fn updates(&mut self, ui: &mut Ui, c: &mut Config) {
        use crate::update::{self, Phase, VERSION};
        let state = self.state.clone();
        let phase = state.updates.phase();
        let mb = |b: u64| b as f64 / 1e6;
        card(ui, |ui| {
            heading(ui, icons::UPDATE, "Updates", "Looks at this app's releases on GitHub shortly after it starts and once a day. Nothing is downloaded or installed without you. GitHub sees an ordinary web request, nothing about your setup.", pal().accent, |_| {});
            switch_row(ui, &mut c.check_updates, pal().accent, "Look for new versions");
            let (text, color) = match &phase {
                Phase::Idle => (format!("You have version {VERSION}."), pal().dim),
                Phase::Checking => ("Looking…".into(), pal().dim),
                Phase::Current => (format!("You have the newest version, {VERSION}."), pal().live),
                Phase::Found(l) => (format!("Version {} is available. You have {VERSION}.", l.version), pal().live),
                Phase::Loading(l, got) => {
                    ui.ctx().request_repaint_after_secs(0.25);
                    (format!("Downloading version {}: {:.0} of {:.0} MB", l.version, mb(*got), mb(l.size)), pal().dim)
                }
                Phase::Ready(l, _) => (format!("Version {} is downloaded and its checksum is right. The installer closes SiR Audio, so sound from the mixer stops for a moment.", l.version), pal().live),
                Phase::Failed(e) => (e.clone(), pal().warn),
            };
            ui.add(Label::new(RichText::new(text).size(13.5).color(color)).wrap());
            ui.horizontal(|ui| {
                match &phase {
                    Phase::Found(l) => {
                        if button(ui, icons::UPDATE, &format!("Download ({:.0} MB)", mb(l.size)), Look::Main).clicked() {
                            update::download(&state, l.clone());
                        }
                    }
                    #[cfg(windows)]
                    Phase::Ready(l, path) => {
                        if button(ui, icons::CHECK, "Open the installer", Look::Main).clicked() {
                            if let Err(e) = update::install(l, path) {
                                state.updates.set(Phase::Failed(e));
                            }
                        }
                    }
                    Phase::Checking | Phase::Loading(..) => {}
                    _ => {
                        if button(ui, icons::LOOK_AGAIN, "Look now", Look::Plain).clicked() {
                            update::check(&state, true);
                        }
                    }
                }
                #[cfg(windows)]
                if let Phase::Found(l) | Phase::Ready(l, _) = &phase {
                    if button(ui, icons::LOG, "What's new", Look::Plain).clicked() {
                        update::open_page(&l.page());
                    }
                }
            });
        });
    }

    fn general(&mut self, ui: &mut Ui, c: &mut Config) {
        let (catch_all, rules, channels) = (&mut c.catch_all, &mut c.rules, &c.params.channels);
        let (tray, lower, small) = (&mut c.close_to_tray, &mut c.minimize_to_tray, &mut c.start_minimized);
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
                switch_row(ui, lower, pal().accent, "Minimize to the tray");
                switch_row(ui, small, pal().accent, "Start minimized");
                if *small {
                    caption(ui, if *lower { "It starts in the tray, without a window. Click the icon there to open it." } else { "It starts in the taskbar." });
                }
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
        self.moving_card(ui);
        self.updates(ui, c);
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
                crate::log::Level::Off => "Nothing is written down, except the reason if the app crashes.",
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

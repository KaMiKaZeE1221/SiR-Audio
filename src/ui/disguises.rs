//! The voice changer: choosing a voice, and making one.
use super::mixer::{dragging, dropped, ghost, over, place};
use super::*;
use crate::disguises::{self, Carrier, Disguise, DisguiseId, Fx, Part, Unit, Worn, GROUPS, MAX_OWN, OWN, READY};

struct DraggedVoice(DisguiseId);

/// What belongs to these pages and isn't a setting.
#[derive(Default)]
pub(super) struct Dressing {
    /// The mic that is being dressed. `None` is SiR Mic.
    mic: Option<ChannelId>,
    /// The voice that is open in the editor, as it was when it was opened.
    open: Option<Disguise>,
    /// While the old one is listened to: the new one.
    aside: Option<Fx>,
}

fn unit(p: &'static Part) -> impl Fn(f32) -> String {
    move |v| match p.key {
        "low_cut" if v <= 25.0 => "Off".into(),
        "high_cut" if v >= 19_000.0 => "Off".into(),
        _ if p.unit == Unit::Part && v < 0.005 => "Off".into(),
        _ => p.unit.show(v),
    }
}

impl App {
    fn dressed(&mut self, c: &Config) -> Target {
        self.dressing.mic = self.dressing.mic.filter(|id| c.params.voice(*id).is_some());
        self.dressing.mic.map_or(Target::Mic, Target::Voice)
    }

    /// The new voice comes back when its page is left while the old one plays.
    pub(super) fn end_compare(&mut self, c: &mut Config) {
        let open = self.dressing.open.as_ref().map(|d| d.id);
        if open.is_some() && !matches!(self.page, Page::Disguise(id) if Some(id) == open) {
            if let (Some(fx), Some(d)) = (self.dressing.aside.take(), c.params.disguises.iter_mut().find(|d| Some(d.id) == open)) {
                d.fx = fx;
            }
            self.dressing.open = None;
        }
    }

    pub(super) fn voice_changer(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.spacing_mut().item_spacing = vec2(gap(), gap());
        let target = self.dressed(c);
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.label(RichText::new("Voice changer").font(strong(24.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, icons::ADD, "New voice", Look::Main).on_hover_text("Starts from your own voice, with nothing changed.").clicked() {
                    self.new_disguise(ui, c, Disguise::default());
                }
                if button(ui, icons::FOLDER, "Import", Look::Plain).on_hover_text("A voice that someone saved as a file.").clicked() {
                    self.choose_voice();
                }
            });
        });
        ScrollArea::vertical().auto_shrink(false).id_salt("voices").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            self.worn_card(ui, c, target);
            let mics = std::iter::once(None).chain(c.params.voices.iter().map(|v| Some(v.id))).collect::<Vec<_>>();
            if mics.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    ui.label(RichText::new("For").color(pal().dim));
                    for m in mics {
                        let t = m.map_or(Target::Mic, Target::Voice);
                        let worn = t.mic(&mut c.params).is_some_and(|m| m.worn.on);
                        let name = if m.is_none() { "SiR Mic".into() } else { format!("SiR {}", t.name(&c.params)) };
                        let r = button(ui, look(t, &c.params).0, &name, if self.dressing.mic == m { Look::Main } else { Look::Plain });
                        if worn {
                            ui.painter().circle(r.rect.right_top() + vec2(-5.0, 5.0), 4.5, pal().live, Stroke::new(1.5, pal().back));
                        }
                        if r.clicked() {
                            self.dressing.mic = m;
                        }
                    }
                });
            }
            let own: Vec<Disguise> = c.params.disguises.to_vec();
            if !own.is_empty() {
                menu_heading(ui, "Yours");
                self.faces(ui, c, target, &own, true);
            }
            menu_heading(ui, "Ready-made");
            self.faces(ui, c, target, &READY, false);
            let color = pal().accent;
            card(ui, |ui| {
                heading(ui, icons::KEYS, "Keyboard shortcuts", "They work while you're in a game. Each voice can have its own as well: open it with the pencil.", color, |_| {});
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Voice changer on or off").color(pal().dim));
                    self.key_button(ui, c, status, Action::Disguise(target), 220.0);
                });
            });
            card(ui, |ui| {
                feature(ui, icons::POWER, "Keep the voice on after a restart", "Off: SiR Audio always starts with your own voice, so nobody is surprised.", &mut c.keep_voice, color, |_| {});
            });
        });
    }

    /// What the mic wears now, impossible to miss.
    fn worn_card(&mut self, ui: &mut Ui, c: &mut Config, target: Target) {
        let Some(worn) = target.mic(&mut c.params).map(|m| m.worn) else { return };
        let d = c.params.disguise(worn.id).cloned().unwrap_or_default();
        let color = if worn.on { rgb(d.color) } else { pal().dim };
        let name = if target == Target::Mic { "SiR Mic".to_string() } else { format!("SiR {}", target.name(&c.params)) };
        let late = if target == Target::Mic { f32::from_bits(self.state.shared.worn_ms.load(Relaxed)) } else { 0.0 };
        let mut on = worn.on;
        let edge = if on { color } else { pal().card_edge };
        Frame::new().fill(pal().panel.lerp_to_gamma(color, if on { 0.14 } else { 0.0 })).stroke(Stroke::new(if on { 2.0 } else { 1.0 }, edge)).corner_radius(rd(10.0)).inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(48.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                badge(ui.painter(), r.center(), 46.0, if on { icons::channel(&d.icon) } else { icons::VOICE }, color);
                ui.add_space(4.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    switch(ui, &mut on, color, "Voice changer");
                    if let Some(m) = target.mic(&mut c.params) {
                        ui.add_space(12.0);
                        let ear = m.sidetone.on;
                        if button(ui, icons::EAR, "Hear yourself", if ear { Look::Main } else { Look::Plain }).on_hover_text("Plays your changed voice in your headphones.").clicked() {
                            m.sidetone.on = !ear;
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add_space(3.0);
                            ui.add(Label::new(RichText::new(if on { d.name.clone() } else { "Your own voice".into() }).font(strong(18.0))).truncate());
                            let text = match on {
                                true if late > 0.5 => format!("Everyone on {name} hears this voice. It adds about {late:.0} ms."),
                                true => format!("Everyone on {name} hears this voice."),
                                false => format!("The voice changer is off for {name}. Click a voice to use it."),
                            };
                            ui.add(Label::new(RichText::new(text).size(13.5).color(pal().dim)).truncate());
                        });
                    });
                });
            });
        });
        if let Some(m) = target.mic(&mut c.params) {
            m.worn.on = on;
        }
    }

    /// Voices as buttons, the worn one lit.
    fn faces(&mut self, ui: &mut Ui, c: &mut Config, target: Target, list: &[Disguise], own: bool) {
        let (space, size) = (10.0, vec2(140.0, 88.0));
        let full = ui.available_width();
        let across = (((full + space) / (size.x + space)) as usize).max(1);
        let size = vec2(((full + space) / across as f32 - space).floor(), size.y);
        let step = size + Vec2::splat(space);
        let (all, _) = ui.allocate_exact_size(vec2(full, list.len().div_ceil(across) as f32 * step.y - space), Sense::hover());
        let mut landing = None;
        let dragged = DragAndDrop::payload::<DraggedVoice>(ui.ctx()).filter(|_| own).and_then(|d| list.iter().position(|o| o.id == d.0));
        if let (Some(from), Some(at)) = (dragged, ui.input(|i| i.pointer.interact_pos()).filter(|_| over::<DraggedVoice>(ui, all.expand(space)))) {
            let cell = ((at - all.min) / step).max(Vec2::ZERO);
            let to = (cell.y as usize * across + (cell.x as usize).min(across - 1)).min(list.len() - 1);
            landing = Some((from, to));
            if dropped::<DraggedVoice>(ui, all.expand(space)).is_some() {
                let d = c.params.disguises.remove(from);
                c.params.disguises.insert(to, d);
            }
        }
        let worn = target.mic(&mut c.params).map(|m| m.worn).unwrap_or_default();
        for (n, d) in list.iter().enumerate() {
            let i = match landing {
                Some((from, to)) if n == from => to,
                Some((from, to)) if n > from && n <= to => n - 1,
                Some((from, to)) if n < from && n >= to => n + 1,
                _ => n,
            };
            let id = Id::unique(("voice", d.id));
            let x = ui.ctx().animate_value_with_time(id.with("x"), (i % across) as f32 * step.x, 0.12);
            let y = ui.ctx().animate_value_with_time(id.with("y"), (i / across) as f32 * step.y, 0.12);
            let rect = Rect::from_min_size(all.min + vec2(x, y), size);
            if !ui.is_rect_visible(rect) && !ui.ctx().is_being_dragged(id) {
                continue;
            }
            let on = worn == Worn { on: true, id: d.id };
            let r = ui.interact(rect, id, if own { Sense::click_and_drag() } else { Sense::click() });
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Voice {}", d.name)));
            let color = rgb(d.color);
            let t = ui.ctx().animate_bool_responsive(id.with("on"), on);
            let p = ui.painter();
            p.rect_filled(rect, rd(10.0), surface(ui, &r, pal().panel).lerp_to_gamma(pal().panel.lerp_to_gamma(color, 0.35), t));
            p.rect_stroke(rect, rd(10.0), Stroke::new(1.0 + t, pal().card_edge.lerp_to_gamma(color, t.max(0.25))), StrokeKind::Inside);
            badge(p, rect.min + vec2(28.0, 28.0), 36.0, icons::channel(&d.icon), color);
            let name = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top() + 52.0), pos2(rect.right() - 10.0, rect.bottom() - 10.0));
            line(p, name, Align::Min, &d.name, strong(14.5), pal().text);
            ring(ui, &r, 10.0);
            let near = ui.rect_contains_pointer(rect) && !dragging::<DraggedVoice>(ui);
            if near || r.has_focus() {
                let at = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + 20.0), Vec2::splat(30.0));
                let e = ui.interact(at, id.with("edit"), Sense::click());
                if icon_button_at(ui, at, e, icons::EDIT, if own { "Edit this voice" } else { "Look inside, and make your own copy" }).clicked() {
                    self.page = Page::Disguise(d.id);
                }
            } else if let Some(k) = c.hotkey(Action::Wear(d.id)).or(c.hotkey(Action::WearHeld(d.id))) {
                let room = Rect::from_min_max(pos2(rect.left() + 50.0, rect.top() + 12.0), pos2(rect.right() - 10.0, rect.top() + 32.0));
                line(p, room, Align::Max, &keys_name(&k), plain(12.0), pal().dim);
            }
            if r.drag_started() {
                r.dnd_set_drag_payload(DraggedVoice(d.id));
            }
            if r.dragged() {
                ghost(ui, id.with("ghost"), icons::channel(&d.icon), &d.name, color);
            }
            if dragged.is_some() {
                place(ui, rect, rd(10.0), pal().accent, dragged == Some(n));
            }
            if r.clicked() {
                if let Some(m) = target.mic(&mut c.params) {
                    m.worn = Worn { on: !on, id: d.id };
                }
            }
        }
    }

    /// Makes a voice of one's own and opens it.
    fn new_disguise(&mut self, ui: &Ui, c: &mut Config, d: Disguise) {
        match c.params.add_disguise(d) {
            Some(id) => {
                self.page = Page::Disguise(id);
                self.naming = true;
            }
            None => self.say(ui, icons::INFO, format!("{MAX_OWN} voices of your own is the most there can be.")),
        }
    }

    fn choose_voice(&self) {
        #[cfg(windows)]
        {
            let state = self.state.clone();
            let kind = crate::win::pick::Kind { name: "Voices", files: "*.sirvoice;*.json" };
            crate::win::pick::open("Import a voice", kind, true, move |files| files.iter().for_each(|f| state.import_voice(f)));
        }
    }

    // ---- one voice ----

    pub(super) fn disguise(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: DisguiseId) {
        let Some(mut d) = c.params.disguise(id).cloned() else { return };
        let own = id >= OWN;
        if self.dressing.open.as_ref().is_none_or(|o| o.id != id) {
            (self.dressing.open, self.dressing.aside) = (Some(d.clone()), None);
        }
        let target = self.dressed(c);
        let before = d.clone();
        let color = rgb(d.color);
        let worn = target.mic(&mut c.params).map(|m| m.worn).unwrap_or_default();
        let on = worn == Worn { on: true, id };
        let mut gone = false;
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            if icon_button(ui, icons::LEFT, "Back to all voices", 34.0).clicked() {
                self.page = Page::Voices;
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            if own {
                self.face_and_name(ui, ("voice", id), rect, (&mut d.name, &mut d.icon, &mut d.color), "Voice");
            } else {
                badge(ui.painter(), rect.center(), 44.0, icons::channel(&d.icon), color);
                ui.add_space(4.0);
                ui.label(RichText::new(&d.name).font(strong(24.0)));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let more = icon_button(ui, icons::MORE, "More", 34.0);
                Popup::menu(&more).show(|ui| {
                    menu_fit(ui, 200.0, []);
                    if menu_row(ui, icons::COPY, "Duplicate", false).clicked() {
                        self.new_disguise(ui, c, Disguise { name: format!("{} copy", d.name).chars().take(40).collect(), ..d.clone() });
                    }
                    if menu_row(ui, icons::SAVE, "Save as a file", false).clicked() {
                        #[cfg(windows)]
                        {
                            let (state, text) = (self.state.clone(), disguises::export(&d));
                            let kind = crate::win::pick::Kind { name: "Voices", files: "*.sirvoice" };
                            crate::win::pick::save("Save this voice", kind, format!("{}.sirvoice", d.name), "sirvoice", move |p| {
                                let ok = std::fs::write(p, text).is_ok();
                                state.tell(ok, if ok { "Voice saved." } else { "The voice couldn't be saved there." });
                            });
                        }
                    }
                    if own && menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
                        gone = true;
                    }
                });
                if button(ui, if on { icons::STOP } else { icons::PLAY }, if on { "Take it off" } else { "Use this voice" }, Look::Main).clicked() {
                    if let Some(m) = target.mic(&mut c.params) {
                        m.worn = Worn { on: !on, id };
                    }
                }
                if let Some(m) = target.mic(&mut c.params) {
                    let ear = m.sidetone.on;
                    if button(ui, icons::EAR, "Hear yourself", if ear { Look::Main } else { Look::Plain }).on_hover_text("Plays your voice in your headphones, with this voice once it is used.").clicked() {
                        m.sidetone.on = !ear;
                    }
                }
            });
        });
        if gone {
            self.remove_disguise(ui, c, id);
            return;
        }
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).id_salt(("disguise", id)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            if own {
                self.compare(ui, &mut d, color);
            } else {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        glyph(ui, icons::INFO, 18.0, pal().accent);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(ui, icons::COPY, "Make my own copy", Look::Main).clicked() {
                                self.new_disguise(ui, c, Disguise { name: format!("My {}", d.name.to_lowercase()), ..d.clone() });
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new("Ready-made voices stay as they are. Make a copy to change anything.").truncate()));
                        });
                    });
                });
            }
            let locked = !own || self.dressing.aside.is_some();
            let fx = std::cell::RefCell::new(&mut d.fx);
            let cards = GROUPS.iter().map(|g| {
                let fx = &fx;
                Box::new(move |ui: &mut Ui| {
                    let mut fx = fx.borrow_mut();
                    let usual = Fx::default();
                    let active = g.parts.iter().any(|p| p.key != "note" && !p.key.ends_with("_hz") && !p.key.ends_with("_ms") && p.key != "echo_back" && p.key != "room_size" && p.get(&fx) != p.get(&usual));
                    heading(ui, icons::channel(g.glyph), g.name, g.about, if active { color } else { pal().dim }, |_| {});
                    ui.add_enabled_ui(!locked, |ui| {
                        for p in g.parts {
                            slide_on(ui, p.label, (p.of)(&mut fx), Scale { range: p.range.clone(), log: p.log, rest: p.get(&usual), room: 112.0, hint: p.hint }, color, unit(p));
                            if p.key == "robot" {
                                let w = ui.available_width();
                                segments(ui, &mut fx.carrier, &[(Carrier::Hum, "", "One note"), (Carrier::Chord, "", "Chord")], w, color);
                                switch_row(ui, &mut fx.follow, color, "The robot follows your melody");
                            }
                        }
                    });
                }) as Card
            }).collect();
            grid(ui, "voice parts", 2, cards);
            card(ui, |ui| {
                heading(ui, icons::KEYS, "Keyboard shortcuts for this voice", "For SiR Mic. They work while you're in a game.", color, |_| {});
                ui.horizontal(|ui| {
                    let w = ((ui.available_width() - gap()) / 2.0).min(280.0);
                    for (label, action) in [("On and off", Action::Wear(id)), ("Only while held", Action::WearHeld(id))] {
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(RichText::new(label).size(13.0).color(pal().dim));
                            self.key_button(ui, c, status, action, w);
                        });
                    }
                });
            });
        });
        if d != before {
            if let Some(live) = c.params.disguises.iter_mut().find(|o| o.id == id) {
                *live = d;
            }
        }
    }

    /// The voice as it was against the voice as it is.
    fn compare(&mut self, ui: &mut Ui, d: &mut Disguise, color: Color32) {
        let Some(old) = self.dressing.open.as_ref().map(|o| o.fx.clone()) else { return };
        let now = self.dressing.aside.as_ref().unwrap_or(&d.fx);
        let changed = *now != old;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(changed, |ui| {
                    let mut before = self.dressing.aside.is_some();
                    let was = before;
                    ui.label(RichText::new("Compare").color(pal().dim));
                    segments(ui, &mut before, &[(true, "", "A: before"), (false, "", "B: now")], 220.0, color);
                    if before != was {
                        if before {
                            self.dressing.aside = Some(std::mem::replace(&mut d.fx, old.clone()));
                        } else if let Some(fx) = self.dressing.aside.take() {
                            d.fx = fx;
                        }
                    }
                    if button(ui, icons::UNDO, "Undo changes", Look::Plain).on_hover_text("Back to how it was when you opened this page.").clicked() {
                        (d.fx, self.dressing.aside) = (old, None);
                    }
                });
                let text = if self.dressing.aside.is_some() {
                    "You hear the voice as it was. Choose B to go on."
                } else if changed {
                    "Changes are kept by themselves."
                } else {
                    "Use the voice and turn on \u{201c}Hear yourself\u{201d}, then move the sliders."
                };
                ui.add(Label::new(RichText::new(text).size(13.0).color(pal().faint)).truncate());
            });
        });
    }

    fn remove_disguise(&mut self, ui: &Ui, c: &mut Config, id: DisguiseId) {
        let Some(at) = c.params.disguises.iter().position(|d| d.id == id) else { return };
        let mut d = c.params.disguises[at].clone();
        // Not the old one that was only being listened to.
        d.fx = self.dressing.aside.take().unwrap_or(d.fx);
        self.dressing.open = None;
        let keys = c.hotkeys.iter().filter(|h| matches!(h.0, Action::Wear(i) | Action::WearHeld(i) if i == id)).copied().collect();
        c.params.remove_disguise(id);
        c.tidy_keys();
        self.page = Page::Voices;
        self.gone(ui, d.name.clone(), Removed { at, keys, ..Removed::of(Gone::Disguise(d)) });
    }

    /// On a mic's own page: what it wears, and the way to the voices.
    pub(super) fn disguise_card(&mut self, ui: &mut Ui, c: &mut Config, target: Target, color: Color32) {
        let Some(m) = target.mic(&mut c.params) else { return };
        let mut worn = m.worn;
        let name = c.params.disguise(worn.id).map_or(String::new(), |d| d.name.clone());
        card(ui, |ui| {
            let hint = "Makes you sound like someone or something else. It comes after noise cancellation and before the equalizer.";
            heading(ui, icons::CHANGER, "Voice changer", hint, if worn.on { color } else { pal().dim }, |ui| {
                switch(ui, &mut worn.on, color, "Voice changer");
            });
            ui.horizontal(|ui| {
                if button(ui, icons::CHANGER, "Choose a voice", Look::Plain).clicked() {
                    self.dressing.mic = if let Target::Voice(id) = target { Some(id) } else { None };
                    self.page = Page::Voices;
                }
                ui.label(RichText::new(if worn.on { format!("On: {name}") } else { format!("Off. Last used: {name}") }).color(if worn.on { pal().text } else { pal().dim }));
            });
        });
        if let Some(m) = target.mic(&mut c.params) {
            m.worn = worn;
        }
    }
}

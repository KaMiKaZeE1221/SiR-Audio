use super::theme::*;
use super::widgets::*;
use super::*;

pub fn device_pick(ui: &mut Ui, id: &str, chosen: &mut Option<DeviceRef>, list: &[DeviceRef], none: &str) {
    let text = chosen.as_ref().map_or(none.to_string(), |d| {
        if list.is_empty() || list.iter().any(|l| l.id == d.id) { d.name.clone() } else { format!("{} (unplugged)", d.name) }
    });
    ComboBox::from_id_salt(id).width(ui.available_width() - 4.0).truncate().selected_text(text).show_ui(ui, |ui| {
        ui.selectable_value(chosen, None, none);
        for d in list {
            ui.selectable_value(chosen, Some(d.clone()), &d.name);
        }
    });
}

fn vk(key: Key) -> Option<u32> {
    let name = key.name();
    let b = name.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        return Some(b[0] as u32);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(0x6F + n);
    }
    Some(match key {
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::End => 0x23,
        Key::Home => 0x24,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Space => 0x20,
        _ => return None,
    })
}

fn vk_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x20 => "Space".into(),
        0x21..=0x28 => ["Page Up", "Page Down", "End", "Home", "Left", "Up", "Right", "Down"][vk as usize - 0x21].into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        _ => format!("Key {vk}"),
    }
}

fn hotkey_name(h: &Hotkey) -> String {
    let mut s = String::new();
    for (on, name) in [(h.ctrl, "Ctrl + "), (h.alt, "Alt + "), (h.shift, "Shift + ")] {
        if on {
            s += name;
        }
    }
    s + &vk_name(h.key)
}

impl App {
    pub(super) fn settings(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.label(RichText::new("Settings").font(strong(26.0)));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.columns(2, |cols| {
                self.devices(&mut cols[0], c, status);
                self.behaviour(&mut cols[1], c);
            });
        });
    }

    fn devices(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let d = &mut c.devices;
        let pick = |ui: &mut Ui, title: &str, hint: &str, chosen: &mut Option<DeviceRef>, list: &[DeviceRef], none: &str| {
            card(ui, |ui| {
                ui.label(RichText::new(title).font(strong(16.0)));
                ui.add(Label::new(RichText::new(hint).size(13.0).color(DIM)).wrap().halign(Align::Min));
                device_pick(ui, title, chosen, list, none);
            });
        };
        let (outs, ins) = (&status.outputs, &status.inputs);
        pick(ui, "You listen on", "Your headphones or speakers.", &mut d.output, outs, "Choose an output");
        pick(ui, "Spare output", "Any output you don't listen on, such as a monitor with no speakers. Your apps play into it, muted, and the mixer picks the sound up from there. No extra driver needed.", &mut d.spare, outs, "Choose an output");
        pick(ui, "Microphone", "Your real mic.", &mut d.mic, ins, "None");
        pick(ui, "Send mic to", "A virtual cable that Discord and games can use as their microphone.", &mut d.mic_out, outs, "Not sent");
        pick(ui, "Send stream mix to", "A second virtual cable, or another output, that OBS captures. Used in streamer mode.", &mut d.stream_out, outs, "Not sent");
        if let Some(p) = c.device_problem() {
            ui.add(Label::new(RichText::new(p).color(WARN)).wrap().halign(Align::Min));
        }
    }

    fn behaviour(&mut self, ui: &mut Ui, c: &mut Config) {
        card(ui, |ui| {
            ui.label(RichText::new("New apps go to").font(strong(16.0)));
            ui.add(Label::new(RichText::new("Discord and similar start in Chat; browsers and music players start in Media.").size(13.0).color(DIM)).wrap().halign(Align::Min));
            let name = c.catch_all.map_or("Left alone", |i| CHANNEL_NAMES[i]);
            ComboBox::from_id_salt("catch all").width(180.0).selected_text(name).show_ui(ui, |ui| {
                for (i, n) in CHANNEL_NAMES.iter().enumerate() {
                    ui.selectable_value(&mut c.catch_all, Some(i), *n);
                }
                ui.selectable_value(&mut c.catch_all, None, "Left alone");
            });
            if !c.rules.is_empty() && ui.button("Forget where I moved apps").clicked() {
                c.rules.clear();
            }
        });
        card(ui, |ui| {
            ui.label(RichText::new("Keyboard shortcuts").font(strong(16.0)));
            ui.add(Label::new(RichText::new("These work while you're in a game. Click one, then press the keys. Esc cancels.").size(13.0).color(DIM)).wrap().halign(Align::Min));
            for a in Action::ALL {
                ui.horizontal(|ui| {
                    let bound = c.hotkeys.get(&a).copied();
                    ui.label(a.label());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if bound.is_some() && ui.small_button("Clear").clicked() {
                            c.hotkeys.remove(&a);
                        }
                        let text = if self.capturing == Some(a) {
                            "Press keys".into()
                        } else {
                            bound.map_or("Not set".into(), |h| hotkey_name(&h))
                        };
                        let ink = if bound.is_some() { TEXT } else { DIM };
                        if ui.add(Button::new(RichText::new(text).color(ink)).min_size(vec2(120.0, 26.0))).clicked() {
                            self.capturing = Some(a);
                        }
                    });
                });
            }
        });
        if let Some(a) = self.capturing {
            let press = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            match press {
                Some((Key::Escape, _)) => self.capturing = None,
                Some((key, m)) => {
                    if let Some(k) = vk(key) {
                        let h = Hotkey { ctrl: m.ctrl, alt: m.alt, shift: m.shift, key: k };
                        // A bare letter would swallow normal typing everywhere.
                        if h.ctrl || h.alt || (0x70..=0x87).contains(&k) {
                            c.hotkeys.retain(|_, v| *v != h);
                            c.hotkeys.insert(a, h);
                            self.capturing = None;
                        } else {
                            self.say(ui, "Include Ctrl or Alt, or use a function key.");
                        }
                    }
                }
                None => {}
            }
        }
        card(ui, |ui| {
            ui.label(RichText::new("Windows").font(strong(16.0)));
            ui.horizontal(|ui| {
                switch(ui, &mut c.close_to_tray, HUES[3], "Keep running in the tray when closed");
                ui.label("Keep running in the tray when closed");
            });
            #[cfg(windows)]
            {
                use crate::win::system;
                let mut auto = system::autostart();
                ui.horizontal(|ui| {
                    if switch(ui, &mut auto, HUES[3], "Start with Windows").changed() {
                        system::set_autostart(auto);
                    }
                    ui.label("Start with Windows");
                });
                if let Some(o) = &c.devices.output {
                    if ui.button("Make my output the Windows default").on_hover_text(&o.name).clicked() {
                        let ok = system::set_default_output(&o.id);
                        self.say(ui, if ok { "Done. Windows now plays there by default." } else { "Windows refused that change." });
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_and_names_agree() {
        for (key, name) in [(Key::M, "M"), (Key::Num7, "7"), (Key::F10, "F10"), (Key::ArrowUp, "Up"), (Key::PageUp, "Page Up"), (Key::ArrowDown, "Down")] {
            assert_eq!(vk_name(vk(key).unwrap()), name);
        }
        assert_eq!(vk(Key::F1), Some(0x70));
        assert_eq!(vk(Key::Escape), None);
    }
}

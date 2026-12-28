//! Choosing keyboard shortcuts.
use super::*;

const ESC: u32 = 0x1B;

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
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A..=0x6F => ["Num *", "Num +", "Num Enter", "Num -", "Num .", "Num /"][vk as usize - 0x6A].into(),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x1B => "Esc".into(),
        0x2C => "Print Screen".into(),
        0x90 => "Num Lock".into(),
        0x91 => "Scroll Lock".into(),
        0xAD..=0xB7 => [
            "Mute key", "Volume down key", "Volume up key", "Next track", "Previous track", "Stop key", "Play key", "Mail key", "Media key", "App key 1", "App key 2",
        ][vk as usize - 0xAD]
            .into(),
        _ => layout_name(vk).unwrap_or_else(|| format!("Key {vk}")),
    }
}

/// What the keyboard layout calls a key, such as "ö" or "-".
fn layout_name(vk: u32) -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_CHAR};
        let c = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0xFFFF;
        return char::from_u32(c).filter(|c| !c.is_control()).map(String::from);
    }
    #[cfg(not(windows))]
    None.filter(|_: &String| vk > 0)
}

pub fn keys_name(h: &Hotkey) -> String {
    let mut s = String::new();
    for (on, name) in [(h.ctrl, "Ctrl + "), (h.alt, "Alt + "), (h.shift, "Shift + ")] {
        if on {
            s += name;
        }
    }
    s + &vk_name(h.key)
}

impl App {
    /// The keys of one shortcut. Click to change them.
    pub(super) fn key_button(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, action: Action, width: f32) {
        let bound = c.hotkey(action);
        let refused = bound.is_some() && status.refused.contains(&action);
        let waiting = self.capturing == Some(action);
        let id = ui.scope_id().with(("keys", action));
        let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
        let r = ui.interact(rect, id, Sense::click());
        let text = match bound {
            _ if waiting => "Press keys".to_string(),
            Some(h) => keys_name(&h),
            None => "Not set".into(),
        };
        let said = format!("{}: {text}", action.label(&c.params));
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
        let p = ui.painter();
        let rest = if bound.is_some() { pal().raised } else { pal().well };
        p.rect_filled(rect, rd(7.0), surface(ui, &r, rest));
        let (edge, ink) = match () {
            _ if waiting => (pal().accent, pal().accent),
            _ if refused => (pal().warn, pal().warn),
            _ if bound.is_some() => (pal().edge, pal().text),
            _ => (pal().line, pal().faint),
        };
        p.rect_stroke(rect, rd(7.0), Stroke::new(1.0, edge), StrokeKind::Inside);
        let clear = Rect::from_min_max(pos2(rect.right() - 28.0, rect.top()), rect.max).shrink(3.0);
        let show_clear = bound.is_some() && !waiting && ui.rect_contains_pointer(rect);
        let mut room = rect.shrink2(vec2(8.0, 0.0));
        if refused {
            icon(p, pos2(rect.left() + 15.0, rect.center().y), icons::WARN, 15.0, pal().warn);
            room.min.x += 18.0;
        }
        if show_clear {
            room.max.x = clear.left();
        }
        line(p, room, Align::Center, &text, plain(13.5), ink);
        ring(ui, &r, 7.0);
        if show_clear {
            let x = ui.interact(clear, id.with("clear"), Sense::click());
            if icon_button_at(ui, clear, x, icons::CLOSE, "Remove this shortcut").clicked() {
                c.bind(action, None);
                return;
            }
        }
        if r.clicked() {
            self.conflict = None;
            self.capturing = (!waiting).then_some(action);
            self.state.status.lock().unwrap().pressed = None;
        }
        if waiting {
            r.on_hover_text("Press the keys you want, or Esc to cancel. Typing keys need Ctrl or Alt; number pad, function and media keys don't.");
        } else if refused {
            r.on_hover_text("Another program already uses these keys, so Windows won't let SiR Audio have them. Choose others, or close that program.");
        } else {
            r.on_hover_text(action.label(&c.params));
        }
    }

    /// Listens for the keys of the shortcut being changed.
    pub(super) fn capture(&mut self, ui: &mut Ui, c: &mut Config) {
        self.ask_about_conflict(ui, c);
        if self.capturing.is_some() && !ui.input(|i| i.focused) {
            self.capturing = None;
        }
        self.state.choosing_keys.store(self.capturing.is_some(), Relaxed);
        let Some(action) = self.capturing else { return };
        let press = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                // These three arrive as commands instead of keys.
                Event::Copy => Some((Key::C, i.modifiers)),
                Event::Cut => Some((Key::X, i.modifiers)),
                Event::Paste(_) => Some((Key::V, i.modifiers)),
                _ => None,
            })
        });
        // Windows can tell the number pad from the row above the letters, and
        // knows media keys; the window's own events can't.
        let (heard, hears) = {
            let mut s = self.state.status.lock().unwrap();
            (s.pressed.take(), s.hears_keys)
        };
        let keys = if hears {
            heard
        } else {
            let Some((key, m)) = press else { return };
            if key != Key::Escape && vk(key).is_none() {
                self.say(ui, icons::INFO, "That key can't be used in a shortcut.");
            }
            let code = if key == Key::Escape { Some(ESC) } else { vk(key) };
            code.map(|key| Hotkey { ctrl: m.ctrl, alt: m.alt, shift: m.shift, key })
        };
        let Some(keys) = keys else { return };
        if keys.key == ESC {
            self.capturing = None;
            return;
        }
        // On its own it would be pressed all the time while typing.
        if !keys.allowed() {
            self.say(ui, icons::INFO, format!("{} is for typing, so add Ctrl or Alt. Number pad, function and media keys work alone.", keys_name(&keys)));
            return;
        }
        match c.used_by(keys).filter(|a| *a != action) {
            Some(owner) => self.conflict = Some((action, keys, owner)),
            None => c.bind(action, Some(keys)),
        }
        self.capturing = None;
    }

    fn ask_about_conflict(&mut self, ui: &mut Ui, c: &mut Config) {
        let Some((action, keys, owner)) = self.conflict else { return };
        let mut answer = None;
        let shown = Modal::new(Id::unique("conflict")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            heading(ui, icons::KEYS, "Those keys are taken", "", pal().warn, |_| {});
            ui.label(format!("{} is already the shortcut for “{}”.", keys_name(&keys), owner.label(&c.params)));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if button(ui, "", "Use it here instead", Look::Main).clicked() {
                    answer = Some(true);
                }
                if button(ui, "", "Leave it", Look::Plain).clicked() {
                    answer = Some(false);
                }
            });
        });
        if shown.should_close() {
            answer = answer.or(Some(false));
        }
        if let Some(take) = answer {
            if take {
                c.bind(action, Some(keys));
            }
            self.conflict = None;
        }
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
        assert_eq!([0x6B, 0x64, 0xAF].map(vk_name), ["Num +", "Num 4", "Volume up key"]);
    }
}

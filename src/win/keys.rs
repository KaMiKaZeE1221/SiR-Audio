//! Shortcuts on a single key, such as + on the number pad.
//!
//! Registering such a key with Windows would take it away from the game and
//! every other program. Instead we listen along (Raw Input), which changes
//! nothing about where the key goes. Only assigned keys are looked at; all
//! others are dropped at once and never stored or logged.
use crate::config::{Action, Hotkey, State};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Default)]
struct Heard {
    want: Vec<(Action, Hotkey)>,
    /// Waiting for new shortcut keys, so any key will do.
    choosing: bool,
    /// Assigned keys that are down, to tell a press from holding on.
    down: HashSet<u32>,
    fired: Vec<(Action, u32)>,
    pressed: Option<Hotkey>,
}

thread_local! {
    static HEARD: RefCell<Heard> = RefCell::default();
}

/// Whether the main key of a shortcut is down.
pub fn is_down(key: u32) -> bool {
    // With Num Lock off, the number pad has other codes.
    const OFF: [u32; 10] = [0x2D, 0x23, 0x28, 0x22, 0x25, 0x0C, 0x27, 0x24, 0x26, 0x21];
    let other = match key {
        0x60..=0x69 => OFF[key as usize - 0x60],
        0x6E => 0x2E,
        _ => key,
    };
    let down = |k: u32| unsafe { GetAsyncKeyState(k as i32) } < 0;
    down(key) || down(other)
}

pub struct Ears {
    window: HWND,
    on: bool,
    /// When to ask Windows again after it said no.
    retry: Option<Instant>,
}

/// The number pad by position, because with Num Lock off Windows reports its
/// keys as Home, Up and so on.
fn number_pad(scan: u16, extended: bool) -> Option<u32> {
    Some(match (scan, extended) {
        (0x35, true) => 0x6F,
        (_, true) => return None,
        (0x37, _) => 0x6A,
        (0x4E, _) => 0x6B,
        (0x4A, _) => 0x6D,
        (0x53, _) => 0x6E,
        (0x52, _) => 0x60,
        (0x4F..=0x51, _) => 0x61 + (scan - 0x4F) as u32,
        (0x4B..=0x4D, _) => 0x64 + (scan - 0x4B) as u32,
        (0x47..=0x49, _) => 0x67 + (scan - 0x47) as u32,
        _ => return None,
    })
}

/// One key going down or up, with the modifiers held at that moment.
fn hear(h: &mut Heard, key: u32, up: bool, m: (bool, bool, bool)) {
    // Modifiers alone, and the filler Windows sends around some keys.
    if matches!(key, 0 | 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xFF) {
        return;
    }
    if h.choosing {
        if !up {
            h.pressed = Some(Hotkey { ctrl: m.0, alt: m.1, shift: m.2, key });
        }
        return;
    }
    let keys = Hotkey { ctrl: m.0, alt: m.1, shift: m.2, key };
    if up {
        h.down.remove(&key);
    } else if let Some((action, _)) = h.want.iter().find(|w| w.1 == keys) {
        if h.down.insert(key) || action.repeats() {
            h.fired.push((*action, key));
        }
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_INPUT {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let got = GetRawInputData(HRAWINPUT(l.0 as *mut _), RID_INPUT, Some(&mut raw as *mut _ as *mut _), &mut size, size_of::<RAWINPUTHEADER>() as u32);
        if got != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
            let k = raw.data.keyboard;
            let flags = k.Flags as u32;
            let key = number_pad(k.MakeCode, flags & RI_KEY_E0 != 0).unwrap_or(k.VKey as u32);
            let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let m = (held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT));
            HEARD.with(|h| hear(&mut h.borrow_mut(), key, flags & RI_KEY_BREAK != 0, m));
        }
    }
    // Windows cleans up after the message in here.
    DefWindowProcW(window, message, w, l)
}

fn listen(window: Option<HWND>) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        // Also while another program is in front. Without RIDEV_NOLEGACY every
        // program keeps getting its keys.
        dwFlags: if window.is_some() { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: window.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// The window that gets this program's keyboard input. There is only one for the
/// whole program, whoever asked last.
fn listener() -> Option<(HWND, RAWINPUTDEVICE_FLAGS)> {
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let mut list = [RAWINPUTDEVICE::default(); 16];
    let mut n = list.len() as u32;
    let got = unsafe { GetRegisteredRawInputDevices(Some(list.as_mut_ptr()), &mut n, size) };
    let all = if got == u32::MAX { &[] } else { &list[..got as usize] };
    all.iter().find(|d| (d.usUsagePage, d.usUsage) == (1, 6)).map(|d| (d.hwndTarget, d.dwFlags))
}

/// Whether single keys really reach us, asked of Windows. For the tests.
#[doc(hidden)]
pub fn listening() -> bool {
    listener().is_some_and(|(window, flags)| {
        let mut name = [0; 32];
        let n = unsafe { GetClassNameW(window, &mut name) } as usize;
        String::from_utf16_lossy(&name[..n]) == "SiRAudioKeys" && flags.contains(RIDEV_INPUTSINK)
    })
}

impl Ears {
    /// Has to be used on the thread that makes it, which must handle messages.
    pub fn new() -> Option<Self> {
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let class = w!("SiRAudioKeys");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(handle), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let window = CreateWindowExW(Default::default(), class, w!(""), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None).ok()?;
            Some(Self { window, on: false, retry: None })
        }
    }

    /// Windows gives a program's keyboard input to one window only. The window
    /// library asks for it too, when the first window opens, which can be long
    /// after we did. So having asked once isn't enough.
    fn listen(&mut self, on: bool, state: &State) {
        let ours = || listener().is_some_and(|l| l.0 == self.window);
        if !on {
            if self.on && ours() {
                listen(None);
            }
            (self.on, self.retry) = (false, None);
            state.status.lock().unwrap().deaf = false;
            return;
        }
        let had = self.on;
        if had && ours() || self.retry.is_some_and(|t| t > Instant::now()) {
            return;
        }
        self.on = listen(Some(self.window)) && ours();
        // Not the same line every few seconds.
        if self.on || self.retry.is_none() {
            let why = if had { "Something else in the app took the keyboard. " } else { "" };
            note!("{why}Listening for shortcuts on single keys: {}", if self.on { "ready" } else { "Windows refused" });
        }
        self.retry = (!self.on).then(|| Instant::now() + Duration::from_secs(3));
        state.status.lock().unwrap().deaf = !self.on;
    }

    /// Call often. Listens only while there is something to listen for, and
    /// returns what the pressed keys ask for.
    pub fn update(&mut self, state: &State) -> Vec<(Action, u32)> {
        let choosing = state.choosing_keys.load(Relaxed);
        let want: Vec<_> = state.peek(|c| c.hotkeys.iter().filter(|h| h.1.shared()).copied().collect());
        let on = choosing || !want.is_empty();
        self.listen(on, state);
        HEARD.with(|h| {
            let mut h = h.borrow_mut();
            if h.want != want {
                for (action, keys) in want.iter().filter(|w| !h.want.contains(w)) {
                    note!("Shortcut {} = {}: shared with other programs", state.peek(|c| c.label(*action)), crate::ui::keys_name(keys));
                }
                h.want = want;
            }
            if h.choosing != choosing {
                (h.choosing, h.pressed) = (choosing, None);
                h.down.clear();
                h.fired.clear();
            }
            if let Some(keys) = h.pressed.take() {
                state.status.lock().unwrap().pressed = Some(keys);
            }
            std::mem::take(&mut h.fired)
        })
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        if self.on && listener().is_some_and(|l| l.0 == self.window) {
            listen(None);
        }
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Target;
    use crate::config::Config;

    const PLUS: Hotkey = Hotkey { ctrl: false, alt: false, shift: false, key: 0x6B };
    const NONE: (bool, bool, bool) = (false, false, false);

    #[test]
    fn only_assigned_keys_are_heard_and_holding_repeats_volume_only() {
        let (up, mute) = (Action::Up(Target::Master), Action::Mute(Target::Mic));
        let mut h = Heard { want: vec![(up, PLUS), (mute, Hotkey { key: 0x6D, ..PLUS })], ..Default::default() };
        for key in 0x08..0x6A {
            hear(&mut h, key, false, NONE);
        }
        assert!(h.fired.is_empty() && h.down.is_empty() && h.pressed.is_none(), "other keys leave no trace");
        hear(&mut h, 0x6B, false, (false, false, true));
        assert!(h.fired.is_empty(), "Shift makes it another shortcut");
        for _ in 0..3 {
            hear(&mut h, 0x6B, false, NONE);
            hear(&mut h, 0x6D, false, NONE);
        }
        assert_eq!(h.fired.iter().map(|f| f.0).collect::<Vec<_>>(), [up, mute, up, up]);
        hear(&mut h, 0x6D, true, NONE);
        hear(&mut h, 0x6D, false, NONE);
        assert_eq!(h.fired.len(), 5);
    }

    #[test]
    fn the_number_pad_is_the_same_with_num_lock_off() {
        assert_eq!(number_pad(0x4E, false), Some(0x6B));
        assert_eq!((0x47..=0x49).map(|s| number_pad(s, false).unwrap()).collect::<Vec<_>>(), [0x67, 0x68, 0x69]);
        assert_eq!(number_pad(0x52, false), Some(0x60));
        assert_eq!(number_pad(0x52, true), None, "the separate Insert key");
        assert_eq!(number_pad(0x35, false), None, "the slash next to Shift");
        assert_eq!(number_pad(0x35, true), Some(0x6F));
    }

    /// With numpad + assigned here, Windows still lets another program claim it,
    /// which it refuses for a key that has been taken away from the others.
    #[test]
    fn an_assigned_key_is_not_taken_from_other_programs() {
        let mut c = Config::default();
        c.bind(Action::Up(Target::Master), Some(PLUS));
        let state = State::new(c, None);
        let mut ears = Ears::new().unwrap();
        ears.update(&state);
        assert!(ears.on, "Windows lets us listen");
        assert_eq!(listener(), Some((ears.window, RIDEV_INPUTSINK)), "listening only, nothing held back");
        assert!(listening());

        // The window library asks for the keyboard as well when the first window
        // opens, and Windows then stops telling us. Up to 0.9.0 the shortcuts
        // were still shown, but did nothing until they were set again.
        let other = Ears::new().unwrap();
        let theirs = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_DEVNOTIFY, hwndTarget: other.window };
        for _ in 0..3 {
            unsafe { RegisterRawInputDevices(&[theirs], size_of::<RAWINPUTDEVICE>() as u32) }.unwrap();
            assert!(listener().unwrap().0 == other.window);
            ears.update(&state);
            assert_eq!(listener(), Some((ears.window, RIDEV_INPUTSINK)), "the shortcuts are deaf");
        }
        drop(other);
        assert!(listening());
        state.edit(|c| c.bind(Action::Up(Target::Master), None));
        ears.update(&state);
        assert!(!ears.on && listener().is_none(), "stops listening once nothing is assigned");
    }
}

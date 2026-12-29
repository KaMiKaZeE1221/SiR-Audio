//! How often the window is worth drawing. Nobody sees it when it is hidden,
//! minimized or completely covered, and in silence nothing on it moves.
use crate::config::State;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgnIndirect, DeleteObject, GetWindowRgnBox, NULLREGION, RGN_DIFF, RGN_ERROR};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Sight {
    /// The window being worked in.
    Front,
    Behind,
    /// Minimized, hidden, on another desktop or completely covered.
    Unseen,
}

static SIGHT: AtomicU8 = AtomicU8::new(0);
/// Set when the last frame saw nothing move.
static CALM: AtomicBool = AtomicBool::new(false);

/// When to draw again by itself. `moving` is whether anything on the page does.
pub fn next(moving: bool) -> Option<Duration> {
    CALM.store(!moving, Relaxed);
    wait(SIGHT.load(Relaxed), moving)
}

fn wait(sight: u8, moving: bool) -> Option<Duration> {
    match sight {
        s if s == Sight::Unseen as u8 => None,
        // Lists and messages still change now and then.
        _ if !moving => Some(Duration::from_millis(500)),
        s if s == Sight::Behind as u8 => Some(Duration::from_millis(50)),
        _ => Some(Duration::from_millis(33)),
    }
}

/// Keeps an eye on the window and wakes it when there is something to draw.
#[derive(Default)]
pub struct Watch {
    edits: u32,
    ticks: AtomicU32,
}

impl Watch {
    /// Call about every 60 ms. True if the window should draw now.
    pub fn tick(&mut self, state: &State, window: Option<HWND>) -> bool {
        let edits = state.edits.load(Relaxed);
        let changed = std::mem::replace(&mut self.edits, edits) != edits;
        let before = SIGHT.load(Relaxed);
        let Some(h) = window else { return false };
        // Going through all windows takes a moment, so not every time.
        let thorough = self.ticks.fetch_add(1, Relaxed) % 5 == 0;
        let now = if gone(h) {
            Sight::Unseen
        } else if unsafe { GetForegroundWindow() } == h {
            Sight::Front
        } else if thorough {
            if covered(h) { Sight::Unseen } else { Sight::Behind }
        } else {
            return before != Sight::Unseen as u8 && self.stirs(state, changed);
        } as u8;
        SIGHT.store(now, Relaxed);
        now != Sight::Unseen as u8 && (now != before || self.stirs(state, changed))
    }

    fn stirs(&self, state: &State, changed: bool) -> bool {
        CALM.load(Relaxed) && (changed || state.shared.loud())
    }
}

fn gone(h: HWND) -> bool {
    unsafe { !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || cloaked(h) }
}

/// On another virtual desktop, for example.
unsafe fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut _ as *mut _, 4).is_ok() && c != 0
}

unsafe fn bounds(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).ok()?;
    Some(r)
}

/// Whether the windows in front leave nothing of this one to see. When in
/// doubt, it counts as seen.
fn covered(h: HWND) -> bool {
    unsafe {
        let Some(own) = bounds(h) else { return false };
        let left = CreateRectRgnIndirect(&own);
        let mut all = false;
        let mut next = GetWindow(h, GW_HWNDPREV);
        while let Ok(w) = next {
            next = GetWindow(w, GW_HWNDPREV);
            let see_through = GetWindowLongW(w, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 != 0;
            // Nor any with a shape of its own.
            if see_through || gone(w) || GetWindowRgnBox(w, &mut RECT::default()) != RGN_ERROR {
                continue;
            }
            let Some(r) = bounds(w) else { continue };
            let part = CreateRectRgnIndirect(&r);
            all = CombineRgn(Some(left), Some(left), Some(part), RGN_DIFF) == NULLREGION;
            let _ = DeleteObject(part.into());
            if all {
                break;
            }
        }
        let _ = DeleteObject(left.into());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn nothing_is_drawn_unless_someone_can_see_it() {
        for moving in [false, true] {
            assert_eq!(wait(Sight::Unseen as u8, moving), None);
        }
        assert!(wait(0, true) < wait(1, true) && wait(1, true) < wait(1, false));
    }

    /// Two small windows far off the screen, one on top of the other.
    #[test]
    fn covered_and_hidden_windows_are_noticed() {
        let make = |x, size, extra| unsafe {
            CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | extra, w!("STATIC"), w!(""), WS_POPUP, x, -19_000, size, size, None, None, None, None).unwrap()
        };
        let show = |h, on| unsafe {
            let _ = ShowWindow(h, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            std::thread::sleep(Duration::from_millis(60));
        };
        let below = make(-19_000, 100, Default::default());
        assert!(gone(below));
        show(below, true);
        assert!(!gone(below) && !covered(below));
        let part = make(-19_050, 100, Default::default());
        show(part, true);
        assert!(!covered(below), "half of it still shows");
        let glass = make(-19_010, 200, WS_EX_LAYERED);
        show(glass, true);
        assert!(!covered(below), "one can see through that");
        let above = make(-19_010, 200, Default::default());
        show(above, true);
        assert!(covered(below) && !covered(above));

        // The whole way: covered means no frames, uncovered wakes it up.
        let state = State::new(Default::default(), None);
        let mut w = Watch::default();
        SIGHT.store(Sight::Behind as u8, Relaxed);
        state.edit(|_| {});
        assert!(!w.tick(&state, Some(below)));
        assert_eq!(next(true), None);
        assert!((0..20).all(|_| {
            state.edit(|_| {});
            !w.tick(&state, Some(below))
        }));
        show(above, false);
        assert!((0..5).any(|_| w.tick(&state, Some(below))));
        assert!(next(false).is_some());
        // Calm until something changes.
        assert!((0..20).all(|_| !w.tick(&state, Some(below))));
        // Other tests draw meanwhile, and may say that theirs is moving.
        assert!((0..20).any(|_| {
            next(false);
            state.edit(|_| {});
            w.tick(&state, Some(below))
        }));
        show(below, false);
        w.tick(&state, Some(below));
        assert_eq!(next(true), None);
        SIGHT.store(0, Relaxed);
        for h in [below, part, glass, above] {
            unsafe { DestroyWindow(h).unwrap() };
        }
    }
}

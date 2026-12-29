//! Tray icon, global shortcuts, start-up entry and other desktop odds and ends.
use crate::config::*;
use crate::params::*;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Set while there is a tray icon, so the window may go.
static TRAY: AtomicBool = AtomicBool::new(false);
/// The window was closed, but the mixer goes on in the tray. Without a window
/// there is nothing to draw, and its graphics memory is free for games.
static AWAY: AtomicBool = AtomicBool::new(false);
/// Asks for the window to be opened again.
static OPEN: AtomicBool = AtomicBool::new(false);
static VIEW: Mutex<Option<eframe::egui::Context>> = Mutex::new(None);
static SEAT: Mutex<Option<Seat>> = Mutex::new(None);

/// Where the window was.
#[derive(Clone, Copy)]
struct Seat {
    at: Option<eframe::egui::Pos2>,
    size: Option<eframe::egui::Vec2>,
    maximized: bool,
}

pub(super) fn view() -> Option<eframe::egui::Context> {
    VIEW.lock().unwrap().clone()
}

pub fn repaint() {
    if let Some(ctx) = view() {
        ctx.request_repaint();
    }
}

/// Called when the window is about to close for good.
pub fn stay_in_tray(now: eframe::egui::ViewportInfo) {
    if TRAY.load(Relaxed) {
        let maximized = now.maximized == Some(true);
        // Of a maximized window only the screen is worth remembering.
        *SEAT.lock().unwrap() = Some(Seat { at: now.outer_rect.map(|r| r.min), size: now.inner_rect.map(|r| r.size()).filter(|_| !maximized), maximized });
        AWAY.store(true, Relaxed);
    }
}

/// Puts a window back where the last one was, if there is still a screen.
pub fn take_seat(mut v: eframe::egui::ViewportBuilder) -> eframe::egui::ViewportBuilder {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    let Some(s) = *SEAT.lock().unwrap() else { return v };
    if let Some(at) = s.at {
        let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
        let title = POINT { x: ((at.x + 60.0) * scale) as i32, y: ((at.y + 15.0) * scale) as i32 };
        if unsafe { !MonitorFromPoint(title, MONITOR_DEFAULTTONULL).is_invalid() } {
            v = v.with_position(at);
        }
    }
    if let Some(size) = s.size {
        v = v.with_inner_size(size);
    }
    v.with_maximized(s.maximized)
}

/// After the window closed: false if the app is done, true once the window is
/// wanted again.
pub fn wait_in_tray() -> bool {
    WINDOW.store(0, Relaxed);
    *VIEW.lock().unwrap() = None;
    if !AWAY.load(Relaxed) {
        return false;
    }
    note!("In the tray");
    while !OPEN.swap(false, Relaxed) {
        // Other programs send messages to every window, and wait for the answer.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    AWAY.store(false, Relaxed);
    true
}

/// Brings the window forward, or opens it again.
fn show() {
    match window() {
        Some(h) if !AWAY.load(Relaxed) => {
            show_window(h);
            repaint();
        }
        _ => OPEN.store(true, Relaxed),
    }
}

fn window() -> Option<HWND> {
    let h = WINDOW.load(Relaxed);
    (h != 0).then_some(HWND(h as *mut _))
}

fn show_window(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

/// True if no other copy is running. The claim lasts until this process ends.
fn claim() -> bool {
    unsafe {
        let Ok(made) = CreateMutexW(None, false, w!("Local\\SiRAudioMixer")) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(made);
            return false;
        }
    }
    true
}

const QUIT: windows::core::PCWSTR = w!("Local\\SiRAudioQuit");
const SHOW: windows::core::PCWSTR = w!("Local\\SiRAudioShow");

/// Lets `--restore` end this copy the same way the tray's Quit does. Closing the
/// window isn't enough, because that may only hide it.
pub fn listen_for_quit(state: Arc<State>) {
    std::thread::spawn(|| unsafe {
        let Ok(event) = CreateEventW(None, false, false, SHOW) else { return };
        while WaitForSingleObject(event, INFINITE).0 == 0 {
            show();
        }
    });
    std::thread::spawn(move || unsafe {
        let Ok(event) = CreateEventW(None, false, false, QUIT) else { return };
        if WaitForSingleObject(event, INFINITE).0 == 0 {
            super::runtime::shut_down(&state);
            std::process::exit(0);
        }
    });
}

/// `--restore`, for the installer: quits a running copy, then undoes whatever is
/// left. Returns 0 when done, 1 if the other copy won't quit, and 2 if some apps
/// can't be put back because they are closed; their names are printed.
pub fn restore() -> i32 {
    use std::io::Write;
    let start = Instant::now();
    while !claim() {
        if start.elapsed() > Duration::from_secs(15) {
            return 1;
        }
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, QUIT) {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Loaded only now, after the other copy has saved.
    let waiting = super::runtime::restore(&State::load());
    let _ = write!(std::io::stdout(), "{}", waiting.join(", "));
    if waiting.is_empty() { 0 } else { 2 }
}

/// A second copy brings the first one's window forward and gives up.
pub fn claim_single_instance() -> bool {
    if claim() {
        return true;
    }
    unsafe {
        if let Ok(h) = FindWindowW(None, w!("SiR Audio")) {
            show_window(h);
        } else if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, SHOW) {
            // The other copy may put its window in front.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
    false
}

pub fn attach_window(cc: &eframe::CreationContext<'_>, state: Arc<State>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        *VIEW.lock().unwrap() = Some(cc.egui_ctx.clone());
        WINDOW.store(h.hwnd.get(), Relaxed);
        // Asked for while it was opening: that has just been done.
        OPEN.store(false, Relaxed);
        ONCE.call_once(|| drop(std::thread::spawn(move || desktop(state))));
    }
}

/// Tray icon, shortcuts and the volume display. They get a thread of their own
/// because they have to keep working while the window is hidden.
fn desktop(state: Arc<State>) {
    let mut tray = add_tray(state.clone());
    // Only now can the window go: there is a way to get it back.
    TRAY.store(tray.is_some(), Relaxed);
    let mut watch = super::pace::Watch::default();
    let mut osd = super::osd::Osd::new();
    let mut keys = Shortcuts::default();
    let mut ears = super::keys::Ears::new();
    state.status.lock().unwrap().hears_keys = ears.is_some();
    let mut was_muted = false;
    loop {
        keys.update(&state);
        if let Some(e) = &mut ears {
            for action in e.update(&state) {
                act(action, &state, &mut osd);
            }
        }
        if watch.tick(&state, window()) {
            repaint();
        }
        let muted = state.peek(|c| c.params.mic.out.mute);
        if muted != was_muted {
            was_muted = muted;
            if let Some(t) = &mut tray {
                let _ = t.set_icon(tray_art(muted));
                let _ = t.set_tooltip(Some(if muted { "SiR Audio, mic muted" } else { "SiR Audio" }));
            }
        }
        if let Some(o) = &mut osd {
            o.serve(&state);
            o.tick();
        }
        unsafe {
            MsgWaitForMultipleObjects(None, false, 60, QS_ALLINPUT);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message != WM_HOTKEY {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                } else if let Some((action, _)) = keys.want.get((msg.wParam.0 as usize).wrapping_sub(1)) {
                    act(*action, &state, &mut osd);
                }
            }
        }
    }
}

fn act(action: Action, state: &State, osd: &mut Option<super::osd::Osd>) {
    let reading = state.edit(|c| {
        action.apply(&mut c.params);
        crate::ui::theme::set(&c.looks);
        c.show_volume.then(|| (reading(action, &mut c.params), c.popup.clone()))
    });
    if let (Some(o), Some((r, popup))) = (osd, reading) {
        o.show(r, &popup);
    }
}

/// What the volume display says after a shortcut.
pub(crate) fn reading(action: Action, p: &mut Params) -> super::osd::Reading {
    use crate::ui::{icons, theme};
    let Some(target) = action.target() else {
        let mix = p.chatmix;
        let value = match (mix.abs() * 100.0).round() as i32 {
            0 => "Centre".into(),
            v => format!("{v}% {}", if mix < 0.0 { "left" } else { "right" }),
        };
        return super::osd::Reading {
            icon: icons::CHATMIX,
            name: "ChatMix".into(),
            value,
            level: (mix + 1.0) / 2.0,
            centred: true,
            color: theme::pal().master.to_array()[..3].try_into().unwrap(),
            dimmed: false,
            shades: theme::shades(),
        };
    };
    let (_, color) = theme::look(target, p);
    let name = target.name(p);
    let f = target.fader(p).copied().unwrap_or_default();
    super::osd::Reading {
        icon: match (f.mute, target) {
            (true, Target::Mic) => icons::MIC_MUTED,
            (true, _) => icons::MUTED,
            _ => theme::look(target, p).0,
        },
        name,
        value: if f.mute { "Muted".into() } else { format!("{:.0}%", f.level * 100.0) },
        level: f.level,
        centred: false,
        color: color.to_array()[..3].try_into().unwrap(),
        dimmed: f.mute,
        shades: theme::shades(),
    }
}

/// The app's icon from the exe, or the one with the mute mark.
fn tray_art(muted: bool) -> Option<tray_icon::Icon> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let from_exe = tray_icon::Icon::from_resource(if muted { 2 } else { 1 }, Some((size, size)));
    from_exe.ok().or_else(|| {
        let art = crate::ui::app_mark();
        tray_icon::Icon::from_rgba(art.rgba, art.width, art.height).ok()
    })
}

fn add_tray(state: Arc<State>) -> Option<tray_icon::TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("Open SiR Audio", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&open).ok()?;
    menu.append(&quit).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("SiR Audio")
        .with_icon(tray_art(false)?)
        .build()
        .ok()?;
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show();
        }
    }));
    let (open, quit) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == open {
            show();
        } else if e.id == quit {
            // The window may be hidden and not drawing, so shut down from here.
            let state = state.clone();
            std::thread::spawn(move || {
                super::runtime::shut_down(&state);
                std::process::exit(0);
            });
        }
    })));
    Some(tray)
}

/// Keeps what Windows has registered in step with the settings. Only for keys
/// with Ctrl or Alt: registering takes them away from every other program.
#[derive(Default)]
struct Shortcuts {
    want: Vec<(Action, Hotkey)>,
    /// Which of them Windows accepted.
    held: Vec<bool>,
    retry: Option<Instant>,
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        for (i, _) in self.held.iter().enumerate().filter(|h| *h.1) {
            unsafe {
                let _ = UnregisterHotKey(None, i as i32 + 1);
            }
        }
    }
}

impl Shortcuts {
    /// Has to be called on the thread that receives the key presses.
    fn update(&mut self, state: &State) {
        let paused = state.choosing_keys.load(Relaxed);
        let wanted: Vec<_> = if paused { Vec::new() } else { state.peek(|c| c.hotkeys.iter().filter(|h| !h.1.shared()).copied().collect()) };
        let same = wanted == self.want;
        // Another program may have let go of a combination in the meantime.
        let again = self.retry.is_some_and(|t| t <= Instant::now());
        if same && !again {
            return;
        }
        if !same {
            for (i, held) in self.held.iter().enumerate() {
                if *held {
                    unsafe {
                        let _ = UnregisterHotKey(None, i as i32 + 1);
                    }
                }
            }
            self.want = wanted;
            self.held = vec![false; self.want.len()];
        }
        for (i, ((action, keys), held)) in self.want.iter().zip(&mut self.held).enumerate() {
            if !*held {
                *held = register(i as i32 + 1, *keys, action.repeats());
                if !again || *held {
                    let what = format!("{} = {}", state.peek(|c| action.label(&c.params)), crate::ui::keys_name(keys));
                    note!("Shortcut {what}: {}", if *held { "ready" } else { "another program has these keys" });
                }
            }
        }
        let refused: Vec<_> = self.want.iter().zip(&self.held).filter(|(_, held)| !**held).map(|(w, _)| w.0).collect();
        self.retry = (!refused.is_empty()).then(|| Instant::now() + Duration::from_secs(3));
        if !paused {
            state.status.lock().unwrap().refused = refused;
        }
    }
}

fn register(id: i32, h: Hotkey, repeats: bool) -> bool {
    let mut m = HOT_KEY_MODIFIERS(0);
    for (on, flag) in [(h.ctrl, MOD_CONTROL), (h.alt, MOD_ALT), (h.shift, MOD_SHIFT), (!repeats, MOD_NOREPEAT)] {
        if on {
            m |= flag;
        }
    }
    unsafe { RegisterHotKey(None, id, m, h.key) }.is_ok()
}

const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: windows::core::PCWSTR = w!("SiR Audio");

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let text = HSTRING::from(format!("\"{}\"", exe.display()));
        let bytes = (text.len() as u32 + 1) * 2;
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(text.as_ptr() as *const _), bytes);
    }
}

/// Makes the folder if need be, so that there is something to show.
pub fn open_folder(path: &std::path::Path) -> bool {
    let _ = std::fs::create_dir_all(path);
    std::process::Command::new("explorer.exe").arg(path).spawn().is_ok()
}

pub fn set_default_output(id: &str) -> bool {
    super::policy::set_default_output(id).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_goes_to_the_tray_and_comes_back() {
        use eframe::egui::{pos2, vec2, Rect, ViewportBuilder, ViewportInfo};
        let info = ViewportInfo { inner_rect: Some(Rect::from_min_size(pos2(40.0, 40.0), vec2(1100.0, 700.0))), ..Default::default() };
        // Without a tray icon there is no way back, so closing ends the app.
        TRAY.store(false, Relaxed);
        stay_in_tray(info.clone());
        assert!(!wait_in_tray());
        TRAY.store(true, Relaxed);
        for _ in 0..3 {
            stay_in_tray(info.clone());
            let asked = std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                show();
            });
            assert!(wait_in_tray());
            asked.join().unwrap();
            assert_eq!(take_seat(ViewportBuilder::default()).inner_size, Some(vec2(1100.0, 700.0)));
        }
        // Quit from the tray's menu, or closing without going there.
        assert!(!wait_in_tray());
        TRAY.store(false, Relaxed);
    }

    const RARE: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, key: 0x87 };

    /// Holds a combination on one thread, as another program would.
    #[test]
    fn refused_shortcuts_are_reported_and_tried_again() {
        let (tell, told) = std::sync::mpsc::channel::<()>();
        let (ready, is_ready) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            ready.send(register(1, RARE, true)).unwrap();
            let _ = told.recv();
            unsafe {
                let _ = UnregisterHotKey(None, 1);
            }
        });
        assert!(is_ready.recv().unwrap());
        let state = State::new(Config::default(), None);
        let action = Action::Up(Target::Channel(GAME));
        state.edit(|c| c.bind(action, Some(RARE)));
        let mut keys = Shortcuts::default();
        keys.update(&state);
        assert_eq!(state.status.lock().unwrap().refused, [action]);
        drop(tell);
        other.join().unwrap();
        keys.retry = Some(Instant::now());
        keys.update(&state);
        assert!(state.status.lock().unwrap().refused.is_empty());
        // Let go of while new keys are being chosen.
        state.choosing_keys.store(true, Relaxed);
        keys.update(&state);
        assert!(register(1, RARE, true));
        unsafe {
            let _ = UnregisterHotKey(None, 1);
        }
    }
}

//! Tray icon, global shortcuts, start-up entry and other desktop odds and ends.
use crate::config::*;
use crate::params::*;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Set while there is a tray icon, so the window may go.
static TRAY: AtomicBool = AtomicBool::new(false);
/// The window was closed, but the mixer goes on in the tray. Without a window
/// there is nothing to draw, and its graphics memory is free for games.
static AWAY: AtomicBool = AtomicBool::new(false);
/// Asks for the window to be opened again.
static OPEN: AtomicBool = AtomicBool::new(false);
/// The minimize button goes to the tray. Kept here because the window may not
/// wait for the settings while it answers Windows.
static LOWER: AtomicBool = AtomicBool::new(false);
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

/// Called when the window is about to close for good. `keep` is whether closing
/// it goes to the tray; minimizing may have decided that already.
pub fn closing(now: eframe::egui::ViewportInfo, keep: bool) {
    if keep || AWAY.load(Relaxed) {
        stay_in_tray(now);
    }
}

fn stay_in_tray(now: eframe::egui::ViewportInfo) {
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

/// For starting without a window at all: true once there is a tray icon to
/// open it from. Then `wait_in_tray` comes next.
pub fn begin_in_tray() -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while !TRAY.load(Relaxed) {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    AWAY.store(true, Relaxed);
    true
}

/// Sees the minimize button before the window does. Closing to the tray is the
/// same way the X takes, so there is only one way to go wrong.
unsafe extern "system" fn on_message(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // Windows uses the lowest four bits for itself.
    if msg == WM_SYSCOMMAND && w.0 & 0xFFF0 == SC_MINIMIZE as usize && LOWER.load(Relaxed) && TRAY.load(Relaxed) {
        AWAY.store(true, Relaxed);
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        return LRESULT(0);
    }
    DefSubclassProc(h, msg, w, l)
}

/// On its way to the tray, or there. For the test of just that.
#[doc(hidden)]
pub fn away() -> bool {
    AWAY.load(Relaxed)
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

pub(super) fn window() -> Option<HWND> {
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

static FAMILY: std::sync::OnceLock<&str> = std::sync::OnceLock::new();

/// Keeps a test copy apart from the one the user has open.
#[doc(hidden)]
pub fn call_it(name: &'static str) {
    let _ = FAMILY.set(name);
}

/// What copies of the app know each other by.
fn known_as(what: &str) -> HSTRING {
    HSTRING::from(format!("Local\\{}{what}", FAMILY.get().unwrap_or(&"SiRAudio")))
}

/// True if no other copy is running. The claim lasts until this process ends.
fn claim() -> bool {
    unsafe {
        let Ok(made) = CreateMutexW(None, false, &known_as("Mixer")) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(made);
            return false;
        }
    }
    true
}

const QUIT: &str = "Quit";
const SHOW: &str = "Show";

/// Lets `--restore` end this copy the same way the tray's Quit does. Closing the
/// window isn't enough, because that may only hide it.
pub fn listen_for_quit(state: Arc<State>) {
    std::thread::spawn(|| unsafe {
        let Ok(event) = CreateEventW(None, false, false, &known_as(SHOW)) else { return };
        while WaitForSingleObject(event, INFINITE).0 == 0 {
            show();
        }
    });
    std::thread::spawn(move || unsafe {
        let Ok(event) = CreateEventW(None, false, false, &known_as(QUIT)) else { return };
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
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &known_as(QUIT)) {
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
    // It may only just have started, and not be listening yet.
    for _ in 0..50 {
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &known_as(SHOW)) {
                // The other copy may put its window in front.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Starts what works without a window: tray icon, shortcuts, volume display.
pub fn begin(state: Arc<State>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    LOWER.store(state.peek(|c| c.minimize_to_tray), Relaxed);
    ONCE.call_once(|| drop(std::thread::spawn(move || desktop(state))));
}

/// `lowered` is for a window that starts minimized.
pub fn attach_window(cc: &eframe::CreationContext<'_>, lowered: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        *VIEW.lock().unwrap() = Some(cc.egui_ctx.clone());
        WINDOW.store(h.hwnd.get(), Relaxed);
        // Asked for while it was opening: that has just been done.
        OPEN.store(false, Relaxed);
        let h = HWND(h.hwnd.get() as *mut _);
        unsafe {
            let _ = SetWindowSubclass(h, Some(on_message), 1, 0);
            if lowered {
                // Before the first picture, so that nothing flashes up.
                let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
            }
        }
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
    if ears.is_none() {
        note!("Shortcuts on single keys don't work: Windows gave no window to listen with");
    }
    let mut was = (false, None);
    let mut holds = crate::press::Holds::default();
    let mut looked: Option<Instant> = None;
    loop {
        LOWER.store(state.peek(|c| c.minimize_to_tray), Relaxed);
        // For the dashboard, which can't ask Windows by itself.
        let asked = std::mem::take(&mut *state.asks.lock().unwrap());
        if !asked.is_empty() {
            looked = None;
        }
        for ask in asked {
            match ask {
                Ask::Autostart(on) => set_autostart(on),
                Ask::ShowPopup => super::osd::preview(),
            }
        }
        if state.peek(|c| c.dashboard.on) && looked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            looked = Some(Instant::now());
            let screens = super::osd::screens().into_iter().map(|s| (s.id, s.label)).collect();
            let auto = autostart();
            let mut s = state.status.lock().unwrap();
            (s.screens, s.autostart) = (screens, auto);
        }
        keys.update(&state);
        if ears.is_none() {
            state.status.lock().unwrap().deaf = true;
        }
        if let Some(e) = &mut ears {
            for (action, key) in e.update(&state) {
                act(action, key, &state, &mut holds, &mut osd);
            }
        }
        if watch.tick(&state, window()) {
            repaint();
        }
        holds.check(&state, |key| super::keys::is_down(*key));
        let now = state.peek(|c| (c.params.mic.out.mute, voice_on(&c.params)));
        if now != was {
            if let Some(t) = &mut tray {
                let _ = t.set_icon(tray_art(now.0, now.1.is_some()));
                let _ = t.set_tooltip(Some(tray_tip(now.0, now.1.as_deref())));
            }
            was = now;
        }
        if let Some(o) = &mut osd {
            o.serve(&state);
            o.tick();
        }
        unsafe {
            // Letting go of a key has to be noticed quickly.
            MsgWaitForMultipleObjects(None, false, if holds.is_empty() { 60 } else { 12 }, QS_ALLINPUT);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message != WM_HOTKEY {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                } else if let Some((action, k)) = keys.want.get((msg.wParam.0 as usize).wrapping_sub(1)) {
                    act(*action, k.key, &state, &mut holds, &mut osd);
                }
            }
        }
    }
}

fn act(action: Action, key: u32, state: &State, holds: &mut crate::press::Holds<u32>, osd: &mut Option<super::osd::Osd>) {
    let failed = holds.press(key, action, state).err();
    // Sounds are heard; there is something to see only if nothing is.
    if failed.is_none() && matches!(action, Action::Play(_) | Action::StopSounds) {
        return;
    }
    let live = state.status.lock().unwrap().live;
    let shown = state.peek(|c| {
        crate::ui::theme::set(&c.looks);
        let r = match action {
            Action::Play(id) => sound_reading(c.sounds.sound(id), live),
            _ => reading(action, &mut c.params.clone()),
        };
        c.show_volume.then(|| (r, c.popup.clone()))
    });
    if let (Some(o), Some((r, popup))) = (osd, shown) {
        o.show(r, &popup);
    }
}

/// Why a sound's shortcut did nothing.
fn sound_reading(s: Option<&crate::sounds::Sound>, live: bool) -> super::osd::Reading {
    use crate::ui::{icons, theme};
    super::osd::Reading {
        icon: icons::BOARD,
        name: s.map_or("Soundboard".into(), |s| s.name.clone()),
        value: if live { "File is gone" } else { "Mixer is off" }.into(),
        color: theme::pal().warn.to_array()[..3].try_into().unwrap(),
        dimmed: true,
        shades: theme::shades(),
        ..Default::default()
    }
}

/// The voice that apps hear instead of the user's own.
fn voice_on(p: &Params) -> Option<String> {
    std::iter::once(&p.mic).chain(p.voices.iter().map(|v| &v.mic)).find_map(|m| p.wearing(m)).map(|d| d.name.clone())
}

fn tray_tip(muted: bool, voice: Option<&str>) -> String {
    let mut s = String::from("SiR Audio");
    if muted {
        s += ", mic muted";
    }
    if let Some(v) = voice {
        // Windows allows 127 characters.
        s += &format!("\nVoice changer on: {}", v.chars().take(40).collect::<String>());
    }
    s
}

/// What the volume display says after a shortcut.
pub(crate) fn reading(action: Action, p: &mut Params) -> super::osd::Reading {
    use crate::ui::{icons, theme};
    let voice = match action {
        Action::Disguise(t) => t.mic(p).map(|m| m.worn),
        Action::Wear(_) | Action::WearHeld(_) => Some(p.mic.worn),
        _ => None,
    };
    if let Some(w) = voice {
        let d = p.disguise(w.id);
        let color = d.map_or(theme::pal().accent, |d| theme::rgb(d.color));
        return super::osd::Reading {
            icon: icons::CHANGER,
            name: d.map_or("Voice changer".into(), |d| d.name.clone()),
            value: if w.on { "On" } else { "Off" }.into(),
            level: w.on as u8 as f32,
            centred: false,
            color: color.to_array()[..3].try_into().unwrap(),
            dimmed: !w.on,
            shades: theme::shades(),
        };
    }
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
            (true, Target::Mic | Target::Voice(_)) => icons::MIC_MUTED,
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
fn tray_art(muted: bool, voice: bool) -> Option<tray_icon::Icon> {
    if voice {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        return tray_icon::Icon::from_rgba(voice_art(muted, size), size, size).ok();
    }
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let from_exe = tray_icon::Icon::from_resource(if muted { 2 } else { 1 }, Some((size, size)));
    from_exe.ok().or_else(|| {
        let art = crate::ui::app_mark();
        tray_icon::Icon::from_rgba(art.rgba, art.width, art.height).ok()
    })
}

/// The app's icon with a bright dot in the corner: apps hear another voice.
pub fn voice_art(muted: bool, size: u32) -> Vec<u8> {
    let art = if muted { crate::ui::muted_mark() } else { crate::ui::app_mark() };
    let n = art.width as f32 / size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut sum, mut count) = ([0.0f32; 4], 0.0);
            for v in (y as f32 * n) as u32..((y + 1) as f32 * n).ceil() as u32 {
                for u in (x as f32 * n) as u32..((x + 1) as f32 * n).ceil() as u32 {
                    let i = ((v.min(art.height - 1) * art.width + u.min(art.width - 1)) * 4) as usize;
                    let a = art.rgba[i + 3] as f32;
                    (0..3).for_each(|k| sum[k] += art.rgba[i + k] as f32 * a);
                    (sum[3], count) = (sum[3] + a, count + 1.0);
                }
            }
            let a = sum[3].max(1e-6);
            let mut c = [sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / count];
            // Bottom left; the mute mark is on the right.
            let r = size as f32 * 0.27;
            let d = ((x as f32 + 0.5 - r).powi(2) + (y as f32 + 0.5 - (size as f32 - r)).powi(2)).sqrt();
            for (radius, shade) in [(r, [18.0, 20.0, 26.0]), (r - size as f32 / 14.0, [255.0, 176.0, 32.0])] {
                let t = (radius - d + 0.5).clamp(0.0, 1.0);
                (0..3).for_each(|k| c[k] += (shade[k] - c[k]) * t);
                c[3] += (255.0 - c[3]) * t;
            }
            out.extend(c.map(|v| v.round() as u8));
        }
    }
    out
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
        .with_icon(tray_art(false, false)?)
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
                    let what = format!("{} = {}", state.peek(|c| c.label(*action)), crate::ui::keys_name(keys));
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

/// Where Windows notes what was switched off in Task Manager or its settings.
const APPROVED: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

pub fn autostart() -> bool {
    let entry = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok();
    let mut mark = [0u8; 64];
    let mut n = mark.len() as u32;
    let marked = unsafe { RegGetValueW(HKEY_CURRENT_USER, APPROVED, NAME, RRF_RT_REG_BINARY, None, Some(mark.as_mut_ptr() as *mut _), Some(&mut n)) }.is_ok();
    entry && !(marked && switched_off(&mark[..n as usize]))
}

/// The first byte is even for on and odd for off.
fn switched_off(mark: &[u8]) -> bool {
    mark.first().is_some_and(|b| b & 1 == 1)
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
            return;
        }
        // Or it would stay off.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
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
        // Minimizing goes there even if closing doesn't.
        AWAY.store(true, Relaxed);
        closing(info.clone(), false);
        OPEN.store(true, Relaxed);
        assert!(wait_in_tray());
        closing(info.clone(), false);
        assert!(!wait_in_tray());
        // Starting there.
        assert!(begin_in_tray());
        show();
        assert!(wait_in_tray());
        // Quit from the tray's menu, or closing without going there.
        assert!(!wait_in_tray());
        TRAY.store(false, Relaxed);
    }

    #[test]
    fn start_with_windows_heeds_the_task_manager() {
        assert!(switched_off(&[3, 0, 0, 0, 1, 2]) && !switched_off(&[2, 0, 0, 0]) && !switched_off(&[6]) && !switched_off(&[]));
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

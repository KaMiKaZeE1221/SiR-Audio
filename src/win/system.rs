//! Tray icon, global shortcuts, start-up entry and other desktop odds and ends.
use crate::config::*;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::Arc;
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

/// False if there is no tray icon to come back from.
pub fn hide_window() -> bool {
    let Some(h) = window() else { return false };
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
    true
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

/// Lets `--restore` end this copy the same way the tray's Quit does. Closing the
/// window isn't enough, because that may only hide it.
pub fn listen_for_quit(state: Arc<State>) {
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
        }
    }
    false
}

pub fn attach_window(cc: &eframe::CreationContext<'_>, state: Arc<State>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = cc.window_handle() {
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            let ctx = cc.egui_ctx.clone();
            if add_tray(ctx.clone(), state.clone()) {
                WINDOW.store(h.hwnd.get(), Relaxed);
            }
            std::thread::spawn(move || hotkeys(state, ctx));
        }
    }
}

fn add_tray(ctx: eframe::egui::Context, state: Arc<State>) -> bool {
    let menu = Menu::new();
    let open = MenuItem::new("Open SiR Audio", true, None);
    let quit = MenuItem::new("Quit", true, None);
    if menu.append(&open).is_err() || menu.append(&quit).is_err() {
        return false;
    }
    let art = crate::ui::icon();
    let Ok(icon) = tray_icon::Icon::from_rgba(art.rgba, art.width, art.height) else { return false };
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("SiR Audio")
        .with_icon(icon)
        .build();
    let Ok(tray) = tray else { return false };
    std::mem::forget(tray);
    let repaint = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            window().into_iter().for_each(show_window);
            repaint.request_repaint();
        }
    }));
    let (open, quit) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == open {
            window().into_iter().for_each(show_window);
            ctx.request_repaint();
        } else if e.id == quit {
            // The window may be hidden and not drawing, so shut down from here.
            let state = state.clone();
            std::thread::spawn(move || {
                super::runtime::shut_down(&state);
                std::process::exit(0);
            });
        }
    })));
    true
}

fn hotkeys(state: Arc<State>, ctx: eframe::egui::Context) {
    let mut bound: Vec<(Action, Hotkey)> = Vec::new();
    loop {
        let want: Vec<_> = state.get().hotkeys.into_iter().collect();
        if want != bound {
            unsafe {
                for i in 0..bound.len() {
                    let _ = UnregisterHotKey(None, i as i32 + 1);
                }
                for (i, (_, h)) in want.iter().enumerate() {
                    let mut m = HOT_KEY_MODIFIERS(0);
                    for (on, flag) in [(h.ctrl, MOD_CONTROL), (h.alt, MOD_ALT), (h.shift, MOD_SHIFT)] {
                        if on {
                            m |= flag;
                        }
                    }
                    let _ = RegisterHotKey(None, i as i32 + 1, m, h.key);
                }
            }
            bound = want;
        }
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_HOTKEY {
                if let Some((action, _)) = bound.get((msg.wParam.0 as usize).wrapping_sub(1)) {
                    state.edit(|c| action.apply(&mut c.params));
                    ctx.request_repaint();
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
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

pub fn set_default_output(id: &str) -> bool {
    super::policy::set_default_output(id).is_ok()
}

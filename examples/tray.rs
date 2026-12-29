//! Sends the real window to the tray and back, many times, and starts it
//! minimized: `tray [rounds]`. All of it happens on a desktop of its own that
//! nobody sees, with made-up sound and settings, and under another name than the
//! app that may be running.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("inside") => inside::run(args[1].clone().leak(), args[2].parse().unwrap()),
        n => outside(n.map_or(100, |n| n.parse().expect("a number"))),
    }
}

/// Runs each test as a program of its own on the hidden desktop.
#[cfg(windows)]
fn outside(rounds: u32) {
    use windows::core::{w, HSTRING, PWSTR};
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::System::Threading::*;
    let mut bad = 0;
    unsafe {
        let _desktop = CreateDesktopW(w!("SiRAudioTest"), None, None, Default::default(), 0x1000_0000, None).expect("a desktop");
        for test in ["rounds", "start-tray", "start-taskbar", "start-usual", "keys-usual-0.8.0", "keys-usual-0.9.0", "keys-tray-0.8.0", "keys-tray-0.9.0", "keys-taskbar-0.9.0"] {
            let exe = std::env::current_exe().unwrap();
            let mut line: Vec<u16> = HSTRING::from(format!("\"{}\" inside {test} {rounds}", exe.display())).iter().copied().chain([0]).collect();
            let mut name: Vec<u16> = "SiRAudioTest\0".encode_utf16().collect();
            let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(name.as_mut_ptr()), ..Default::default() };
            let mut p = PROCESS_INFORMATION::default();
            CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, Default::default(), None, None, &start, &mut p).expect("a second copy");
            let mut code = 1;
            if WaitForSingleObject(p.hProcess, 600_000).0 == 0 {
                let _ = GetExitCodeProcess(p.hProcess, &mut code);
            } else {
                let _ = TerminateProcess(p.hProcess, 1);
            }
            let text = std::fs::read_to_string(report(test)).unwrap_or_default();
            let _ = std::fs::remove_file(report(test));
            println!("{test}: {} {text}", if code == 0 { "ok" } else { "FAILED" });
            if code != 0 {
                println!("  exit code {code:#x}");
                bad += 1;
            }
        }
    }
    std::process::exit(bad);
}

#[cfg(windows)]
fn report(test: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("sir-audio-tray-{test}.txt"))
}

#[cfg(windows)]
mod inside {
    use sir_audio::config::{Ask, Config, State};
    use sir_audio::win::keys::listening;
    use sir_audio::win::system;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn found() -> Option<HWND> {
        unsafe { FindWindowW(None, &windows::core::HSTRING::from(concat!("SiR Audio ", env!("CARGO_PKG_VERSION")))) }.ok()
    }

    /// On this desktop as a normal, open window.
    fn open() -> bool {
        found().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() })
    }

    fn wait(what: &str, ok: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ok() {
            if Instant::now() > end {
                fail(what);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn fail(what: &str) -> ! {
        say(what);
        std::process::exit(9)
    }

    fn say(text: &str) {
        let test = std::env::args().nth(2).unwrap();
        std::fs::write(super::report(&test), text).unwrap();
    }

    fn post(msg: u32, w: u32) {
        let Some(h) = found() else { fail("there is no window to close") };
        unsafe { PostMessageW(Some(h), msg, WPARAM(w as usize), LPARAM(0)).unwrap() };
    }

    /// Like opening the shortcut a second time.
    fn again() {
        let other = std::process::Command::new(std::env::current_exe().unwrap()).args(["inside", "second", "0"]).status().unwrap();
        if other.code() != Some(7) {
            fail("a second copy didn't step back");
        }
    }

    fn weight() -> (usize, u32) {
        unsafe {
            let me = GetCurrentProcess();
            let mut m = PROCESS_MEMORY_COUNTERS::default();
            GetProcessMemoryInfo(me, &mut m, size_of_val(&m) as u32).unwrap();
            let mut n = 0;
            GetProcessHandleCount(me, &mut n).unwrap();
            (m.PagefileUsage / 1_000_000, n)
        }
    }

    pub fn run(test: &'static str, rounds: u32) {
        system::call_it("SiRAudioTrayTest");
        if !system::claim_single_instance() {
            std::process::exit(7);
        }
        if test == "second" {
            std::process::exit(1);
        }
        // No folder, so nothing is read or written.
        let state = State::new(sir_audio::demo::config(4, false), None);
        state.edit(|c| {
            // Keys would be taken from everyone else.
            c.hotkeys.clear();
            c.start_minimized = test != "rounds" && test != "start-usual";
            c.minimize_to_tray = test != "start-taskbar";
            c.close_to_tray = test != "rounds";
            if test.starts_with("keys") {
                saved(c, test);
            }
        });
        sir_audio::demo::start(state.clone());
        system::listen_for_quit(state.clone());
        let s = state.clone();
        std::thread::spawn(move || {
            match test {
                "rounds" => many(&s, rounds),
                "start-tray" => start_in_tray(&s),
                "start-taskbar" => start_in_taskbar(),
                "start-usual" => wait("the window opens as usual", open),
                _ => shortcuts(&s, test),
            }
            std::process::exit(0);
        });
        let end = sir_audio::window::run(state, true, |v| v);
        fail(&format!("the app ended by itself: {end:?}"));
    }

    fn many(state: &Arc<State>, rounds: u32) {
        wait("it opens", open);
        std::thread::sleep(Duration::from_millis(700));
        let mut first = (0, 0);
        for i in 0..rounds {
            state.edit(|c| c.close_to_tray = i % 3 == 1);
            std::thread::sleep(Duration::from_millis(80));
            // The minimize button, and now and then the X.
            if i % 3 == 1 { post(WM_CLOSE, 0) } else { post(WM_SYSCOMMAND, SC_MINIMIZE) }
            // Sometimes asked for again while it is still closing.
            if i % 5 != 4 {
                wait("it goes to the tray", || found().is_none());
            } else {
                wait("it starts to close", system::away);
            }
            if i % 10 == 3 { again() } else { signal() }
            wait("it comes back", || open() && !system::away());
            // Some rounds right after the first picture, some later.
            std::thread::sleep(Duration::from_millis([0, 30, 200][i as usize % 3]));
            if i == 9 {
                first = weight();
            }
            say(&format!("round {i}"));
        }
        // And minimized as usual with the option off.
        state.edit(|c| c.minimize_to_tray = false);
        std::thread::sleep(Duration::from_millis(200));
        post(WM_SYSCOMMAND, SC_MINIMIZE);
        wait("it goes to the taskbar", || found().is_some_and(|h| unsafe { IsIconic(h).as_bool() }));
        std::thread::sleep(Duration::from_millis(500));
        signal();
        wait("it comes back from the taskbar", open);
        let last = weight();
        say(&format!("{rounds} times; memory after 10 rounds {} MB, at the end {} MB; handles {} and {}", first.0, last.0, first.1, last.1));
    }

    /// The shortcuts from a file that an earlier version wrote.
    fn saved(c: &mut Config, test: &str) {
        let text = if test.ends_with("0.8.0") { include_str!("../tests/config-0.8.0.json") } else { include_str!("../tests/config-0.9.0.json") };
        let mut text: serde_json::Value = serde_json::from_str(text).unwrap();
        // Both write a shortcut the same way; the older file has none on a single key.
        let newer: serde_json::Value = serde_json::from_str(include_str!("../tests/config-0.9.0.json")).unwrap();
        text["hotkeys"] = newer["hotkeys"].as_array().unwrap()[..3].into();
        let (old, _) = Config::read(&text.to_string()).unwrap();
        c.params = old.params;
        c.hotkeys = old.hotkeys;
        // Ctrl and Alt would be taken from everyone else. A number pad key isn't,
        // and on this desktop nobody presses one.
        c.hotkeys.retain(|h| h.1.shared());
        c.minimize_to_tray = !test.contains("taskbar");
        c.start_minimized = !test.contains("usual");
    }

    /// Saved shortcuts have to work from the start, and through everything that
    /// happens to the window.
    fn shortcuts(state: &Arc<State>, test: &str) {
        let hear = |what: &str| {
            // Whatever takes the keyboard away does it while the window opens.
            std::thread::sleep(Duration::from_millis(400));
            if !listening() {
                fail(&format!("shortcuts are shown but don't work {what}"));
            }
        };
        let n = state.peek(|c| c.hotkeys.len());
        if n == 0 {
            fail("there is no shortcut to try");
        }
        wait("it starts to listen", listening);
        if test.contains("usual") {
            wait("it opens", open);
        } else {
            std::thread::sleep(Duration::from_secs(1));
            hear("before the window opens");
            again();
            wait("it opens", open);
        }
        hear("once the window is open");
        for _ in 0..3 {
            state.edit(|c| c.minimize_to_tray = true);
            std::thread::sleep(Duration::from_millis(100));
            // Left while choosing new keys.
            state.choosing_keys.store(true, std::sync::atomic::Ordering::Relaxed);
            post(WM_SYSCOMMAND, SC_MINIMIZE);
            wait("it goes to the tray", || found().is_none());
            hear("in the tray");
            if state.choosing_keys.load(std::sync::atomic::Ordering::Relaxed) {
                fail("shortcuts stay paused after leaving while choosing keys");
            }
            signal();
            wait("it comes back", || open() && !system::away());
            hear("after coming back from the tray");
        }
        say(&format!("{n} saved shortcuts heard all along"));
    }

    /// What a second copy does, without the time to start one.
    fn signal() {
        if system::claim_single_instance() {
            fail("this copy let go of its claim");
        }
    }

    /// Looks as often as possible for a window that shouldn't show.
    fn flash(time: u64) -> bool {
        let end = Instant::now() + Duration::from_millis(time);
        while Instant::now() < end {
            if open() {
                return true;
            }
            std::thread::sleep(Duration::from_micros(300));
        }
        false
    }

    fn start_in_tray(state: &Arc<State>) {
        if flash(4000) || found().is_some() {
            fail("a window showed up");
        }
        // The part with the shortcuts is alive.
        state.asks.lock().unwrap().push(Ask::ShowPopup);
        wait("shortcuts and volume display run", || state.asks.lock().unwrap().is_empty());
        again();
        wait("it opens", open);
        post(WM_SYSCOMMAND, SC_MINIMIZE);
        wait("it goes back to the tray", || found().is_none());
        say("no window until it was asked for");
    }

    fn start_in_taskbar() {
        if flash(4000) {
            fail("a window flashed up");
        }
        wait("it is in the taskbar", || found().is_some_and(|h| unsafe { IsIconic(h).as_bool() && IsWindowVisible(h).as_bool() }));
        again();
        wait("it opens", open);
        say("minimized from the first moment");
    }
}

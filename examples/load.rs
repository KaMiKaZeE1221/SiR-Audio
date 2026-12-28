//! What the window costs, with made-up sound: `load <sound|silent>
//! <front|behind|covered|minimized> [seconds] [channel|settings]`. The window
//! stays off the screen and never takes the focus.
//! `load reopen <times>` closes and opens it again and again, as the tray does.
//! `load ask` times the questions asked to Windows; it only reads.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
use {
    eframe::egui::*,
    sir_audio::config::State,
    sir_audio::ui::{App, Page, Tab},
    sir_audio::win::{devices, pace, process, stream, usbip},
    std::sync::Arc,
    std::thread::sleep,
    std::time::{Duration, Instant},
    windows::core::{w, PCWSTR},
    windows::Win32::Foundation::{FILETIME, HANDLE, HWND},
    windows::Win32::System::Threading::*,
    windows::Win32::UI::WindowsAndMessaging::*,
};

#[cfg(windows)]
const TITLE: PCWSTR = w!("SiR Audio load");

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |s: &str| args.iter().any(|a| a == s);
    let number = args.iter().find_map(|a| a.parse::<f64>().ok());
    if has("ask") {
        return ask();
    }
    let state = sir_audio::demo::state();
    state.edit(|c| c.running = true);
    sir_audio::demo::fill_status(&state);
    if !has("silent") {
        sir_audio::demo::start(state.clone());
    }
    if has("reopen") {
        return reopen(state, number.unwrap_or(5.0) as usize);
    }
    let page = if has("channel") { Page::Channel(0) } else if has("settings") { Page::Settings(Tab::General) } else { Page::Mixer };
    let title = args.join(" ");
    let main = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, GetCurrentThreadId()) }.unwrap().0 as usize;
    let (watched, minimized, over, seconds) = (!has("front"), has("minimized"), has("covered"), number.unwrap_or(10.0));
    open(state.clone(), page, move |ctx| {
        let own = ctx.clone();
        if watched {
            std::thread::spawn(move || {
                let mut watch = pace::Watch::default();
                let mut cover = None;
                loop {
                    let h = find();
                    if let (Some(h), true, None) = (h, over, cover) {
                        cover = Some(put_over(h));
                    }
                    if watch.tick(&state, h) {
                        own.request_repaint();
                    }
                    sleep(Duration::from_millis(60));
                }
            });
        }
        std::thread::spawn(move || {
            let used = || {
                let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4;
                let (mut a, mut b, mut k, mut u) = Default::default();
                unsafe { GetThreadTimes(HANDLE(main as *mut _), &mut a, &mut b, &mut k, &mut u) }.unwrap();
                (t(k) + t(u), ctx.cumulative_pass_nr())
            };
            sleep(Duration::from_secs(1));
            if minimized {
                let _ = unsafe { ShowWindow(find().unwrap(), SW_SHOWMINNOACTIVE) };
            }
            // Bars go on falling for a while after the last sound.
            sleep(Duration::from_secs(5));
            let (start, from) = (used(), Instant::now());
            sleep(Duration::from_secs_f64(seconds));
            let (end, took) = (used(), from.elapsed().as_secs_f64());
            println!("{title}: window thread {:.2}% of a core, {:.1} frames a second", (end.0 - start.0) / took / 10.0, (end.1 - start.1) as f64 / took);
            std::process::exit(0);
        });
    });
}

#[cfg(windows)]
fn find() -> Option<HWND> {
    // By process too, as several of these may run at once.
    let mut after = None;
    loop {
        let h = unsafe { FindWindowExW(None, after, None, TITLE) }.ok()?;
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid == std::process::id() {
            return Some(h);
        }
        after = Some(h);
    }
}

#[cfg(windows)]
fn put_over(h: HWND) -> isize {
    unsafe {
        let mut r = Default::default();
        GetWindowRect(h, &mut r).unwrap();
        let o = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, r.left - 10, r.top - 10, r.right - r.left + 20, r.bottom - r.top + 20, None, None, None, None).unwrap();
        SetWindowPos(o, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW).unwrap();
        o.0 as isize
    }
}

#[cfg(windows)]
fn open(state: Arc<State>, page: Page, ready: impl FnOnce(Context) + 'static) {
    let viewport = ViewportBuilder::default()
        .with_title("SiR Audio load")
        .with_position([-20_000.0, -20_000.0 + (std::process::id() % 97) as f32 * 100.0])
        .with_active(false)
        .with_taskbar(false)
        .with_decorations(false)
        .with_inner_size([1240.0, 800.0]);
    let options = sir_audio::ui::window(viewport, std::env::var("GL").is_err());
    eframe::run_native("load", options, Box::new(move |cc| {
        let mut app = App::new(&cc.egui_ctx, state);
        app.page = page;
        ready(cc.egui_ctx.clone());
        Ok(Box::new(app))
    }))
    .unwrap();
}

#[cfg(windows)]
fn reopen(state: Arc<State>, times: usize) {
    for i in 1..=times {
        let start = Instant::now();
        open(state.clone(), Page::Mixer, move |ctx| {
            std::thread::spawn(move || {
                while ctx.cumulative_pass_nr() < 2 {
                    sleep(Duration::from_millis(2));
                }
                println!("open {i}: drawn after {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
                sleep(Duration::from_millis(700));
                unsafe { PostMessageW(find(), WM_CLOSE, Default::default(), Default::default()) }.unwrap();
            });
        });
    }
    println!("closed");
    sleep(Duration::from_secs(8));
}

#[cfg(windows)]
fn ask() {
    devices::init_com();
    let count = |all: Vec<devices::Session>| {
        let mut l: Vec<_> = all.into_iter().map(|s| (s.device, s.pid)).collect();
        l.sort();
        l
    };
    for remembering in [false, true] {
        if remembering {
            devices::remember();
        }
        println!("{}", if remembering { "remembering" } else { "always asking" });
        let time = |what: &str, f: &mut dyn FnMut()| {
            f();
            let start = Instant::now();
            (0..20).for_each(|_| f());
            println!("  {what}: {:.2} ms", start.elapsed().as_secs_f64() * 50.0);
        };
        time("sessions, outputs", &mut || drop(devices::sessions(false)));
        time("sessions, inputs", &mut || drop(devices::sessions(true)));
        time("defaults", &mut || drop(devices::defaults()));
        time("active ids", &mut || drop(devices::active_ids()));
        time("list of devices", &mut || drop((stream::list_devices(false), stream::list_devices(true))));
        time("looking for a process", &mut || _ = process::is_running("SteelSeriesSonar.exe"));
        time("driver file", &mut || _ = usbip::stamp());
    }
    // Both ways have to see the same, over a while of normal use.
    let (mut same, mut late) = (0, 0);
    for _ in 0..100 {
        let old = count(devices::sessions(false).unwrap());
        let fresh = std::thread::spawn(move || {
            devices::init_com();
            (count(devices::sessions(false).unwrap()), devices::defaults(), devices::active_ids())
        });
        let fresh = fresh.join().unwrap();
        if (old, devices::defaults(), devices::active_ids()) == fresh { same += 1 } else { late += 1 }
        sleep(Duration::from_millis(100));
    }
    println!("same answers {same} times, different {late} times");
}

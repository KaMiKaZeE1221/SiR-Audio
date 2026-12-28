//! Checks the real mixer on this PC, without a sound and without the mic:
//! `live look` lists what is playing, `live run <sir-audio.exe> <probe.exe>
//! <output id> <spare id> <empty folder>` does the check.
//! The output stays muted, and only our own faint test tone is moved.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use sir_audio::win::devices;
    devices::init_com();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("look") => {
            for s in [false, true].into_iter().flat_map(|mics| devices::sessions(mics).unwrap()) {
                let name = sir_audio::win::process::ProcessRef::open(s.pid).and_then(|p| p.path()).unwrap_or_default();
                println!("active={} vol={:.2} {} on {}", s.active, s.volume(), name.rsplit('\\').next().unwrap(), s.device);
            }
            for capture in [false, true] {
                for (id, device) in devices::hardware_ids(capture) {
                    println!("{} {id} muted={:?} {device}", if capture { "in " } else { "out" }, devices::endpoint_muted(&id).ok());
                }
            }
            println!("defaults {:?}", devices::defaults());
        }
        Some("run") => std::process::exit(live::run(&args[1..])),
        _ => println!("look | run"),
    }
}

#[cfg(windows)]
mod live {
    use sir_audio::config::*;
    use sir_audio::params::*;
    use sir_audio::win::{devices, policy::AppRouting, stream::Capture};
    use std::path::Path;
    use std::process::{Child, Command};
    use std::thread::sleep;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    struct Kill(Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Puts the mute buttons back whatever happens.
    struct Mutes(Vec<(String, bool)>);
    impl Drop for Mutes {
        fn drop(&mut self) {
            for (id, was) in &self.0 {
                let _ = devices::set_endpoint_mute(id, *was);
            }
        }
    }

    /// Loudness overall, and of the quietest 10 ms.
    fn hear(pid: u32) -> (f32, f32) {
        let mut c = Capture::process(pid).unwrap();
        let mut b = Vec::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(3500) {
            let _ = c.read(&mut b, 50);
        }
        let b = &b[(48_000).min(b.len())..];
        let rms = |b: &[f32]| (b.iter().map(|s| s * s).sum::<f32>() / b.len().max(1) as f32).sqrt();
        (rms(b), b.chunks_exact(960).map(rms).fold(f32::MAX, f32::min).min(9.0))
    }

    fn devices_named(id: &str) -> String {
        sir_audio::win::stream::list_devices(false).unwrap().into_iter().find(|d| d.id == id).unwrap().name
    }

    fn press(key: u16) {
        let k = |vk: u16, up| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } },
        };
        let all = [0x11, 0x12, 0x10, key];
        let list: Vec<_> = all.iter().map(|v| k(*v, false)).chain(all.iter().rev().map(|v| k(*v, true))).collect();
        unsafe { SendInput(&list, size_of::<INPUT>() as i32) };
        sleep(Duration::from_millis(800));
    }

    pub fn run(a: &[String]) -> i32 {
        let (exe, probe, output, spare, folder) = (&a[0], &a[1], &a[2], &a[3], Path::new(&a[4]));
        let mut bad = 0;
        let mut check = |what: &str, ok: bool, seen: String| {
            println!("{} {what} ({seen})", if ok { "PASS" } else { "FAIL" });
            bad += !ok as i32;
        };
        let muted = |id: &str| devices::endpoint_muted(id).unwrap();
        let _mutes = Mutes([output, spare].map(|d| (d.clone(), muted(d))).to_vec());
        let spare_before = muted(spare);
        devices::set_endpoint_mute(output, true).unwrap();
        let defaults = devices::defaults();

        // One channel, for our tone alone. Every other app stays where it is.
        let mut c = Config { running: true, catch_all: None, ..Default::default() };
        c.params.channels.truncate(1);
        c.rules.insert(Path::new(probe).file_name().unwrap().to_str().unwrap().to_lowercase(), Some(GAME));
        let dev = |id: &String| Some(DeviceRef { id: id.clone(), name: id.clone() });
        // As if the spare had been in another USB port the last time.
        let named = devices_named(spare);
        c.devices = Devices { output: dev(output), spare: Some(DeviceRef { id: "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}".into(), name: named.replacen('(', "(9- ", 1) }), ..Default::default() };
        // This checks the way without our own devices.
        c.cards.on = false;
        c.close_to_tray = false;
        c.guessed = true;
        c.bind(Action::Mute(Target::Channel(GAME)), Some(Hotkey { ctrl: true, alt: true, shift: true, key: 0x87 }));
        let settings = folder.join("SiR Audio");
        std::fs::create_dir_all(&settings).unwrap();
        let file = settings.join("config.json");
        let app = |args: &[&str]| Command::new(exe).args(args).env("APPDATA", folder).spawn().unwrap();
        // With the mixer off first, to be sure that no mic gets chosen.
        std::fs::write(&file, serde_json::to_string(&Config { running: false, ..c.clone() }).unwrap()).unwrap();
        let off = Kill(app(&[]));
        sleep(Duration::from_secs(3));
        let _ = app(&["--restore"]).wait();
        drop(off);
        let saved = Config::read(&std::fs::read_to_string(&file).unwrap()).unwrap().0;
        if saved.devices.mic.is_some() {
            println!("FAIL a mic was chosen by itself; stopping before it could be opened");
            return 1;
        }
        check("a spare output in another USB port is found again", saved.devices.spare.is_some_and(|d| d.id == *spare), String::new());
        std::fs::write(&file, serde_json::to_string(&c).unwrap()).unwrap();
        let routing = AppRouting::new().unwrap();
        let choice = |pid: u32| routing.choice(pid).unwrap()[0].clone();
        let tone = Kill(Command::new(probe).args(["--tone", "classic", "60"]).spawn().unwrap());
        let on = |pid: u32| devices::sessions(false).unwrap().into_iter().filter(|s| s.pid == pid && s.active).map(|s| s.device).collect::<Vec<_>>();
        sleep(Duration::from_secs(1));
        let home = on(tone.0.id());

        let mut mixer = Kill(app(&[]));
        sleep(Duration::from_secs(7));
        let at = on(tone.0.id());
        check("the app was moved to the spare output", at == [spare.clone()] && choice(tone.0.id()).as_ref() == Some(spare), format!("{at:?}"));
        check("the spare output is muted", muted(spare), String::new());
        let (level, least) = hear(mixer.0.id());
        check("its sound comes out of the mixer, without gaps", (0.012..0.016).contains(&level) && least > 0.010, format!("level {level:.4}, least {least:.4}, 0.0141 expected"));
        press(0x87);
        let quiet = hear(mixer.0.id()).0;
        check("the mute shortcut works", quiet < 0.0002, format!("{quiet:.5}"));
        press(0x87);
        let back = hear(mixer.0.id()).0;
        check("and unmutes", back > 0.012, format!("{back:.4}"));

        // A crash, then the clean-up.
        let _ = mixer.0.kill();
        let _ = mixer.0.wait();
        check("a crash leaves the spare output muted", muted(spare), String::new());
        let code = app(&["--restore"]).wait().unwrap().code();
        sleep(Duration::from_millis(700));
        check("cleaning up puts everything back", code == Some(0) && on(tone.0.id()) == home && choice(tone.0.id()).is_none() && muted(spare) == spare_before, format!("exit {code:?}"));

        // A normal quit, asked for by a second copy as the installer does.
        let mixer = Kill(app(&[]));
        let tone = Kill(Command::new(probe).args(["--tone", "modern"]).spawn().unwrap());
        sleep(Duration::from_secs(4));
        let at = on(tone.0.id());
        check("a second start works too", at == [spare.clone()] && choice(tone.0.id()).as_ref() == Some(spare), format!("{at:?}"));
        let code = app(&["--restore"]).wait().unwrap().code();
        sleep(Duration::from_millis(700));
        let mut mixer = mixer;
        let gone = mixer.0.try_wait().unwrap().is_some();
        check("quitting puts everything back", code == Some(0) && gone && on(tone.0.id()) == home && choice(tone.0.id()).is_none() && muted(spare) == spare_before, format!("exit {code:?}, closed {gone}"));
        check("the Windows default devices never changed", devices::defaults() == defaults, String::new());
        println!("{bad} failed");
        bad
    }
}

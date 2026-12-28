//! Checks what this PC's audio stack allows. It only ever routes, mutes or
//! captures its own test process, and puts back anything it changes.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--tone") {
        win::tone();
    } else {
        win::probe();
    }
}

#[cfg(windows)]
mod win {
    use sir_audio::win::{devices, policy::AppRouting, stream::*};
    use std::fmt::Write;
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    const FREQ: f32 = 440.0;

    /// Quiet test tone on whatever output Windows gives this process.
    pub fn tone() {
        devices::init_com();
        let modern = std::env::args().nth(2).as_deref() == Some("modern");
        let length = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(25);
        let start = Instant::now();
        let mut n = 0u32;
        while start.elapsed() < Duration::from_secs(length) {
            let open = if modern { Render::following_default() } else { Render::new(None) };
            let Ok(mut r) = open else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            while start.elapsed() < Duration::from_secs(length) {
                let Ok(frames) = r.wait() else { break };
                let mut b = Vec::with_capacity(frames * 2);
                for _ in 0..frames {
                    let s = (n as f32 * FREQ / RATE as f32 * std::f32::consts::TAU).sin() * 0.02;
                    n = (n + 1) % RATE as u32;
                    b.extend([s, s]);
                }
                if r.write(&b).is_err() {
                    break;
                }
            }
        }
    }

    fn level(c: &mut Capture) -> String {
        let mut junk = Vec::new();
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(400) {
            let _ = c.read(&mut junk, 50);
        }
        let mut b = Vec::new();
        let (t, mut reads) = (Instant::now(), 0);
        while t.elapsed() < Duration::from_millis(800) {
            if let Err(e) = c.read(&mut b, 50) {
                return format!("read error {e}");
            }
            reads += 1;
        }
        let rms = (b.iter().map(|s| s * s).sum::<f32>() / b.len().max(1) as f32).sqrt();
        format!("rms {rms:.5} ({} frames, {reads} reads)", b.len() / 2)
    }

    fn spawn(kind: &str) -> Child {
        Command::new(std::env::current_exe().unwrap()).args(["--tone", kind]).spawn().expect("spawn")
    }

    pub fn probe() {
        devices::init_com();
        let mut log = String::new();
        run(&mut log);
        let path = std::env::current_exe().unwrap().with_file_name("probe-report.txt");
        let _ = std::fs::write(&path, &log);
        println!("{log}");
    }

    fn run(log: &mut String) {
        let default = devices::default_id(false);
        let sessions = devices::sessions(false).unwrap_or_default();
        let outputs = list_devices(false).unwrap_or_default();
        for d in &outputs {
            let _ = writeln!(
                log, "output: {} default={} muted={:?} level={:?} active_sessions={}", d.name,
                default.as_deref() == Some(&d.id), devices::endpoint_muted(&d.id).ok(), devices::endpoint_level(&d.id).ok(),
                sessions.iter().filter(|s| s.device == d.id && s.active).count()
            );
        }
        for d in list_devices(true).unwrap_or_default() {
            let _ = writeln!(log, "input: {}", d.name);
        }
        let routing = match AppRouting::new() {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(log, "routing interface unavailable: {e:?}");
                return;
            }
        };
        let _ = writeln!(log, "routing interface: {}", routing.variant);
        // Prefer a real spare output over another mixer's virtual ones.
        let spare = |d: &&DeviceInfo| {
            default.as_deref() != Some(&d.id) && !sessions.iter().any(|s| s.device == d.id && s.active)
        };
        let physical = outputs.iter().filter(spare).find(|d| !d.name.contains("Virtual") && !d.name.contains("Sonar"));
        let Some(park) = physical.or_else(|| outputs.iter().find(spare)) else {
            let _ = writeln!(log, "no spare output to test with");
            return;
        };
        let _ = writeln!(log, "spare output: {}", park.name);
        let was_muted = devices::endpoint_muted(&park.id).unwrap_or(false);
        let was_level = devices::endpoint_level(&park.id).unwrap_or(1.0);
        let _ = devices::set_endpoint_mute(&park.id, true);
        let name_of = |id: &str| outputs.iter().find(|d| d.id == id).map_or("?".into(), |d| d.name.clone());
        let place = |pid: u32| {
            let all = devices::sessions(false).unwrap_or_default();
            let v: Vec<_> = all.iter().filter(|s| s.pid == pid)
                .map(|s| format!("{} (active={}, vol={:.2})", name_of(&s.device), s.active, s.volume())).collect();
            v.join(" | ")
        };
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let names = |c: &sir_audio::config::AppChoice| {
            c.iter().map(|d| d.as_deref().map_or("default".into(), name_of)).collect::<Vec<_>>().join(", ")
        };
        // Stands in for an output the user had already chosen for an app.
        let chosen = outputs.iter().find(|d| d.id != park.id && default.as_deref() != Some(&d.id));
        for (kind, earlier) in [("modern", None), ("modern", chosen), ("classic", None)] {
            let _ = writeln!(log, "--- {kind} app, earlier choice: {}", earlier.map_or("none", |d| &d.name));
            let mut child = spawn(kind);
            let pid = child.id();
            wait(1000);
            if let Some(d) = earlier {
                let _ = writeln!(log, "choose hr={:?}", routing.set(pid, Some(&d.id)));
                wait(500);
            }
            let _ = writeln!(log, "starts on: {}", place(pid));
            let before = match routing.choice(pid) {
                Ok(b) => b,
                Err(e) => {
                    let _ = writeln!(log, "can't read the current choice: {e:?}");
                    let _ = child.kill();
                    let _ = child.wait();
                    continue;
                }
            };
            let _ = writeln!(log, "choice before: {}", names(&before));
            if let Ok(mut c) = Capture::process(pid) {
                let _ = writeln!(log, "level before routing:  {}", level(&mut c));
                let _ = writeln!(log, "route hr={:?} readback={:?}", routing.set(pid, Some(&park.id)), routing.choice(pid).map(|c| names(&c)));
                wait(500);
                let _ = writeln!(log, "0.5 s after routing: {}", place(pid));
                let _ = writeln!(log, "spare muted:           {}", level(&mut c));
                let _ = devices::set_endpoint_mute(&park.id, was_muted);
                let _ = writeln!(log, "spare unmuted:         {}", level(&mut c));
                let _ = devices::set_endpoint_mute(&park.id, true);
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ = writeln!(log, "put back while closed: {}", routing.restore(pid, &before));
            let mut child = spawn(kind);
            wait(1000);
            let _ = writeln!(log, "relaunch starts on: {}", place(child.id()));
            let _ = writeln!(log, "put back while running: {}", routing.restore(child.id(), &before));
            wait(500);
            let _ = writeln!(log, "0.5 s after putting back: {}", place(child.id()));
            let _ = child.kill();
            let _ = child.wait();
            let mut child = spawn(kind);
            wait(1000);
            let _ = writeln!(log, "next launch starts on: {}", place(child.id()));
            // Leave nothing chosen for the test sound.
            let _ = writeln!(log, "clear hr={:?}", routing.set(child.id(), None));
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = devices::set_endpoint_mute(&park.id, was_muted);
        let _ = devices::set_endpoint_level(&park.id, was_level);
        let _ = writeln!(log, "restored muted={:?} level={:?}", devices::endpoint_muted(&park.id).ok(), devices::endpoint_level(&park.id).ok());
    }
}

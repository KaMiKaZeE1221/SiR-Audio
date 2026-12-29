//! The dashboard with made-up sound, for looking at the page without opening a
//! window. This PC only: `dashboard [port] [channels] [mics]`. Added sounds go to
//! a folder of its own, `sir-audio-demo` among the temporary files.
use sir_audio::remote;
use std::path::Path;

/// A tone, so that there is something to play.
fn tone(path: &Path, ms: u32, hz: f32) -> std::io::Result<()> {
    let n = ms * 48;
    let mut b = Vec::with_capacity(44 + n as usize * 2);
    for part in [&b"RIFF"[..], &(36 + n * 2).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 1, 0], &48_000u32.to_le_bytes(), &96_000u32.to_le_bytes(), &[2, 0, 16, 0], b"data", &(n * 2).to_le_bytes()] {
        b.extend(part);
    }
    b.extend((0..n).flat_map(|i| (((i as f32 * hz / 48_000.0 * std::f32::consts::TAU).sin() * 9000.0) as i16).to_le_bytes()));
    std::fs::write(path, b)
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u16>().expect("a number"));
    let port = args.next().unwrap_or(47811);
    let folder = std::env::temp_dir().join("sir-audio-demo").join(port.to_string());
    std::fs::create_dir_all(folder.join("sounds")).expect("a folder for the sounds");
    let state = sir_audio::demo::state_in(Some(folder.join("config.json")));
    let channels = args.next().unwrap_or(4) as usize;
    state.edit(|c| {
        c.params = sir_audio::demo::config(channels, false).params;
        sir_audio::demo::add_mics(&mut c.params, args.next().unwrap_or(0) as usize);
        c.sounds = Default::default();
        sir_audio::demo::play_things(c);
        for (i, s) in c.sounds.sounds().enumerate() {
            tone(&folder.join("sounds").join(&s.file), s.ms, 220.0 * 1.12f32.powi(i as i32)).expect("a file");
        }
        c.dashboard = remote::Settings { on: true, port };
    });
    sir_audio::demo::fill_status(&state);
    sir_audio::demo::start(state.clone());
    remote::start(state.clone(), remote::loopback);
    loop {
        state.remote.offer();
        if let Some(o) = state.remote.offered() {
            println!("http://127.0.0.1:{port}/#k={}  code {}", o.secret, o.code);
        }
        // A code is only good for three minutes; for looking around, always have one.
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if state.remote.offered().is_none() {
                break;
            }
        }
    }
}

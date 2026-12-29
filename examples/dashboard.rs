//! The dashboard with made-up sound, for looking at the page without opening a
//! window. This PC only: `dashboard [port] [channels] [mics]`.
use sir_audio::remote;

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u16>().expect("a number"));
    let port = args.next().unwrap_or(47811);
    let state = sir_audio::demo::state();
    let channels = args.next().unwrap_or(4) as usize;
    state.edit(|c| {
        c.params = sir_audio::demo::config(channels, false).params;
        sir_audio::demo::add_mics(&mut c.params, args.next().unwrap_or(0) as usize);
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

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use sir_audio::{config::State, demo};

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo_mode = args.iter().any(|a| a == "--demo") || cfg!(not(windows));
    #[cfg(windows)]
    if args.iter().any(|a| a == "--restore") {
        std::process::exit(sir_audio::win::system::restore());
    }
    #[cfg(windows)]
    if args.iter().any(|a| a == "--remove-firewall-rule") {
        sir_audio::win::network::remove_rule();
        return Ok(());
    }
    #[cfg(windows)]
    if let [first, path] = &args[..] {
        if first == "--install-driver" {
            std::process::exit(sir_audio::win::usbip::install(std::path::Path::new(path)));
        }
    }
    #[cfg(windows)]
    if !demo_mode && !sir_audio::win::system::claim_single_instance() {
        return Ok(());
    }
    let state = if demo_mode { demo::state() } else { State::load() };
    if let Some(folder) = state.log_folder() {
        sir_audio::log::start(&folder, state.peek(|c| c.logging));
    }
    #[cfg(windows)]
    let runtime = (!demo_mode).then(|| sir_audio::win::runtime::Runtime::start(state.clone()));
    #[cfg(windows)]
    if !demo_mode {
        sir_audio::win::system::listen_for_quit(state.clone());
    }
    if demo_mode {
        state.edit(|c| c.running = true);
        demo::start(state.clone());
    }
    #[cfg(windows)]
    let network = if demo_mode { sir_audio::remote::loopback } else { sir_audio::win::network::access };
    #[cfg(not(windows))]
    let network = sir_audio::remote::loopback;
    sir_audio::remote::start(state.clone(), network);
    if !demo_mode {
        sir_audio::update::start(state.clone());
    }
    let result = sir_audio::window::run(state, !demo_mode, |v| v);
    #[cfg(windows)]
    if let Some(r) = runtime {
        r.stop();
    }
    result
}

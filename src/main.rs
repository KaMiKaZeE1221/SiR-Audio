#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
use sir_audio::{config::State, demo, ui::App};

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo_mode = args.iter().any(|a| a == "--demo") || cfg!(not(windows));
    #[cfg(windows)]
    if args.iter().any(|a| a == "--restore") {
        std::process::exit(sir_audio::win::system::restore());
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SiR Audio")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([980.0, 660.0])
            .with_icon(sir_audio::ui::app_mark()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "SiR Audio",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            if !demo_mode {
                sir_audio::win::system::attach_window(cc, state.clone());
            }
            Ok(Box::new(App::new(&cc.egui_ctx, state)))
        }),
    );
    #[cfg(windows)]
    if let Some(r) = runtime {
        r.stop();
    }
    result
}

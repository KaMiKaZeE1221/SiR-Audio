//! The window: opening it, and going to the tray and back.
use crate::config::State;
use crate::ui::App;
use eframe::egui::ViewportBuilder;
use std::sync::Arc;

/// Stays here until the app is done. `desktop` adds the tray icon, shortcuts and
/// volume display; `place` can change how the window is made.
pub fn run(state: Arc<State>, desktop: bool, place: fn(ViewportBuilder) -> ViewportBuilder) -> eframe::Result {
    let mut lowered = desktop && state.peek(|c| c.start_minimized);
    #[cfg(windows)]
    if desktop {
        use crate::win::system;
        system::begin(state.clone());
        if lowered && state.peek(|c| c.minimize_to_tray) && system::begin_in_tray() {
            note!("Started in the tray");
            // Without a window there is nothing that could flash up.
            lowered = false;
            system::wait_in_tray();
        }
    }
    loop {
        let mut result = open(state.clone(), desktop, lowered, true, place);
        if let Err(e) = &result {
            note!("Couldn't draw with Direct3D ({e}); trying OpenGL");
            result = open(state.clone(), desktop, lowered, false, place);
        }
        lowered = false;
        // The window may have gone while it waited for new keys. Nobody else would
        // end that, and shortcuts are paused meanwhile.
        state.choosing_keys.store(false, std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        if crate::win::system::wait_in_tray() {
            continue;
        }
        break result;
    }
}

/// What the title bar and the taskbar show. Nothing may look for the window by it.
const TITLE: &str = concat!("SiR Audio ", env!("CARGO_PKG_VERSION"));

/// Opens the window and stays here until it closes.
fn open(state: Arc<State>, desktop: bool, lowered: bool, direct3d: bool, place: fn(ViewportBuilder) -> ViewportBuilder) -> eframe::Result {
    let viewport = ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([1240.0, 800.0])
        .with_min_inner_size([980.0, 660.0])
        .with_icon(crate::ui::app_mark());
    #[cfg(windows)]
    let viewport = crate::win::system::take_seat(viewport);
    eframe::run_native(
        "SiR Audio",
        crate::ui::window(place(viewport), direct3d),
        Box::new(move |cc| {
            #[cfg(windows)]
            if desktop {
                crate::win::system::attach_window(cc, lowered);
            }
            #[cfg(not(windows))]
            let _ = (desktop, lowered);
            Ok(Box::new(App::new(&cc.egui_ctx, state)))
        }),
    )
}

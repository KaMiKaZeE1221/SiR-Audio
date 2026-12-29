//! Takes pictures of every page with made-up sound: `shots <folder> [filter]`.
//! The window stays off the screen and never takes the focus.
use eframe::egui::*;
use sir_audio::config::{Action, DriverState, Hotkey, State, Target};
use sir_audio::params::*;
use sir_audio::ui::{App, Page, Tab};
use std::sync::{Arc, Mutex};

struct Shot {
    name: String,
    page: Page,
    size: (f32, f32),
    zoom: f32,
    channels: usize,
    long: bool,
    set: Box<dyn Fn(&State)>,
    /// Where to click before the picture, and where to leave the pointer.
    clicks: &'static [(f32, f32)],
    /// What to drag where. Still held when the picture is taken.
    drag: Option<[(f32, f32); 2]>,
}

const DEFAULT: (f32, f32) = (1240.0, 800.0);
const SMALL: (f32, f32) = (980.0, 660.0);
const WIDE: (f32, f32) = (1880.0, 980.0);

fn shots() -> Vec<Shot> {
    let shot = |name: &str, page, size, zoom, channels, long| Shot { name: name.into(), page, size, zoom, channels, long, set: Box::new(|_| {}), clicks: &[], drag: None };
    use Page::*;
    let mut all = vec![
        shot("mixer", Mixer, DEFAULT, 1.0, 4, false),
        shot("mixer-3-channels", Mixer, DEFAULT, 1.0, 3, false),
        shot("mixer-6-channels", Mixer, DEFAULT, 1.0, 6, false),
        shot("mixer-12-channels", Mixer, DEFAULT, 1.0, 12, false),
        shot("mixer-small", Mixer, SMALL, 1.0, 6, false),
        shot("mixer-small-3", Mixer, SMALL, 1.0, 3, false),
        shot("mixer-small-12-long-names", Mixer, SMALL, 1.0, 12, true),
        shot("mixer-wide-3", Mixer, WIDE, 1.0, 3, false),
        shot("mixer-wide-6", Mixer, WIDE, 1.0, 6, false),
        shot("mixer-wide-12", Mixer, WIDE, 1.0, 12, true),
        shot("mixer-150-percent", Mixer, DEFAULT, 1.5, 6, false),
        shot("channel", Channel(GAME), DEFAULT, 1.0, 4, false),
        shot("channel-small-long-name", Channel(CHAT), SMALL, 1.0, 12, true),
        shot("channel-wide", Channel(MEDIA), WIDE, 1.0, 6, false),
        shot("channel-150-percent", Channel(GAME), DEFAULT, 1.5, 4, false),
        shot("channel-tall", Channel(GAME), (1240.0, 1300.0), 1.0, 4, false),
        shot("mic", Channel(MIC), DEFAULT, 1.0, 4, false),
        shot("mic-small", Channel(MIC), SMALL, 1.0, 4, false),
        shot("mic-tall", Channel(MIC), (1240.0, 1500.0), 1.0, 4, false),
        shot("settings-devices", Settings(Tab::Devices), DEFAULT, 1.0, 4, false),
        shot("settings-devices-small", Settings(Tab::Devices), SMALL, 1.0, 4, false),
        shot("settings-shortcuts", Settings(Tab::Shortcuts), DEFAULT, 1.0, 4, false),
        shot("settings-shortcuts-12", Settings(Tab::Shortcuts), WIDE, 1.0, 12, true),
        shot("settings-shortcuts-small", Settings(Tab::Shortcuts), SMALL, 1.0, 6, false),
        shot("settings-general", Settings(Tab::General), DEFAULT, 1.0, 4, false),
    ];
    let toys = |s: &State| {
        s.edit(sir_audio::demo::play_things);
        // An air horn, as far as a picture can tell.
        let x: Vec<[f32; 2]> = (0..91_200).map(|i| {
            let t = i as f32 / 48_000.0;
            let puff = |a: f32, b: f32| ((t - a) * 40.0).clamp(0.0, 1.0) * ((b - t) * 14.0).clamp(0.0, 1.0) * (0.75 + 0.25 * (t * 63.0).sin());
            [(puff(0.1, 0.35) + puff(0.42, 0.62) + puff(0.7, 1.75)) * (0.8 + 0.2 * (t * 911.0).sin()); 2]
        }).collect();
        s.sounds.pretend("0.wav", &x);
        s.edit(|c| {
            if let Some(o) = c.sounds.sound_mut(2) {
                (o.start, o.end, o.fade_out) = (80, Some(1700), 420);
            }
        });
    };
    let sound = 2;
    for (name, page, size, zoom) in [
        ("soundboard", Soundboard, DEFAULT, 1.0), ("soundboard-small", Soundboard, SMALL, 1.0), ("soundboard-wide", Soundboard, WIDE, 1.0), ("soundboard-150-percent", Soundboard, DEFAULT, 1.5),
        ("sound", Sound(sound), DEFAULT, 1.0), ("sound-small", Sound(sound), SMALL, 1.0),
        ("voices", Voices, DEFAULT, 1.0), ("voices-small", Voices, SMALL, 1.0), ("voices-tall", Voices, (1240.0, 1300.0), 1.0),
        ("voice", Disguise(1000), DEFAULT, 1.0), ("voice-tall", Disguise(1000), (1240.0, 1500.0), 1.0), ("voice-ready-made", Disguise(12), SMALL, 1.0),
    ] {
        all.push(Shot { set: Box::new(toys), ..shot(name, page, size, zoom, 4, false) });
    }
    all.push(shot("soundboard-empty", Soundboard, DEFAULT, 1.0, 4, false));
    all.push(Shot { set: Box::new(toys), drag: Some([(300.0, 200.0), (640.0, 215.0)]), ..shot("soundboard-drag", Soundboard, DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(toys), clicks: &[(300.0, 45.0)], ..shot("sound-icons", Sound(sound), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(|s| { sir_audio::demo::play_things(&mut s.get()); s.edit(|c| { sir_audio::demo::add_mics(&mut c.params, 2); sir_audio::demo::play_things(c); }) }), ..shot("voices-more-mics", Voices, DEFAULT, 1.0, 4, false) });
    let newer = || sir_audio::update::read(&format!("version: 9.9.9\npath: SiR-Audio-Setup-9.9.9.exe\nsize: 42000000\nsha256: {}\n", "0".repeat(64))).unwrap();
    use sir_audio::update::Phase;
    all.push(Shot { set: Box::new(move |s| s.updates.set(Phase::Found(newer()))), ..shot("settings-update-found", Settings(Tab::General), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(move |s| s.updates.set(Phase::Ready(newer(), Default::default()))), ..shot("settings-update-ready", Settings(Tab::General), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(|s| s.updates.set(Phase::Failed("GitHub couldn't be reached.".into()))), ..shot("settings-update-failed", Settings(Tab::General), SMALL, 1.0, 4, false) });
    let stream = |s: &State| s.edit(|c| c.params.streamer_mode = true);
    all.push(Shot { set: Box::new(stream), ..shot("mixer-stream", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(stream), ..shot("mixer-stream-small-12", Mixer, SMALL, 1.0, 12, false) });
    all.push(Shot { set: Box::new(|s| s.edit(|c| c.running = false)), ..shot("mixer-off", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { clicks: &[(348.0, 99.0)], ..shot("open-channel-menu", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { clicks: &[(760.0, 42.0)], ..shot("open-output-list", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { clicks: &[(251.0, 44.0)], ..shot("open-icon-and-colour", Channel(GAME), DEFAULT, 1.0, 4, false) });
    all.push(Shot { clicks: &[(1000.0, 44.0)], ..shot("open-presets", Channel(GAME), DEFAULT, 1.0, 4, false) });
    all.push(Shot { clicks: &[(300.0, 752.0)], ..shot("open-chatmix-sides", Mixer, DEFAULT, 1.0, 6, false) });
    all.push(Shot {
        set: Box::new(|s| {
            s.status.lock().unwrap().refused = vec![Action::Mute(Target::Mic)];
            s.status.lock().unwrap().deaf = true;
            s.edit(|c| {
                c.lost_keys = vec![Action::Up(Target::Master)];
                c.bind(Action::Up(Target::Channel(2)), Some(Hotkey { ctrl: false, alt: false, shift: false, key: 0x6B }));
            });
        }),
        ..shot("settings-shortcuts-refused", Settings(Tab::Shortcuts), DEFAULT, 1.0, 4, false)
    });
    all.push(Shot {
        set: Box::new(|s| {
            let mut st = s.status.lock().unwrap();
            st.progress = Some((3, 5));
            st.cards.insert(sir_audio::cards::Key::Mic, sir_audio::cards::CardState::Starting);
        }),
        ..shot("starting", Channel(MIC), DEFAULT, 1.0, 4, false)
    });
    let stuck = |s: &State| {
        if let Some(a) = s.status.lock().unwrap().apps.iter_mut().find(|a| a.channel.is_some()) {
            a.stuck = true;
        }
    };
    all.push(Shot { set: Box::new(stuck), ..shot("mixer-stuck-app", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { drag: Some([(300.0, 112.0), (600.0, 300.0)]), ..shot("drag-channel", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { drag: Some([(300.0, 112.0), (600.0, 300.0)]), set: Box::new(|s| s.edit(|c| c.looks.theme = sir_audio::looks::Theme::Light)), ..shot("drag-channel-light", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { drag: Some([(300.0, 573.0), (600.0, 400.0)]), ..shot("drag-app", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { drag: Some([(300.0, 573.0), (1000.0, 735.0)]), ..shot("drag-app-out", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { drag: Some([(1137.0, 112.0), (300.0, 300.0)]), ..shot("drag-master", Mixer, DEFAULT, 1.0, 4, false) });
    let order = |s: &State| s.edit(|c| {
        c.params.move_strip(sir_audio::config::Target::Master, 0);
        c.params.move_strip(sir_audio::config::Target::Mic, 3);
    });
    all.push(Shot { set: Box::new(order), ..shot("mixer-moved", Mixer, DEFAULT, 1.0, 4, false) });
    let off = |s: &State| s.edit(|c| c.cards.mic = false);
    all.push(Shot { set: Box::new(off), ..shot("mic-off-mixer", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(off), ..shot("mic-off", Channel(MIC), (1240.0, 2300.0), 1.0, 4, false) });
    all.push(shot("mic-tall-on", Channel(MIC), (1240.0, 2300.0), 1.0, 4, false));
    let lost = |s: &State| {
        s.status.lock().unwrap().cards.insert(sir_audio::cards::Key::Mic, sir_audio::cards::CardState::Lost);
    };
    all.push(Shot { set: Box::new(lost), ..shot("mic-lost", Mixer, DEFAULT, 1.0, 4, false) });
    use sir_audio::remote::{Access, Report};
    let mut dash = |name: &str, size, report: Report, offer: bool| {
        all.push(Shot {
            set: Box::new(move |s| {
                s.edit(|c| c.dashboard.on = report != Report::Off);
                s.remote.pretend(report.clone());
                if offer {
                    s.remote.offer();
                }
            }),
            ..shot(name, Settings(Tab::Dashboard), size, 1.0, 4, false)
        })
    };
    let open = || Report::Open(vec!["192.168.1.20:47800".parse().unwrap()]);
    dash("dashboard-off", DEFAULT, Report::Off, false);
    dash("dashboard-open", DEFAULT, open(), false);
    dash("dashboard-pairing", DEFAULT, open(), true);
    dash("dashboard-pairing-small", SMALL, open(), true);
    dash("dashboard-firewall", DEFAULT, Report::Waiting(Access::Firewall), false);
    let marks = |s: &State| {
        s.edit(|c| {
            c.params.mic_mark = Mark { icon: Some("stage".into()), color: Some(COLORS[1]) };
            c.params.master_mark = Mark { icon: Some("speaker".into()), color: Some(COLORS[2]) };
            c.params.mic.out.mute = true;
        })
    };
    all.push(Shot { set: Box::new(marks), ..shot("own-mic-and-master", Mixer, DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(marks), clicks: &[(251.0, 44.0)], ..shot("open-mic-icon-and-colour", Channel(MIC), DEFAULT, 1.0, 4, false) });
    all.push(shot("settings-devices-tall", Settings(Tab::Devices), (1240.0, 1300.0), 1.0, 6, false));
    all.push(Shot { set: Box::new(|s| s.status.lock().unwrap().driver = DriverState::Missing), ..shot("settings-devices-no-driver", Settings(Tab::Devices), (1240.0, 1000.0), 1.0, 4, false) });
    all.push(shot("settings-appearance", Settings(Tab::Appearance), (1240.0, 1250.0), 1.0, 4, false));
    all.push(shot("settings-appearance-small", Settings(Tab::Appearance), SMALL, 1.0, 4, false));
    use sir_audio::looks::*;
    let mut look = |name: String, page, looks: Looks| all.push(Shot { set: Box::new(move |s| s.edit(|c| c.looks = looks)), ..shot(&name, page, DEFAULT, 1.0, 5, false) });
    for theme in Theme::ALL {
        let l = Looks { theme: *theme, ..Default::default() };
        look(format!("look-theme-{theme:?}-mixer"), Mixer, l);
        look(format!("look-theme-{theme:?}-channel"), Channel(GAME), l);
        look(format!("look-theme-{theme:?}-mic"), Channel(MIC), l);
    }
    for style in Style::ALL {
        look(format!("look-style-{style:?}-mixer"), Mixer, Looks { style: *style, ..Default::default() });
        look(format!("look-style-{style:?}-light"), Settings(Tab::General), Looks { style: *style, theme: Theme::Light, ..Default::default() });
    }
    for icons in IconSet::ALL {
        look(format!("look-icons-{icons:?}-mixer"), Mixer, Looks { icons: *icons, ..Default::default() });
        look(format!("look-icons-{icons:?}-devices"), Settings(Tab::Devices), Looks { icons: *icons, ..Default::default() });
    }
    for bars in Bars::ALL {
        look(format!("look-bars-{bars:?}"), Mixer, Looks { bars: *bars, ..Default::default() });
    }
    for eq in EqLook::ALL {
        look(format!("look-eq-{eq:?}"), Channel(GAME), Looks { eq: *eq, ..Default::default() });
    }
    // Ids are handed out in order, so these are known beforehand.
    let ids: Vec<ChannelId> = {
        let mut p = sir_audio::demo::config(4, false).params;
        sir_audio::demo::add_mics(&mut p, 4);
        p.voices.iter().map(|v| v.id).collect()
    };
    let mics = |n: usize| move |s: &State| s.edit(|c| { sir_audio::demo::add_mics(&mut c.params, n); });
    let mut more = |name: &str, page, size, n: usize| all.push(Shot { set: Box::new(mics(n)), ..shot(name, page, size, 1.0, 4, false) });
    more("mics-mixer-1", Mixer, DEFAULT, 1);
    more("mics-mixer-4", Mixer, DEFAULT, 4);
    more("mics-mixer-small-4", Mixer, SMALL, 4);
    more("mics-voice", Channel(ids[0]), DEFAULT, 4);
    more("mics-voice-tall", Channel(ids[0]), (1240.0, 2100.0), 4);
    more("mics-voice-small", Channel(ids[0]), SMALL, 4);
    more("mics-podcast", Channel(ids[3]), (1240.0, 1300.0), 4);
    more("mics-devices-tall", Settings(Tab::Devices), (1240.0, 1500.0), 2);
    more("mics-shortcuts", Settings(Tab::Shortcuts), DEFAULT, 4);
    all.push(shot("mics-new", NewMic, DEFAULT, 1.0, 4, false));
    all.push(Shot { set: Box::new(|s| s.status.lock().unwrap().driver = DriverState::Missing), ..shot("mics-new-small-no-driver", NewMic, SMALL, 1.0, 4, false) });
    let looped = ids[0];
    all.push(Shot { set: Box::new(move |s| { s.edit(|c| { sir_audio::demo::add_mics(&mut c.params, 1); }); s.status.lock().unwrap().loops.insert(looped, "Voicemod.exe".into()); }), ..shot("mics-loop", Channel(ids[0]), DEFAULT, 1.0, 4, false) });
    let wide = |s: &State| s.edit(|c| c.params.channels[0].strip.eq.choose(true));
    let loud = |s: &State| s.edit(|c| {
        let eq = &mut c.params.channels[0].strip.eq;
        eq.choose(true);
        eq.active_mut().iter_mut().enumerate().for_each(|(i, b)| b.gain = 9.0 * (i as f32 * 0.35).sin() + 3.0);
        eq.preset = "Custom".into();
    });
    all.push(Shot { set: Box::new(wide), ..shot("wide", Channel(GAME), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(loud), ..shot("wide-loud", Channel(GAME), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(loud), ..shot("wide-small", Channel(GAME), SMALL, 1.0, 4, false) });
    all.push(Shot { set: Box::new(loud), ..shot("wide-big", Channel(GAME), WIDE, 1.0, 4, false) });
    all.push(Shot { set: Box::new(wide), drag: Some([(400.0, 250.0), (900.0, 180.0)]), ..shot("wide-draw", Channel(GAME), DEFAULT, 1.0, 4, false) });
    for eq in EqLook::ALL {
        let eq = *eq;
        all.push(Shot { set: Box::new(move |s| { loud(s); s.edit(|c| c.looks.eq = eq); }), ..shot(&format!("wide-look-{eq:?}"), Channel(GAME), DEFAULT, 1.0, 4, false) });
    }
    all.push(shot("settings-general-tall", Settings(Tab::General), (1240.0, 1100.0), 1.0, 4, false));
    let ready = |s: &State| {
        s.edit(|c| { c.params.add_disguise(sir_audio::disguises::READY[2].clone()); });
        sir_audio::backup::pretend(s);
    };
    all.push(Shot { set: Box::new(ready), ..shot("import", Settings(Tab::General), DEFAULT, 1.0, 4, false) });
    all.push(Shot { set: Box::new(ready), ..shot("import-small", Settings(Tab::General), SMALL, 1.0, 4, false) });
    let done = |s: &State| s.moving.set(sir_audio::backup::Stage::Done(vec!["Your microphone \u{201c}Yeti (USB)\u{201d} isn't here. Microphone (Webcam) stays in use.".into(), "2 shortcuts are left out, because what they are for isn't here.".into()]));
    all.push(Shot { set: Box::new(done), ..shot("import-done", Settings(Tab::General), DEFAULT, 1.0, 4, false) });
    // Last, as the question stays open.
    all.push(Shot { clicks: &[(295.0, 404.0)], ..shot("export", Settings(Tab::General), (1240.0, 1100.0), 1.0, 4, false) });
    all.push(Shot { clicks: &[(1184.0, 378.0)], ..shot("cards-off-question", Settings(Tab::Devices), (1240.0, 1300.0), 1.0, 4, false) });
    all
}

struct Camera {
    app: App,
    state: Arc<State>,
    left: Vec<Shot>,
    frame: u32,
    folder: String,
    busy: Arc<Mutex<bool>>,
}

impl eframe::App for Camera {
    fn raw_input_hook(&mut self, _: &Context, input: &mut RawInput) {
        let Some(shot) = self.left.last() else { return };
        // Real pointer movements would spoil the pictures.
        input.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone));
        input.focused = true;
        input.predicted_dt = 1.0 / 30.0;
        if let Some([from, to]) = shot.drag {
            let (from, to) = (Pos2::from(from), Pos2::from(to));
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            match self.frame {
                11 => input.events.push(Event::PointerMoved(from)),
                12 => input.events.push(button(from, true)),
                f @ 13..=22 => input.events.push(Event::PointerMoved(from.lerp(to, (f - 12) as f32 / 10.0))),
                // Escape first, so that nothing is moved for the next picture.
                46 => input.events.extend([Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }, button(to, false)]),
                _ => {}
            }
        }
        for (i, (x, y)) in shot.clicks.iter().enumerate() {
            let pos = pos2(*x, *y);
            let start = 12 + i as u32 * 6;
            let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            match self.frame {
                f if f == start => input.events.push(Event::PointerMoved(pos)),
                f if f == start + 1 => input.events.push(button(true)),
                f if f == start + 2 => input.events.push(button(false)),
                _ => {}
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let Some(shot) = self.left.last() else {
            if !*self.busy.lock().unwrap() {
                std::process::exit(0);
            }
            ctx.request_repaint();
            return;
        };
        if self.frame == 0 {
            if *self.busy.lock().unwrap() {
                ctx.request_repaint();
                return self.app.draw(ui);
            }
            self.state.edit(|c| *c = sir_audio::demo::config(shot.channels, shot.long));
            {
                let mut s = self.state.status.lock().unwrap();
                s.refused.clear();
                s.loops.clear();
                s.apps.iter_mut().for_each(|a| a.stuck = false);
                s.driver = DriverState::Ready;
            }
            (shot.set)(&self.state);
            self.app.page = shot.page;
            ctx.set_pixels_per_point(shot.zoom);
            ctx.memory_mut(|m| m.reset_areas());
        }
        // Once the new zoom is in effect.
        if self.frame == 3 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(shot.size.into()));
        }
        self.app.draw(ui);
        self.frame += 1;
        if self.frame == 45 {
            let (busy, path) = (self.busy.clone(), format!("{}/{}.png", self.folder, shot.name));
            *busy.lock().unwrap() = true;
            ctx.request_screenshot(move |image: Arc<ColorImage>| {
                let [w, h] = image.resolution();
                image::save_buffer(&path, image.as_raw(), w as u32, h as u32, image::ColorType::Rgba8).unwrap();
                println!("{path} {w} x {h}");
                *busy.lock().unwrap() = false;
            });
        }
        if self.frame == 47 {
            self.left.pop();
            self.frame = 0;
        }
        ctx.request_repaint();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().expect("a folder for the pictures").clone();
    std::fs::create_dir_all(&folder).expect("a folder for the pictures");
    let mut left = shots();
    left.retain(|s| args.len() < 2 || args[1..].iter().any(|a| s.name.contains(a.as_str())));
    left.reverse();
    let state = State::new(sir_audio::demo::config(4, false), None);
    sir_audio::demo::start(state.clone());
    let viewport = ViewportBuilder::default()
        .with_title("SiR Audio pictures")
        .with_position([-20_000.0, -20_000.0])
        .with_active(false)
        .with_taskbar(false)
        .with_decorations(false)
        .with_inner_size(DEFAULT);
    let options = sir_audio::ui::window(viewport, std::env::var("GL").is_err());
    eframe::run_native("shots", options, Box::new(move |cc| {
        let app = App::new(&cc.egui_ctx, state.clone());
        Ok(Box::new(Camera { app, state, left, frame: 0, folder, busy: Default::default() }))
    }))
    .unwrap();
}

//! `--demo`: the real engine fed with made-up sound, touching no devices.
use crate::cards::CardState;
use crate::config::*;
use crate::engine::Engine;
use crate::params::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Made-up settings with this many channels, to see how the window copes.
pub fn config(channels: usize, long_names: bool) -> Config {
    const MORE: [(&str, &str); 10] = [
        ("Browser", "globe"),
        ("Music", "vinyl"),
        ("Alerts", "bell"),
        ("Film", "film"),
        ("Stream chat", "broadcast"),
        ("Racing", "car"),
        ("Friends", "users"),
        ("Radio", "radio"),
        ("System", "desktop"),
        ("Soundboard", "speaker"),
    ];
    const LONG: [&str; 4] =
        ["Competitive shooters", "Discord with the whole squad", "Music while I work", "Everything else on this PC"];
    let mut c = Config { running: true, guessed: true, ..Default::default() };
    let p = &mut c.params;
    p.channels.truncate(channels);
    for (name, icon) in MORE.into_iter().cycle() {
        if p.channels.len() >= channels {
            break;
        }
        let Some(ch) = p.add_channel().and_then(|id| p.channel_mut(id)) else { break };
        (ch.name, ch.icon) = (name.into(), icon.into());
    }
    let levels = [0.86, 0.72, 0.55, 0.8, 0.64, 0.92];
    for (i, ch) in p.channels.iter_mut().enumerate() {
        ch.strip.monitor.level = levels[i % levels.len()];
        if long_names {
            ch.name = LONG[i % LONG.len()].into();
        }
    }
    if let Some(c) = p.channel_mut(GAME) {
        c.strip.spatial.on = true;
        c.strip.eq = crate::presets::built_in(crate::presets::Kind::Game).swap_remove(1).eq;
    }
    if let Some(c) = p.channel_mut(CHAT) {
        c.strip.denoise.on = true;
    }
    if let Some(c) = p.channel_mut(AUX) {
        c.strip.monitor.mute = true;
    }
    p.mic.eq = crate::presets::built_in(crate::presets::Kind::Mic).swap_remove(1).eq;
    let keys = |key| Some(Hotkey { ctrl: true, alt: false, shift: true, key });
    c.bind(Action::Mute(Target::Mic), keys(0x4D));
    c.bind(Action::Up(Target::Channel(GAME)), keys(0x26));
    c.bind(Action::Down(Target::Channel(GAME)), keys(0x28));
    c.bind(Action::Mute(Target::Channel(CHAT)), keys(0x44));
    let dev = |n: &str| Some(DeviceRef { id: n.into(), name: n.into() });
    c.devices = Devices {
        output: dev(OUTPUTS[0]),
        mic: dev(INPUTS[0]),
        mic_out: dev(OUTPUTS[2]),
        stream_out: dev(OUTPUTS[3]),
        spare: dev(OUTPUTS[1]),
    };
    c
}

/// Up to four added mics: one for a voice changer, a copy, one that is plugged
/// in, and a mix. The first is what you get.
pub fn add_mics(p: &mut Params, count: usize) -> ChannelId {
    let webcam = DeviceRef { id: INPUTS[1].into(), name: INPUTS[1].into() };
    let mut first = MIC;
    for (name, icon, from) in [("Voice", "mask", Source::Own), ("Recording", "stage", Source::Sir), ("Webcam", "tv", Source::Device(webcam)), ("Podcast", "users", Source::Raw)].into_iter().take(count) {
        let Some(id) = p.add_voice(name, from) else { break };
        if first == MIC {
            first = id;
        }
        let v = p.voice_mut(id).unwrap();
        (v.icon, v.changer) = (icon.into(), name == "Voice");
        v.mic.out.level = 0.8;
        if name == "Podcast" {
            v.feeds.push(Feed::new(Source::Mic(first)));
            v.mic.denoise.on = true;
        }
    }
    first
}

/// A soundboard with something on it, and a few voices of one's own.
pub fn play_things(c: &mut Config) {
    use crate::disguises::{ready, Worn};
    use crate::sounds::{Play, Sound};
    let list = [("Air horn", "megaphone", 1900, Play::Restart), ("Rimshot", "drum", 1100, Play::Overlap), ("Sad notes", "sad", 3400, Play::Toggle), ("Applause", "clap", 5200, Play::Toggle),
        ("Laser", "lightning", 600, Play::Overlap), ("Suspense", "ghost", 6100, Play::Hold), ("Victory fanfare that goes on and on", "trophy", 8300, Play::Restart), ("Menu music", "music", 184_000, Play::Toggle), ("Door bell", "ringing", 1500, Play::Restart)];
    let id = c.sounds.boards[0].id;
    for (i, (name, icon, ms, how)) in list.into_iter().enumerate() {
        c.sounds.add(id, Sound { name: name.into(), icon: icon.into(), color: COLORS[i % COLORS.len()], file: format!("{i}.wav"), ms, how, repeat: name.contains("music"), ..Default::default() });
    }
    for name in ["Memes", "Music", "Raid night"] {
        c.sounds.add_board(name);
    }
    let first = c.sounds.sounds().next().map_or(0, |s| s.id);
    c.bind(Action::Play(first), Some(Hotkey { ctrl: false, alt: false, shift: false, key: 0x61 }));
    c.bind(Action::Play(first + 2), Some(Hotkey { ctrl: true, alt: true, shift: false, key: 0x53 }));
    c.bind(Action::StopSounds, Some(Hotkey { ctrl: false, alt: false, shift: false, key: 0x60 }));
    c.bind(Action::Wear(7), Some(Hotkey { ctrl: false, alt: false, shift: false, key: 0x67 }));
    let mut own = ready(12).unwrap().clone();
    (own.name, own.icon) = ("Swamp king".into(), "crown".into());
    c.params.add_disguise(own);
    c.params.mic.worn = Worn { on: true, id: 7 };
}

const OUTPUTS: [&str; 4] =
    ["Headphones (USB Audio Device)", "Monitor (High Definition Audio)", "CABLE Input (VB-Audio Virtual Cable)", "CABLE-A Input (VB-Audio Cable A)"];
const INPUTS: [&str; 2] = ["Microphone (USB Microphone)", "Webcam (HD Camera)"];

pub fn fill_status(state: &State) {
    let dev = |n: &&str| DeviceRef { id: n.to_string(), name: n.to_string() };
    let config = state.get();
    let mut s = state.status.lock().unwrap();
    let stuck: Vec<String> = s.apps.iter().filter(|a| a.stuck).map(|a| a.exe.clone()).collect();
    let app = |(exe, playing): (&str, bool)| AppInfo { exe: exe.into(), channel: config.channel_for(exe), playing, stuck: stuck.iter().any(|s| s == exe) };
    s.outputs = OUTPUTS.iter().map(dev).collect();
    s.inputs = INPUTS.iter().map(dev).collect();
    s.apps = [
        ("eldenring.exe", true),
        ("steam.exe", false),
        ("Discord.exe", true),
        ("Spotify.exe", true),
        ("chrome.exe", true),
        ("vlc.exe", false),
        ("obs64.exe", false),
    ]
    .map(app)
    .to_vec();
    let user = |exe: &str, active, direct| MicApp { exe: exe.into(), active, direct, voice: None };
    s.mic_apps = vec![user("Discord.exe", true, false), user("obs64.exe", true, true)];
    s.voice_players.clear();
    if let Some(v) = config.params.voices.iter().find(|v| v.has_own()) {
        s.mic_apps.push(MicApp { voice: Some(v.id), ..user("Discord.exe", true, false) });
        s.voice_players.insert(v.id, ["Voicemod.exe".to_string()].into());
    }
    s.live = config.running;
    s.screens = vec![("one".into(), "Screen 1: 2560 × 1440, main".into()), ("two".into(), "Screen 2: 1920 × 1080".into())];
    for ask in std::mem::take(&mut *state.asks.lock().unwrap()) {
        if let Ask::Autostart(on) = ask {
            s.autostart = on;
        }
    }
    let cards = if config.running && s.driver == DriverState::Ready { config.wanted_cards() } else { Vec::new() };
    s.formats = cards.iter().map(|w| (w.0, w.2)).collect();
    s.card_ids = cards.iter().map(|w| (w.0, w.1.clone())).collect();
    // One that is lost, for a picture of that, stays lost.
    let lost = |k: &crate::cards::Key| matches!(s.cards.get(k), Some(CardState::Lost));
    s.cards = cards.into_iter().map(|w| (w.0, if lost(&w.0) { CardState::Lost } else { CardState::On })).collect();
    #[cfg(windows)]
    if s.icons.is_empty() {
        s.icons = Arc::new(icons());
    }
}

/// Icons of the well-known apps that happen to be installed.
#[cfg(windows)]
fn icons() -> std::collections::HashMap<String, Option<Arc<AppIcon>>> {
    let var = |v: &str| std::env::var(v).unwrap_or_default();
    let (files, files86, local, roaming) = (var("ProgramFiles"), var("ProgramFiles(x86)"), var("LOCALAPPDATA"), var("APPDATA"));
    let discord = std::fs::read_dir(format!(r"{local}\Discord")).ok().and_then(|d| {
        d.flatten().map(|e| e.path().join("Discord.exe")).find(|p| p.exists()).map(|p| p.display().to_string())
    });
    [
        ("chrome.exe", format!(r"{files}\Google\Chrome\Application\chrome.exe")),
        ("vlc.exe", format!(r"{files}\VideoLAN\VLC\vlc.exe")),
        ("steam.exe", format!(r"{files86}\Steam\steam.exe")),
        ("obs64.exe", format!(r"{files}\obs-studio\bin\64bit\obs64.exe")),
        ("spotify.exe", format!(r"{roaming}\Spotify\Spotify.exe")),
        ("discord.exe", discord.unwrap_or_default()),
        ("eldenring.exe", String::new()),
    ]
    .into_iter()
    .map(|(exe, path)| (exe.to_string(), crate::win::icons::of(&path).map(Arc::new)))
    .collect()
}

/// What has to be brought to the engine from outside.
pub fn feeds(voices: &[Voice]) -> Vec<(ChannelId, u64)> {
    voices.iter().flat_map(|v| v.feeds.iter().map(|f| (v.id, &f.from))).filter(|(_, s)| !matches!(s, Source::Sir | Source::Mic(_))).map(|(id, s)| (id, s.key())).collect()
}

pub struct Synth {
    seed: u32,
    n: u64,
    low: Vec<f32>,
}

impl Default for Synth {
    fn default() -> Self {
        Self { seed: 1, n: 0, low: vec![0.0; MAX_CHANNELS + 1] }
    }
}

impl Synth {
    /// Fills every channel and the mic with something that sounds alive.
    pub fn fill(&mut self, engine: &mut Engine, ids: &[ChannelId], feeds: &[(ChannelId, u64)], frames: usize) {
        engine.begin(frames);
        for (c, id) in ids.iter().map(Some).chain([None]).enumerate() {
            let buf = match id {
                Some(id) => engine.input(*id),
                None => &mut engine.mic,
            };
            let level = [0.5, 0.35, 0.45, 0.2, 0.4][c % 5];
            for i in 0..frames {
                let t = (self.n + i as u64) as f32 / 48_000.0;
                self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let white = (self.seed >> 16) as f32 / 32768.0 - 1.0;
                self.low[c] += (white - self.low[c]) * 0.08;
                let pulse = (0.55 + 0.45 * (t * (1.3 + (c % 7) as f32 * 0.9)).sin()).max(0.0);
                let v = (self.low[c] * 1.6 + white * 0.05) * pulse * level;
                buf[i * 2] = v;
                buf[i * 2 + 1] = v * 0.9;
            }
        }
        for (id, key) in feeds {
            let sound = engine.mic.clone();
            engine.feed(*id, *key, |b| b.iter_mut().zip(&sound).for_each(|(b, s)| *b = *s));
        }
        self.n += frames as u64;
        engine.process();
    }
}

/// As if everything were installed.
pub fn state() -> Arc<State> {
    state_in(None)
}

/// With a folder of its own, where sounds can be added.
pub fn state_in(config_file: Option<std::path::PathBuf>) -> Arc<State> {
    let state = State::new(config(4, false), config_file);
    state.status.lock().unwrap().driver = DriverState::Ready;
    state
}

pub fn start(state: Arc<State>) {
    std::thread::spawn(move || {
        let mut engine = Engine::new(state.shared.clone());
        let mut synth = Synth::default();
        let (start, mut done) = (Instant::now(), 0u64);
        loop {
            fill_status(&state);
            let ids: Vec<_> = state.peek(|c| c.params.channels.iter().map(|c| c.id).collect());
            let feeds = feeds(&state.peek(|c| c.params.voices.clone()));
            while (done as f32) < start.elapsed().as_secs_f32() * 48_000.0 {
                synth.fill(&mut engine, &ids, &feeds, 480);
                done += 480;
            }
            state.shared.deck.tidy();
            std::thread::sleep(Duration::from_millis(10));
        }
    });
}

//! Saved settings, and the live copy every part of the app shares.
use crate::engine::Shared;
use crate::params::*;
use crate::presets::Preset;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Devices {
    /// Where you listen.
    pub output: Option<DeviceRef>,
    pub mic: Option<DeviceRef>,
    /// Virtual cable that other apps use as their microphone.
    pub mic_out: Option<DeviceRef>,
    pub stream_out: Option<DeviceRef>,
    /// Unused, muted output that holds the apps' untreated sound.
    pub spare: Option<DeviceRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Action {
    MuteMic,
    MuteAll,
    MuteChat,
    VolumeUp,
    VolumeDown,
    MixToGame,
    MixToChat,
}

impl Action {
    pub const ALL: [Self; 7] = [
        Self::MuteMic,
        Self::MuteAll,
        Self::MuteChat,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::MixToGame,
        Self::MixToChat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MuteMic => "Mute or unmute mic",
            Self::MuteAll => "Mute or unmute everything you hear",
            Self::MuteChat => "Mute or unmute Chat",
            Self::VolumeUp => "Master volume up",
            Self::VolumeDown => "Master volume down",
            Self::MixToGame => "ChatMix towards Game",
            Self::MixToChat => "ChatMix towards Chat",
        }
    }

    pub fn apply(self, p: &mut Params) {
        let nudge = |v: f32, by: f32| ((v + by) * 20.0).round() / 20.0;
        match self {
            Self::MuteMic => p.mic.out.mute ^= true,
            Self::MuteAll => p.master.mute ^= true,
            Self::MuteChat => p.strips[CHAT].monitor.mute ^= true,
            Self::VolumeUp => p.master.level = nudge(p.master.level, 0.05).min(1.0),
            Self::VolumeDown => p.master.level = nudge(p.master.level, -0.05).max(0.0),
            Self::MixToGame => p.chatmix = nudge(p.chatmix, -0.1).max(-1.0),
            Self::MixToChat => p.chatmix = nudge(p.chatmix, 0.1).min(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code.
    pub key: u32,
}

/// How to undo what the mixer changed in Windows. On disk before the change is
/// made, so a crash can be cleaned up on the next start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Undo {
    pub spare_id: String,
    pub spare_was_muted: bool,
}

/// An app's output per kind of sound (console, multimedia, calls), as device
/// ids. `None` is the Windows default.
pub type AppChoice = [Option<String>; 3];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub params: Params,
    pub devices: Devices,
    /// Mixer on or off.
    pub running: bool,
    /// Lower-case exe name to channel. `None` means the user took it out.
    pub rules: BTreeMap<String, Option<usize>>,
    /// Channel for apps without a rule.
    pub catch_all: Option<usize>,
    pub presets: Vec<Preset>,
    pub hotkeys: BTreeMap<Action, Hotkey>,
    pub close_to_tray: bool,
    pub undo: Option<Undo>,
    /// Apps sent to the spare output, by exe path, with what they used before.
    /// Windows only lets an app be put back while it runs, so closed ones wait
    /// here until they are next opened.
    pub moved: BTreeMap<String, AppChoice>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            params: Params::default(),
            devices: Devices::default(),
            running: false,
            rules: BTreeMap::new(),
            catch_all: Some(GAME),
            presets: Vec::new(),
            hotkeys: BTreeMap::new(),
            close_to_tray: true,
            undo: None,
            moved: BTreeMap::new(),
        }
    }
}

const CHAT_APPS: [&str; 9] = [
    "discord.exe", "discordptb.exe", "discordcanary.exe", "ts3client_win64.exe", "teamspeak.exe",
    "ms-teams.exe", "zoom.exe", "skype.exe", "mumble.exe",
];
const MEDIA_APPS: [&str; 13] = [
    "spotify.exe", "chrome.exe", "msedge.exe", "msedgewebview2.exe", "firefox.exe", "brave.exe",
    "opera.exe", "vivaldi.exe", "vlc.exe", "itunes.exe", "applemusic.exe", "tidal.exe", "foobar2000.exe",
];

impl Config {
    /// The user's choice first, then well-known apps, then the catch-all.
    pub fn channel_for(&self, exe: &str) -> Option<usize> {
        let exe = exe.to_lowercase();
        if let Some(rule) = self.rules.get(&exe) {
            return rule.filter(|c| *c < CHANNELS);
        }
        if CHAT_APPS.contains(&exe.as_str()) {
            return Some(CHAT);
        }
        if MEDIA_APPS.contains(&exe.as_str()) {
            return Some(2);
        }
        self.catch_all
    }

    /// Why the mixer can't start with these devices, if it can't.
    pub fn device_problem(&self) -> Option<&'static str> {
        let d = &self.devices;
        let id = |r: &Option<DeviceRef>| r.as_ref().map(|r| r.id.clone());
        let (out, spare) = (id(&d.output), id(&d.spare));
        if out.is_none() {
            return Some("Choose the headphones or speakers you listen on.");
        }
        if spare.is_none() {
            return Some("Choose a spare output. Any output you don't listen on will do.");
        }
        if out == spare {
            return Some("The spare output has to be different from the one you listen on.");
        }
        for (other, msg) in [
            (id(&d.mic_out), "The mic output can't also be your headphones or the spare output."),
            (id(&d.stream_out), "The stream output can't also be your headphones or the spare output."),
        ] {
            if other.is_some() && (other == out || other == spare) {
                return Some(msg);
            }
        }
        if d.mic_out.is_some() && id(&d.mic_out) == id(&d.stream_out) {
            return Some("The mic and stream outputs have to be two different devices.");
        }
        None
    }
}

/// Outputs that belong to other mixers or virtual cables.
pub fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    ["virtual", "sonar", "cable", "voicemeeter", "vb-audio"].iter().any(|w| n.contains(w))
}

/// First-run guess at sensible devices. `default` is the Windows default output.
pub fn suggest(d: &mut Devices, outputs: &[DeviceRef], inputs: &[DeviceRef], default: Option<&str>) {
    let screen = |n: &str| {
        let n = n.to_lowercase();
        ["high definition audio", "nvidia", "hdmi", "display", "digital output", "spdif"].iter().any(|w| n.contains(w))
    };
    if d.output.is_none() {
        d.output = outputs
            .iter()
            .find(|o| default == Some(&o.id) && !is_virtual(&o.name))
            .or_else(|| outputs.iter().find(|o| !is_virtual(&o.name) && !screen(&o.name)))
            .cloned();
    }
    if d.spare.is_none() {
        let free = |o: &&DeviceRef| Some(*o) != d.output.as_ref();
        d.spare = outputs
            .iter()
            .filter(free)
            .find(|o| screen(&o.name) && !is_virtual(&o.name))
            .or_else(|| outputs.iter().filter(free).find(|o| !is_virtual(&o.name)))
            .cloned();
    }
    if d.mic.is_none() {
        d.mic = inputs.iter().find(|i| !is_virtual(&i.name)).cloned();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppInfo {
    pub exe: String,
    pub channel: Option<usize>,
    pub playing: bool,
    /// Set when the app ignores Windows' per-app output.
    pub stuck: bool,
}

/// What the audio side reports back to the window.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub outputs: Vec<DeviceRef>,
    pub inputs: Vec<DeviceRef>,
    pub apps: Vec<AppInfo>,
    pub live: bool,
    pub error: Option<String>,
    pub other_mixer: bool,
    pub default_output: Option<String>,
}

struct Inner {
    config: Config,
    dirty: Option<Instant>,
}

pub struct State {
    inner: Mutex<Inner>,
    pub shared: Arc<Shared>,
    pub status: Mutex<Status>,
    path: Option<PathBuf>,
}

impl State {
    pub fn new(config: Config, path: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            shared: Shared::new(config.params.clone()),
            inner: Mutex::new(Inner { config, dirty: None }),
            status: Mutex::default(),
            path,
        })
    }

    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("XDG_CONFIG_HOME"))?;
        Some(PathBuf::from(base).join("SiR Audio").join("config.json"))
    }

    pub fn load() -> Arc<Self> {
        let path = Self::default_path();
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let config = match text.as_deref().map(serde_json::from_str::<Config>) {
            Some(Ok(c)) => c,
            Some(Err(_)) => {
                // Keep a damaged file instead of overwriting it.
                if let Some(p) = &path {
                    let _ = std::fs::rename(p, p.with_extension("broken.json"));
                }
                Config::default()
            }
            None => Config::default(),
        };
        Self::new(config, path)
    }

    pub fn get(&self) -> Config {
        self.inner.lock().unwrap().config.clone()
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut Config) -> R) -> R {
        let mut g = self.inner.lock().unwrap();
        let before = g.config.params.clone();
        let r = f(&mut g.config);
        if g.config.params != before {
            self.shared.set_params(&g.config.params);
        }
        g.dirty.get_or_insert_with(Instant::now);
        r
    }

    /// Writes to disk if something changed at least a second ago (or now, if forced).
    pub fn save(&self, now: bool) {
        let config = {
            let mut g = self.inner.lock().unwrap();
            match g.dirty {
                Some(t) if now || t.elapsed() > Duration::from_secs(1) => g.dirty = None,
                _ => return,
            }
            g.config.clone()
        };
        let Some(path) = &self.path else { return };
        let Ok(text) = serde_json::to_string_pretty(&config) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str) -> DeviceRef {
        DeviceRef { id: name.into(), name: name.into() }
    }

    #[test]
    fn suggests_real_devices_on_a_pc_with_sonar() {
        let outs = ["SteelSeries Sonar - Gaming (SteelSeries Sonar Virtual Audio Device)", "Speakers (Sound BlasterX AE-5)",
            "3 - Odyssey G50F (AMD High Definition Audio Device)"].map(dev);
        let ins = ["SteelSeries Sonar - Microphone (SteelSeries Sonar Virtual Audio Device)", "Microphone (AVerMedia AM310)"].map(dev);
        let mut d = Devices::default();
        suggest(&mut d, &outs, &ins, Some(&outs[0].id));
        assert_eq!(d.output.as_ref(), Some(&outs[1]));
        assert_eq!(d.spare.as_ref(), Some(&outs[2]));
        assert_eq!(d.mic.as_ref(), Some(&ins[1]));
        assert!(Config { devices: d, ..Default::default() }.device_problem().is_none());
    }

    #[test]
    fn one_device_is_never_used_for_two_jobs() {
        let mut d = Devices::default();
        suggest(&mut d, &[dev("Speakers")], &[], Some("Speakers"));
        assert!(d.spare.is_none());
        let mut c = Config { devices: d, ..Default::default() };
        assert!(c.device_problem().is_some());
        c.devices.spare = c.devices.output.clone();
        assert!(c.device_problem().is_some());
    }

    #[test]
    fn rules_beat_defaults() {
        let mut c = Config::default();
        assert_eq!(c.channel_for("Discord.exe"), Some(CHAT));
        assert_eq!(c.channel_for("eldenring.exe"), Some(GAME));
        c.rules.insert("discord.exe".into(), None);
        c.catch_all = None;
        assert_eq!(c.channel_for("Discord.exe"), None);
        assert_eq!(c.channel_for("eldenring.exe"), None);
    }

    #[test]
    fn settings_survive_saving_and_old_files_still_load() {
        let mut c = Config::default();
        c.params.strips[1].eq.bands[3].gain = -4.5;
        c.hotkeys.insert(Action::MuteMic, Hotkey { ctrl: true, alt: false, shift: true, key: 77 });
        c.rules.insert("a.exe".into(), None);
        c.moved.insert(r"C:\a.exe".into(), [None, Some("{0.0.0.00000000}.{x}".into()), None]);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let old: Config = serde_json::from_str(r#"{"params":{"chatmix":0.5}}"#).unwrap();
        assert_eq!(old.params.chatmix, 0.5);
        assert_eq!(old.catch_all, Some(GAME));
    }
}

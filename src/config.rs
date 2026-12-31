//! Saved settings, and the live copy every part of the app shares.
use crate::cards::{CardState, Format, Key, Plugged, Wanted};
use crate::disguises::DisguiseId;
use crate::engine::Shared;
use crate::log::Level;
use crate::looks::Looks;
use crate::params::*;
use crate::presets::Preset;
use crate::sounds::SoundId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    Master,
    Mic,
    Channel(ChannelId),
    /// A mic that was added.
    Voice(ChannelId),
}

/// "Speakers (2- USB Mic)" without the number, which Windows adds by itself
/// when a device moves to another USB port.
pub(crate) fn plain_name(name: &str) -> String {
    match name.split_once('(') {
        Some((kind, rest)) => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let rest = if digits > 0 { rest[digits..].strip_prefix("- ").unwrap_or(rest) } else { rest };
            format!("{kind}({rest}")
        }
        None => name.into(),
    }
}

impl Devices {
    /// Finds devices again that Windows gave a new id, as it does for a USB
    /// device in another port. Only when there can be no doubt which one it is.
    /// `more` are inputs that added mics use.
    pub fn relink<'a>(&'a mut self, outputs: &'a [DeviceRef], inputs: &'a [DeviceRef], more: Vec<&'a mut DeviceRef>) -> bool {
        let mut used: Vec<String> = [&self.output, &self.mic, &self.mic_out, &self.stream_out, &self.spare].into_iter().flatten().map(|d| d.id.clone()).collect();
        
        let mut changed = false;
        let slots = [(&mut self.output, outputs), (&mut self.spare, outputs), (&mut self.mic_out, outputs), (&mut self.stream_out, outputs), (&mut self.mic, inputs)];
        let slots = slots.into_iter().filter_map(|(slot, list)| Some((slot.as_mut()?, list, false)));
        for (d, list, shared) in slots.chain(more.into_iter().map(|d| (d, inputs, true))) {
            if list.iter().any(|l| l.id == d.id) {
                continue;
            }
            let name = plain_name(&d.name);
            let mut same = list.iter().filter(|l| plain_name(&l.name) == name);
            if let (Some(found), None) = (same.next(), same.next()) {
                // Several mics may use the same input.
                if shared || !used.contains(&found.id) {
                    used.push(found.id.clone());
                    *d = found.clone();
                    changed = true;
                }
            }
        }
        changed
    }
}

/// Something a keyboard shortcut can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    Mute(Target),
    Up(Target),
    Down(Target),
    MixLeft,
    MixRight,
    /// Whatever pressing the sound's button does.
    Play(SoundId),
    StopSounds,
    /// The voice changer of a mic, on or off.
    Disguise(Target),
    /// Puts a voice on SiR Mic, or takes it off again.
    Wear(DisguiseId),
    /// For as long as the keys are held.
    WearHeld(DisguiseId),
}

impl Target {
    pub fn name(self, p: &Params) -> String {
        match self {
            Self::Master => "Master".into(),
            Self::Mic => "Mic".into(),
            Self::Channel(id) => p.channel(id).map_or("Removed channel".into(), |c| c.name.clone()),
            Self::Voice(id) => p.voice(id).map_or("Removed mic".into(), |v| v.name.clone()),
        }
    }

    pub fn fader(self, p: &mut Params) -> Option<&mut Fader> {
        match self {
            Self::Master => Some(&mut p.master),
            Self::Mic => Some(&mut p.mic.out),
            Self::Channel(id) => p.channel_mut(id).map(|c| &mut c.strip.monitor),
            Self::Voice(id) => p.voice_mut(id).map(|v| &mut v.mic.out),
        }
    }

    pub fn mic(self, p: &mut Params) -> Option<&mut Mic> {
        match self {
            Self::Mic => Some(&mut p.mic),
            Self::Voice(id) => p.voice_mut(id).map(|v| &mut v.mic),
            _ => None,
        }
    }
}

/// Up to 0.9.2, a settings file with a shortcut it doesn't know couldn't be read
/// at all. So newer kinds are kept apart, where it doesn't look, and anything
/// unknown in there is left out.
fn known<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<(Action, Hotkey)>, D::Error> {
    Ok(Vec::<Value>::deserialize(d)?.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

impl Action {
    pub fn target(self) -> Option<Target> {
        match self {
            Self::Mute(t) | Self::Up(t) | Self::Down(t) | Self::Disguise(t) => Some(t),
            _ => None,
        }
    }

    pub fn label(self, p: &Params) -> String {
        match self {
            Self::Mute(t) => format!("{}, mute", t.name(p)),
            Self::Up(t) => format!("{}, volume up", t.name(p)),
            Self::Down(t) => format!("{}, volume down", t.name(p)),
            Self::MixLeft => "ChatMix to the left".into(),
            Self::MixRight => "ChatMix to the right".into(),
            // Its name is known to the soundboard; see `Config::label`.
            Self::Play(_) => "A sound".into(),
            Self::StopSounds => "Stop all sounds".into(),
            Self::Disguise(t) => format!("{}, voice changer", t.name(p)),
            Self::Wear(id) => format!("Voice: {}", p.disguise(id).map_or("removed", |d| &d.name)),
            Self::WearHeld(id) => format!("Voice: {}, while held", p.disguise(id).map_or("removed", |d| &d.name)),
        }
    }

    /// Holding the keys keeps going. Mute and the like would flicker.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Up(_) | Self::Down(_) | Self::MixLeft | Self::MixRight)
    }

    fn new_in_0_10(&self) -> bool {
        matches!(self, Self::Play(_) | Self::StopSounds | Self::Disguise(_) | Self::Wear(_) | Self::WearHeld(_))
    }

    pub fn apply(self, p: &mut Params) {
        let nudge = |v: f32, by: f32| ((v + by) * 20.0).round() / 20.0;
        match self {
            Self::Mute(t) => {
                if let Some(f) = t.fader(p) {
                    f.mute ^= true;
                }
            }
            Self::Up(t) => {
                if let Some(f) = t.fader(p) {
                    f.level = nudge(f.level, 0.05).min(1.0);
                }
            }
            Self::Down(t) => {
                if let Some(f) = t.fader(p) {
                    f.level = nudge(f.level, -0.05).max(0.0);
                }
            }
            Self::MixLeft => p.chatmix = nudge(p.chatmix, -0.1).max(-1.0),
            Self::MixRight => p.chatmix = nudge(p.chatmix, 0.1).min(1.0),
            Self::Disguise(t) => {
                if let Some(m) = t.mic(p) {
                    m.worn.on ^= true;
                }
            }
            Self::Wear(id) if p.disguise(id).is_some() => {
                let w = &mut p.mic.worn;
                *w = crate::disguises::Worn { on: !(w.on && w.id == id), id };
            }
            Self::WearHeld(id) if p.disguise(id).is_some() => p.mic.worn = crate::disguises::Worn { on: true, id },
            Self::Wear(_) | Self::WearHeld(_) | Self::Play(_) | Self::StopSounds => {}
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

impl Hotkey {
    /// Without Ctrl or Alt. Windows would keep such a key from every other
    /// program, so the mixer only listens along instead of claiming it.
    pub fn shared(self) -> bool {
        !self.ctrl && !self.alt
    }

    /// Letters, digits and editing keys need Ctrl or Alt: pressing them all day
    /// would change the volume all day. Function, number pad and media keys can
    /// stand alone.
    pub fn allowed(self) -> bool {
        !self.shared() || matches!(self.key, 0x60..=0x6F | 0x70..=0x87 | 0xAD..=0xB7)
    }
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

/// The mixer's own sound devices ("SiR Game", "SiR Mic").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardSettings {
    pub on: bool,
    pub mic: bool,
    /// Those in Windows right now, to clean up after a crash.
    pub plugged: Vec<Plugged>,
    /// Windows' default devices from before ours were there, for as long as
    /// they are.
    pub defaults: Option<DefaultDevices>,
    /// Make them the Windows defaults while the mixer is on, so that every
    /// app plays into a channel by itself.
    pub take_defaults: bool,
    /// Ours that the user made the Windows default with a button in here.
    pub chosen: BTreeSet<String>,
    /// What all of them offer Windows, and those that differ.
    pub format: Format,
    pub formats: Vec<(Key, Format)>,
}

impl CardSettings {
    pub fn format_of(&self, key: Key) -> Format {
        self.formats.iter().find(|f| f.0 == key).map_or(self.format, |f| f.1)
    }

    /// `None` follows the setting for all.
    pub fn set_format(&mut self, key: Key, format: Option<Format>) {
        self.formats.retain(|f| f.0 != key);
        self.formats.extend(format.map(|f| (key, f)));
    }
}

impl Default for CardSettings {
    fn default() -> Self {
        Self { on: true, mic: true, plugged: Vec::new(), defaults: None, take_defaults: true, chosen: BTreeSet::new(), format: Format::default(), formats: Vec::new() }
    }
}

/// Device ids: output, output for calls, input, input for calls.
pub type DefaultDevices = [Option<String>; 4];

/// The driver that lets Windows see our sound devices.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DriverState {
    #[default]
    Missing,
    /// Too old, with its version.
    Old(String),
    Ready,
}

/// Where the volume display appears and for how long.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumePopup {
    pub spot: Spot,
    /// The screen it stays on, as Windows names it. Without one it follows the
    /// window in use.
    pub screen: Option<String>,
    pub seconds: f32,
}

impl Default for VolumePopup {
    fn default() -> Self {
        Self { spot: Spot::default(), screen: None, seconds: 1.3 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Spot {
    /// Column and row, 0 to 2 each: corners, edges and the centre.
    At(u8, u8),
    /// Where it was dragged to: parts of the free space, 0 to 1.
    Own(f32, f32),
}

impl Default for Spot {
    fn default() -> Self {
        Spot::At(1, 2)
    }
}

/// Format of the settings file. 0.1.0 wrote none.
pub const FORMAT: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub format: u32,
    pub params: Params,
    pub devices: Devices,
    /// The first guess at them was made. After that an empty one was meant.
    pub guessed: bool,
    /// Mixer on or off.
    pub running: bool,
    /// Lower-case exe name to channel. `None` means the user took it out.
    pub rules: BTreeMap<String, Option<ChannelId>>,
    /// Channel for apps without a rule.
    pub catch_all: Option<ChannelId>,
    pub presets: Vec<Preset>,
    pub hotkeys: Vec<(Action, Hotkey)>,
    /// Only in the file: those that 0.9.2 doesn't know.
    #[serde(deserialize_with = "known")]
    pub more_hotkeys: Vec<(Action, Hotkey)>,
    /// Show the volume on screen for a moment when a shortcut changes it.
    pub show_volume: bool,
    pub popup: VolumePopup,
    /// Look for a new version now and then.
    pub check_updates: bool,
    pub close_to_tray: bool,
    /// The minimize button goes to the tray instead of the taskbar.
    pub minimize_to_tray: bool,
    /// Start in the tray or the taskbar, whichever minimizing goes to.
    pub start_minimized: bool,
    pub undo: Option<Undo>,
    pub cards: CardSettings,
    pub logging: Level,
    /// Shortcuts that a new version had to take off their keys.
    pub lost_keys: Vec<Action>,
    pub looks: Looks,
    pub sounds: crate::sounds::Shelf,
    /// A voice that is on stays on after a restart.
    pub keep_voice: bool,
    pub dashboard: crate::remote::Settings,
    /// Pages of the dashboard that were kept as layouts.
    pub layouts: crate::kept::Kept<Vec<crate::remote::Saved>>,
    /// Apps sent to one of our devices or the spare output, by exe path, with what they used before.
    /// Windows only lets an app be put back while it runs, so closed ones wait
    /// here until they are next opened.
    pub moved: BTreeMap<String, AppChoice>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            format: FORMAT,
            params: Params::default(),
            devices: Devices::default(),
            guessed: false,
            running: false,
            rules: BTreeMap::new(),
            catch_all: Some(GAME),
            presets: Vec::new(),
            hotkeys: Vec::new(),
            more_hotkeys: Vec::new(),
            show_volume: true,
            popup: VolumePopup::default(),
            check_updates: true,
            close_to_tray: true,
            minimize_to_tray: false,
            start_minimized: false,
            undo: None,
            cards: CardSettings::default(),
            logging: Level::default(),
            lost_keys: Vec::new(),
            looks: Looks::default(),
            sounds: Default::default(),
            keep_voice: false,
            dashboard: Default::default(),
            layouts: Default::default(),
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
    pub fn channel_for(&self, exe: &str) -> Option<ChannelId> {
        let exe = exe.to_lowercase();
        let exists = |id: &ChannelId| self.params.channel(*id).is_some();
        match self.rules.get(&exe) {
            Some(None) => return None,
            Some(Some(id)) if exists(id) => return Some(*id),
            _ => {}
        }
        let usual = if CHAT_APPS.contains(&exe.as_str()) {
            Some(CHAT)
        } else if MEDIA_APPS.contains(&exe.as_str()) {
            Some(MEDIA)
        } else {
            None
        };
        usual.filter(exists).or(self.catch_all.filter(exists))
    }

    /// Removes a channel and everything that points at it. Its apps go to the
    /// catch-all channel.
    pub fn remove_channel(&mut self, id: ChannelId) {
        self.params.channels.retain(|c| c.id != id);
        if self.catch_all == Some(id) {
            self.catch_all = self.params.channels.first().map(|c| c.id);
        }
        self.rules.retain(|_, r| *r != Some(id));
        self.hotkeys.retain(|(a, _)| a.target() != Some(Target::Channel(id)));
        self.cards.set_format(Key::Channel(id), None);
    }

    /// The same for an added mic. Others that were mixed from it go on without.
    pub fn remove_voice(&mut self, id: ChannelId) {
        self.params.remove_voice(id);
        self.hotkeys.retain(|(a, _)| a.target() != Some(Target::Voice(id)));
        self.cards.set_format(Key::Voice(id), None);
        self.cards.set_format(Key::Return(id), None);
    }

    /// The sound devices Windows should have while the mixer is on.
    pub fn wanted_cards(&self) -> Vec<Wanted> {
        let s = &self.cards;
        if !s.on {
            return Vec::new();
        }
        let extra = [(s.mic, Key::Mic, "SiR Mic"), (true, Key::Stream, "SiR Stream")];
        let short = |n: &str| n.trim().chars().take(60).collect::<String>();
        let mut all: Vec<Wanted> = self.params.channels.iter().map(|c| (Key::Channel(c.id), format!("SiR {}", short(&c.name))))
            .chain(extra.into_iter().filter(|e| e.0).map(|e| (e.1, e.2.to_string())))
            .map(|(key, name)| (key, name, s.format_of(key))).collect();
        for v in &self.params.voices {
            // Two mics with the same name couldn't be told apart in Discord.
            let plain = format!("SiR {}", short(&v.name));
            let taken = |n: &str| all.iter().any(|w| w.1.eq_ignore_ascii_case(n));
            let name = if !taken(&plain) { plain } else { (2..).map(|n| format!("{plain} {n}")).find(|n| !taken(n)).unwrap_or_default() };
            if v.has_own() {
                all.push((Key::Return(v.id), format!("To {name}"), s.format_of(Key::Return(v.id))));
            }
            all.push((Key::Voice(v.id), name, s.format_of(Key::Voice(v.id))));
        }
        all
    }

    /// Apps play into our own devices. Without them the mixer falls back to
    /// picking their sound up from a muted spare output.
    pub fn own_devices(&self, driver: &DriverState) -> bool {
        self.cards.on && *driver == DriverState::Ready
    }

    /// Takes over what the window changed since `before`, except where another
    /// part of the app has written meanwhile or owns the setting.
    pub fn merge(&mut self, mut window: Config, before: &Config) {
        window.undo = self.undo.take();
        window.moved = std::mem::take(&mut self.moved);
        window.cards.plugged = std::mem::take(&mut self.cards.plugged);
        window.cards.defaults = self.cards.defaults.take();
        if self.params != before.params {
            window.params = self.params.clone();
        }
        // Files arrive in their own time, and none may get lost.
        if self.sounds != before.sounds {
            window.sounds = self.sounds.clone();
        }
        // A phone may have changed something else in the same moment.
        macro_rules! untouched {
            ($($($part:ident).+),+ $(,)?) => {
                $(if window.$($part).+ == before.$($part).+ {
                    window.$($part).+ = self.$($part).+.clone();
                })+
            };
        }
        untouched!(
            devices, guessed, running, rules, catch_all, presets, hotkeys, show_volume, popup, check_updates, close_to_tray, minimize_to_tray,
            start_minimized, cards.on, cards.mic, cards.take_defaults, cards.chosen, cards.format, cards.formats, logging, lost_keys, looks, dashboard, keep_voice,
        );
        *self = window;
    }

    /// What a shortcut is called.
    pub fn label(&self, action: Action) -> String {
        match action {
            Action::Play(id) => format!("Sound: {}", self.sounds.sound(id).map_or("removed", |s| &s.name)),
            _ => action.label(&self.params),
        }
    }

    /// Lets go of the shortcuts of sounds and voices that are gone.
    pub fn tidy_keys(&mut self) {
        let (sounds, params) = (&self.sounds, &self.params);
        self.hotkeys.retain(|(a, _)| match a {
            Action::Play(id) => sounds.sound(*id).is_some(),
            Action::Wear(id) | Action::WearHeld(id) => params.disguise(*id).is_some(),
            _ => true,
        });
    }

    /// As they are written to a file.
    pub(crate) fn stow_keys(&mut self) {
        self.more_hotkeys = self.hotkeys.extract_if(.., |h| h.0.new_in_0_10()).collect();
    }

    pub fn hotkey(&self, action: Action) -> Option<Hotkey> {
        self.hotkeys.iter().find(|h| h.0 == action).map(|h| h.1)
    }

    /// Which action already uses these keys.
    pub fn used_by(&self, keys: Hotkey) -> Option<Action> {
        self.hotkeys.iter().find(|h| h.1 == keys).map(|h| h.0)
    }

    /// Binds keys to an action, taking them away from any other.
    pub fn bind(&mut self, action: Action, keys: Option<Hotkey>) {
        self.hotkeys.retain(|(a, h)| *a != action && Some(*h) != keys);
        self.hotkeys.extend(keys.map(|k| (action, k)));
        self.lost_keys.retain(|a| *a != action);
    }

    /// Reads a settings file of any version. True if it had to be converted.
    pub fn read(text: &str) -> Result<(Self, bool), serde_json::Error> {
        let mut v: Value = serde_json::from_str(text)?;
        let old = v.get("format").is_none();
        if old {
            from_0_1(&mut v);
        }
        let mut c: Self = serde_json::from_value(v)?;
        // A typing key on its own would be useless for typing.
        let (good, bad): (Vec<_>, Vec<_>) = c.hotkeys.into_iter().partition(|h| h.1.allowed());
        c.hotkeys = good;
        for (a, k) in std::mem::take(&mut c.more_hotkeys) {
            if k.allowed() && c.used_by(k).is_none() {
                c.hotkeys.push((a, k));
            }
        }
        c.params.tidy();
        c.sounds.tidy();
        c.tidy_keys();
        c.cards.format = c.cards.format.valid(false);
        c.cards.formats.iter_mut().for_each(|(key, f)| *f = f.valid(key.records()));
        c.lost_keys.extend(bad.into_iter().map(|h| h.0));
        Ok((c, old))
    }

    /// As it should be right after the app starts.
    fn fresh(mut self) -> Self {
        if !self.keep_voice {
            self.params.mics_mut().for_each(|m| m.worn.on = false);
        }
        self
    }

    /// Why the mixer can't start with these devices, if it can't. `own` says
    /// whether apps play into our own devices, which makes a spare output
    /// unnecessary.
    pub fn device_problem(&self, own: bool) -> Option<&'static str> {
        let d = &self.devices;
        let id = |r: &Option<DeviceRef>| r.as_ref().map(|r| r.id.clone());
        let (out, spare) = (id(&d.output), if own { None } else { id(&d.spare) });
        if out.is_none() {
            return Some("Choose the headphones or speakers you listen on.");
        }
        if spare.is_none() && !own {
            return Some("Choose a spare output. Any output you don't listen on will do.");
        }
        if out == spare {
            return Some("The spare output has to be different from the one you listen on.");
        }
        for (other, msg) in [
            (id(&d.mic_out), "The mic can't be sent to your headphones or the spare output."),
            (id(&d.stream_out), "The stream mix can't be sent to your headphones or the spare output."),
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

/// 0.1.0 had four fixed channels, numbered 0 to 3. They keep those numbers as
/// ids, so app rules and the catch-all carry over as they are.
fn from_0_1(v: &mut Value) {
    v["format"] = FORMAT.into();
    if let Some(Value::Array(strips)) = v.get_mut("params").and_then(|p| p.as_object_mut()?.remove("strips")) {
        let mut list = Params::default().channels.iter().map(|c| serde_json::json!(c)).collect::<Vec<_>>();
        for (channel, strip) in list.iter_mut().zip(strips) {
            channel["strip"] = strip;
        }
        v["params"]["channels"] = list.into();
    }
    if let Some(Value::Object(keys)) = v.get("hotkeys") {
        let list: Vec<Value> = keys.iter().filter_map(|(name, keys)| {
            let action = match name.as_str() {
                "MuteMic" => Action::Mute(Target::Mic),
                "MuteAll" => Action::Mute(Target::Master),
                "MuteChat" => Action::Mute(Target::Channel(CHAT)),
                "VolumeUp" => Action::Up(Target::Master),
                "VolumeDown" => Action::Down(Target::Master),
                "MixToGame" => Action::MixLeft,
                "MixToChat" => Action::MixRight,
                _ => return None,
            };
            Some(serde_json::json!([action, keys]))
        }).collect();
        v["hotkeys"] = list.into();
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
    if d.mic.is_none() {
        d.mic = inputs.iter().find(|i| !is_virtual(&i.name)).cloned();
    }
    if d.spare.is_none() {
        // "Speakers (AE-5)" and "Microphone (AE-5)" are the same piece of hardware.
        let hardware = |n: &str| n.split_once('(').map(|(_, h)| h.to_string());
        let mic = d.mic.as_ref().and_then(|m| hardware(&m.name));
        let on_mic = |o: &&DeviceRef| mic.is_some() && hardware(&o.name) == mic;
        let free = |o: &&DeviceRef| Some(*o) != d.output.as_ref();
        d.spare = outputs
            .iter()
            .filter(free)
            .find(|o| screen(&o.name) && !is_virtual(&o.name))
            .or_else(|| outputs.iter().filter(free).find(|o| !is_virtual(&o.name) && !on_mic(o)))
            .or_else(|| outputs.iter().filter(free).find(|o| !is_virtual(&o.name)))
            .cloned();
    }
}

/// An app's icon: square, premultiplied RGBA.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppIcon {
    pub size: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppInfo {
    pub exe: String,
    pub channel: Option<ChannelId>,
    pub playing: bool,
    /// Set when the app ignores Windows' per-app output.
    pub stuck: bool,
}

/// An app that has a microphone open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicApp {
    pub exe: String,
    /// Recording right now.
    pub active: bool,
    /// Straight from the mic, so without any of our processing.
    pub direct: bool,
    /// The added mic it uses, or none for SiR Mic and the mic itself.
    pub voice: Option<ChannelId>,
}

/// What the audio side reports back to the window.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub outputs: Vec<DeviceRef>,
    pub inputs: Vec<DeviceRef>,
    pub apps: Vec<AppInfo>,
    pub mic_apps: Vec<MicApp>,
    pub live: bool,
    pub error: Option<String>,
    pub other_mixer: bool,
    pub default_output: Option<String>,
    /// By exe name. `None` once it is known that there is no icon.
    pub icons: Arc<HashMap<String, Option<Arc<AppIcon>>>>,
    /// Shortcuts Windows refused, because another program has them.
    pub refused: Vec<Action>,
    /// Windows doesn't let us listen for single keys, so none of those work.
    pub deaf: bool,
    pub driver: DriverState,
    pub cards: BTreeMap<Key, CardState>,
    /// While our devices are on their way: how many Windows has ready, of how many.
    pub progress: Option<(usize, usize)>,
    /// The Windows device ids of those that are there.
    pub card_ids: BTreeMap<Key, String>,
    pub default_input: Option<String>,
    /// Added mics whose own output is shut, with the app that would hear itself.
    pub loops: BTreeMap<ChannelId, String>,
    /// Apps that play into an added mic's own output.
    pub voice_players: BTreeMap<ChannelId, BTreeSet<String>>,
    /// What Windows really uses for each of our devices.
    pub formats: BTreeMap<Key, Format>,
    /// The user has made something else the default in Windows meanwhile.
    pub defaults_left: bool,
    /// Keys pressed while a shortcut is being chosen, if Windows tells us
    /// directly. That way the number pad can be told from the other digits.
    pub pressed: Option<Hotkey>,
    pub hears_keys: bool,
    /// For the dashboard: connected screens as id and name, and whether the app
    /// starts with Windows.
    pub screens: Vec<(String, String)>,
    pub autostart: bool,
}

/// What the dashboard wants from Windows. Done by the thread that has the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Autostart(bool),
    ShowPopup,
}

struct Inner {
    config: Config,
    dirty: Option<Instant>,
}

pub struct State {
    inner: Mutex<Inner>,
    pub shared: Arc<Shared>,
    pub status: Mutex<Status>,
    /// Set while the window waits for new shortcut keys, so that pressing an
    /// existing shortcut doesn't trigger it.
    pub choosing_keys: AtomicBool,
    /// Counts changes, so that others can tell that there was one.
    pub edits: AtomicU32,
    /// Asks for the Windows defaults to be taken again.
    pub retake: AtomicBool,
    pub asks: Mutex<Vec<Ask>>,
    /// What the window should tell the user, and whether it is good news.
    pub said: Mutex<Vec<(bool, String)>>,
    pub remote: crate::remote::Remote,
    pub updates: crate::update::Updates,
    pub sounds: crate::sounds::Store,
    /// Exporting and importing all settings.
    pub moving: crate::backup::Desk,
    path: Option<PathBuf>,
    /// Held while writing the file.
    writing: Mutex<()>,
}

impl Status {
    /// Why a shortcut that is set does nothing.
    pub fn no_use(&self, action: Action, keys: Hotkey) -> Option<&'static str> {
        if self.refused.contains(&action) {
            Some("Another program already uses these keys, so Windows won't let SiR Audio have them. Choose others, or close that program.")
        } else if self.deaf && keys.shared() {
            Some("Windows doesn't let SiR Audio listen for single keys right now. It keeps trying; until then, keys with Ctrl or Alt work.")
        } else {
            None
        }
    }
}

impl State {
    pub fn new(config: Config, path: Option<PathBuf>) -> Arc<Self> {
        let shared = Shared::new(config.params.clone());
        shared.duck.store(config.sounds.duck_gain().to_bits(), Relaxed);
        Arc::new(Self {
            shared,
            inner: Mutex::new(Inner { config, dirty: None }),
            status: Mutex::default(),
            choosing_keys: AtomicBool::new(false),
            edits: AtomicU32::new(0),
            retake: AtomicBool::new(false),
            asks: Mutex::default(),
            said: Mutex::default(),
            remote: crate::remote::Remote::new(path.as_ref().map(|p| p.with_file_name("dashboard.json"))),
            updates: Default::default(),
            sounds: crate::sounds::Store::new(path.as_ref().map(|p| p.with_file_name("sounds"))),
            moving: Default::default(),
            path,
            writing: Mutex::new(()),
        })
    }

    pub fn tell(&self, good: bool, text: impl Into<String>) {
        self.said.lock().unwrap().push((good, text.into()));
    }

    /// Adds a voice from a file that someone saved.
    pub fn import_voice(&self, path: &std::path::Path) {
        use std::io::Read;
        let mut text = String::new();
        // Never more than a voice can be, whatever the file is.
        let read = std::fs::File::open(path).and_then(|f| f.take(20_001).read_to_string(&mut text));
        match read.ok().and_then(|_| crate::disguises::import(&text)) {
            Some(d) => {
                let name = d.name.clone();
                let ok = self.edit(|c| c.params.add_disguise(d)).is_some();
                self.tell(ok, if ok { format!("Added the voice {name}.") } else { "There is no room for another voice.".into() });
            }
            None => self.tell(false, "That file isn't a SiR Audio voice."),
        }
    }

    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("XDG_CONFIG_HOME"))?;
        Some(PathBuf::from(base).join("SiR Audio").join("config.json"))
    }

    /// Where the settings are.
    pub fn folder(&self) -> Option<&std::path::Path> {
        self.path.as_ref()?.parent()
    }

    pub fn log_folder(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.parent()?.join("logs"))
    }

    pub fn load() -> Arc<Self> {
        let path = Self::default_path();
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let config = match text.as_deref().map(Config::read) {
            Some(Ok((c, converted))) => {
                if let (true, Some(p)) = (converted, &path) {
                    let copy = p.with_file_name("config-before-0.2.json");
                    if !copy.exists() {
                        let _ = std::fs::copy(p, copy);
                    }
                }
                c
            }
            Some(Err(e)) => {
                eprintln!("Settings couldn't be read: {e}");
                // Keep a damaged file instead of overwriting it.
                if let Some(p) = &path {
                    let _ = std::fs::rename(p, p.with_extension("broken.json"));
                }
                Config::default()
            }
            None => Config::default(),
        };
        let state = Self::new(config.fresh(), path);
        if state.peek(|c| !c.sounds.gone.is_empty()) {
            let keep = crate::backup::needed(&state);
            state.edit(|c| state.sounds.clean_up(&mut c.sounds, &keep));
        }
        state
    }

    pub fn get(&self) -> Config {
        self.inner.lock().unwrap().config.clone()
    }

    pub fn peek<R>(&self, f: impl FnOnce(&Config) -> R) -> R {
        f(&self.inner.lock().unwrap().config)
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut Config) -> R) -> R {
        let mut g = self.inner.lock().unwrap();
        let (before, sounds) = (g.config.params.clone(), g.config.sounds.clone());
        let r = f(&mut g.config);
        let changed = g.config.params != before;
        if changed {
            self.shared.set_params(&g.config.params);
        }
        if changed || g.config.sounds != sounds {
            self.adjust_sounds(&g.config.sounds, &g.config.params);
        }
        g.dirty.get_or_insert_with(Instant::now);
        self.edits.fetch_add(1, Relaxed);
        r
    }

    /// Writes to disk if something changed at least a second ago (or now, if forced).
    /// False if that didn't work.
    pub fn save(&self, now: bool) -> bool {
        let _turn = self.writing.lock().unwrap();
        let mut config = {
            let mut g = self.inner.lock().unwrap();
            match g.dirty {
                Some(t) if now || t.elapsed() > Duration::from_secs(1) => g.dirty = None,
                _ => return true,
            }
            g.config.clone()
        };
        let Some(path) = &self.path else { return true };
        config.stow_keys();
        let Ok(text) = serde_json::to_string_pretty(&config) else { return false };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(tmp, path)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str) -> DeviceRef {
        DeviceRef { id: name.into(), name: name.into() }
    }

    #[test]
    fn a_settings_file_with_new_shortcuts_can_be_read_by_0_9_2() {
        let folder = std::env::temp_dir().join(format!("sir-keys-{}", std::process::id()));
        let path = folder.join("config.json");
        let mut c = Config::default();
        let k = |key| Hotkey { ctrl: true, alt: false, shift: false, key };
        c.bind(Action::Up(Target::Master), Some(k(65)));
        c.bind(Action::StopSounds, Some(k(66)));
        c.bind(Action::Wear(7), Some(k(67)));
        c.bind(Action::WearHeld(3), Some(k(68)));
        c.params.mic.worn = crate::disguises::Worn { on: true, id: 7 };
        let state = State::new(c.clone(), Some(path.clone()));
        state.edit(|_| {});
        state.save(true);
        let text = std::fs::read_to_string(&path).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["hotkeys"].as_array().unwrap().len(), 1);
        let back = Config::read(&text).unwrap().0;
        assert_eq!(back, c);
        // From a version after this one.
        let odd = text.replace("StopSounds", "BrewCoffee");
        assert_eq!(Config::read(&odd).unwrap().0.hotkeys.len(), 3);
        // The voice changer doesn't surprise anyone after a restart.
        assert!(!back.clone().fresh().params.mic.worn.on);
        assert!(Config { keep_voice: true, ..back }.fresh().params.mic.worn.on);
        let _ = std::fs::remove_dir_all(folder);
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
        assert!(Config { devices: d, ..Default::default() }.device_problem(false).is_none());
    }

    #[test]
    fn the_headphone_socket_on_the_mic_is_the_last_choice() {
        let outs = ["Speakers (AE-5)", "Headphones (USB Mic)", "Line out (Realtek)"].map(dev);
        let ins = ["Microphone (USB Mic)"].map(dev);
        let mut d = Devices::default();
        suggest(&mut d, &outs, &ins, Some(&outs[0].id));
        assert_eq!(d.spare.as_ref(), Some(&outs[2]));
        let mut d = Devices::default();
        suggest(&mut d, &outs[..2], &ins, Some(&outs[0].id));
        assert_eq!(d.spare.as_ref(), Some(&outs[1]));
    }

    #[test]
    fn one_device_is_never_used_for_two_jobs() {
        let mut d = Devices::default();
        suggest(&mut d, &[dev("Speakers")], &[], Some("Speakers"));
        assert!(d.spare.is_none());
        let mut c = Config { devices: d, ..Default::default() };
        assert!(c.device_problem(false).is_some());
        assert!(c.device_problem(true).is_none(), "no spare output is needed with our own devices");
        c.devices.spare = c.devices.output.clone();
        assert!(c.device_problem(false).is_some());
        assert!(c.device_problem(true).is_none());
    }

    /// Up to 1.0.4 the stream mix had a switch of its own, that is gone now.
    #[test]
    fn a_stream_device_that_was_off_comes_back() {
        let old = r#"{"cards":{"on":true,"mic":false,"stream":false,"take_defaults":false}}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        let names: Vec<_> = c.wanted_cards().into_iter().map(|w| w.1).collect();
        assert!(names.contains(&"SiR Stream".into()) && !names.contains(&"SiR Mic".into()), "{names:?}");
        assert!(!c.cards.take_defaults);
    }

    #[test]
    fn every_channel_gets_a_sound_device() {
        let mut c = Config::default();
        let names = |c: &Config| c.wanted_cards().into_iter().map(|w| w.1).collect::<Vec<_>>();
        assert_eq!(names(&c), ["SiR Game", "SiR Chat", "SiR Media", "SiR Aux", "SiR Mic", "SiR Stream"]);
        c.params.channel_mut(CHAT).unwrap().name = "Friends ".into();
        let id = c.params.add_channel().unwrap();
        c.params.channel_mut(id).unwrap().name = "Radio".into();
        assert_eq!(names(&c), ["SiR Game", "SiR Friends", "SiR Media", "SiR Aux", "SiR Radio", "SiR Mic", "SiR Stream"]);
        c.cards.on = false;
        assert!(c.wanted_cards().is_empty());
    }

    #[test]
    fn single_typing_keys_are_let_go_on_upgrade_and_the_rest_stays() {
        let key = |key| Hotkey { ctrl: false, alt: false, shift: false, key };
        let mut c = Config::default();
        let all = [
            (Action::Mute(Target::Mic), key(0x4D)),
            (Action::MixLeft, Hotkey { shift: true, ..key(0x25) }),
            (Action::Up(Target::Master), key(0x6B)),
            (Action::Down(Target::Master), key(0x77)),
            (Action::MixRight, Hotkey { ctrl: true, ..key(0x27) }),
        ];
        c.hotkeys = all.to_vec();
        let (mut back, _) = Config::read(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.hotkeys, all[2..]);
        assert_eq!(back.lost_keys, [Action::Mute(Target::Mic), Action::MixLeft]);
        // Only the last one is claimed from Windows; the others are shared.
        assert_eq!(back.hotkeys.iter().map(|h| h.1.shared()).collect::<Vec<_>>(), [true, true, false]);
        back.bind(Action::MixLeft, Some(KEYS));
        assert_eq!(back.lost_keys, [Action::Mute(Target::Mic)]);
        assert!(Config::default().hotkeys.is_empty(), "no shortcut is set by default");
    }

    #[test]
    fn a_device_in_another_usb_port_is_found_again() {
        let dev = |id: &str, name: &str| DeviceRef { id: id.into(), name: name.into() };
        let start = Devices {
            output: Some(dev("a", "Speakers (Card)")),
            spare: Some(dev("old", "Speakers (2- USB Mic)")),
            mic: Some(dev("old mic", "Microphone (USB Mic)")),
            ..Default::default()
        };
        let mut d = start.clone();
        let mut other = dev("old mic", "Microphone (USB Mic)");
        assert!(d.relink(&[dev("a", "Speakers (Card)"), dev("new", "Speakers (USB Mic)")], &[dev("m", "Microphone (3- USB Mic)")], vec![&mut other]));
        assert_eq!(other.id, "m", "an added mic that uses it too");
        assert_eq!((d.output.unwrap().id, d.spare.unwrap().id, d.mic.unwrap().id), ("a".into(), "new".into(), "m".into()));
        // Two that fit, something else, or nothing: left alone.
        for outs in [vec![dev("x", "Speakers (USB Mic)"), dev("y", "Speakers (3- USB Mic)")], vec![dev("x", "Headphones (USB Mic)")], vec![]] {
            let mut d = start.clone();
            assert!(!d.relink(&outs, &[], vec![]));
            assert_eq!(d, start);
        }
        // Never the one already in use for something else.
        let mut d = Devices { output: Some(dev("x", "Speakers (USB Mic)")), spare: Some(dev("gone", "Speakers (2- USB Mic)")), ..Default::default() };
        assert!(!d.relink(&[dev("x", "Speakers (USB Mic)")], &[], vec![]));
        assert_eq!(plain_name("Speakers (7.1 Headset)"), "Speakers (7.1 Headset)");
    }

    #[test]
    fn the_window_never_overwrites_what_others_wrote() {
        let before = Config::default();
        let mut live = before.clone();
        live.cards.plugged.push(Plugged { port: 1, tcp: 2, bus: "1-1".into() });
        live.cards.defaults = Some([Some("phones".into()), None, None, None]);
        live.undo = Some(Undo::default());
        live.devices.spare = Some(DeviceRef { id: "new".into(), name: "found again".into() });
        let mut want = live.clone();
        let mut window = before.clone();
        window.show_volume = false;
        want.show_volume = false;
        live.merge(window, &before);
        assert!(live == want);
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

    const KEYS: Hotkey = Hotkey { ctrl: true, alt: false, shift: true, key: 77 };

    #[test]
    fn settings_survive_saving() {
        let mut c = Config::default();
        c.params.channels[1].strip.eq.bands[3].gain = -4.5;
        c.params.add_channel();
        c.bind(Action::Mute(Target::Mic), Some(KEYS));
        c.bind(Action::Up(Target::Channel(4)), Some(Hotkey { key: 78, ..KEYS }));
        c.rules.insert("a.exe".into(), None);
        c.moved.insert(r"C:\a.exe".into(), [None, Some("{0.0.0.00000000}.{x}".into()), None]);
        let (back, converted) = Config::read(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        assert!(!converted);
    }

    /// Equal, apart from how a number was written down.
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(a), Value::Number(b)) => a.as_f64().unwrap() as f32 == b.as_f64().unwrap() as f32,
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
            (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w))),
            _ => a == b,
        }
    }

    /// Everything from the old file is there; newer settings may be too.
    fn keeps(new: &Value, old: &Value) -> bool {
        match (new, old) {
            (Value::Object(new), Value::Object(old)) => old.iter().all(|(k, v)| new.get(k).is_some_and(|n| keeps(n, v))),
            (Value::Array(new), Value::Array(old)) => new.len() == old.len() && new.iter().zip(old).all(|(n, o)| keeps(n, o)),
            _ => same(new, old),
        }
    }

    /// A file as 0.1.0 wrote it, with something changed in every part.
    #[test]
    fn settings_from_0_1_0_lose_nothing() {
        let text = include_str!("../tests/config-0.1.0.json");
        let old: Value = serde_json::from_str(text).unwrap();
        let (c, converted) = Config::read(text).unwrap();
        assert!(converted);
        let new = serde_json::to_value(&c).unwrap();
        for (i, strip) in old["params"]["strips"].as_array().unwrap().iter().enumerate() {
            assert!(keeps(&new["params"]["channels"][i]["strip"], strip), "channel {i}");
            assert_eq!(new["params"]["channels"][i]["id"], i);
        }
        for key in ["master", "stream_master", "streamer_mode", "chatmix"] {
            assert!(same(&new["params"][key], &old["params"][key]), "{key}");
        }
        for (key, value) in old["params"]["mic"].as_object().unwrap() {
            assert!(keeps(&new["params"]["mic"][key], value), "mic {key}");
        }
        for key in ["devices", "running", "rules", "catch_all", "presets", "close_to_tray", "undo", "moved"] {
            assert!(keeps(&new[key], &old[key]), "{key}");
        }
        // The setting for the whine filter, now gone, is no problem either.
        let mut later = new.clone();
        later["params"]["mic"]["dewhine"] = true.into();
        assert!(Config::read(&later.to_string()).unwrap().0 == c);
        assert_eq!(c.hotkeys.len(), 7);
        assert_eq!(c.hotkey(Action::Mute(Target::Mic)), Some(KEYS));
        assert_eq!(c.hotkey(Action::MixRight).unwrap().key, 0x27);
        assert_eq!(c.channel_for("spotify.exe"), Some(AUX));
    }

    /// All that was in a file, but the switch of the stream device, gone since 1.0.5.
    fn all_but_the_stream_switch(text: &str) -> Value {
        let mut old: Value = serde_json::from_str(text).unwrap();
        assert!(old["cards"].as_object_mut().unwrap().remove("stream").is_some());
        old
    }

    /// A file as 0.8.0 wrote it: all of it stays, and what is new is off.
    #[test]
    fn settings_from_0_8_0_lose_nothing() {
        let text = include_str!("../tests/config-0.8.0.json");
        let old = all_but_the_stream_switch(text);
        let (c, converted) = Config::read(text).unwrap();
        assert!(!converted);
        assert!(keeps(&serde_json::to_value(&c).unwrap(), &old));
        assert!(c.params.voices.is_empty() && c.cards.format == Format::default() && c.cards.formats.is_empty());
        let eqs: Vec<_> = c.params.channels.iter().map(|ch| &ch.strip.eq).chain([&c.params.mic.eq]).collect();
        assert!(eqs.iter().all(|e| !e.advanced && !e.room && e.wide.is_none()));
        assert!(c.presets.iter().all(|p| !p.eq.advanced));
        // Windows sees the same devices, in the same quality.
        let wanted = c.wanted_cards();
        assert_eq!(wanted.len(), 8);
        assert!(wanted.iter().all(|w| w.2 == Format::default() && matches!(w.0, Key::Channel(_) | Key::Mic | Key::Stream)));
        // And back into a file and out of it again.
        assert_eq!(Config::read(&serde_json::to_string(&c).unwrap()).unwrap().0, c);
    }

    /// The three on the number pad are how people set them; a file from 0.9.0.
    #[test]
    fn settings_from_0_9_0_lose_nothing() {
        let text = include_str!("../tests/config-0.9.0.json");
        let old = all_but_the_stream_switch(text);
        let (c, converted) = Config::read(text).unwrap();
        assert!(!converted && keeps(&serde_json::to_value(&c).unwrap(), &old));
        let key = |key| Hotkey { ctrl: false, alt: false, shift: false, key };
        let media = Target::Channel(2);
        assert_eq!(c.hotkeys[..3], [(Action::Mute(media), key(0x6A)), (Action::Up(media), key(0x6B)), (Action::Down(media), key(0x6D))]);
        assert!(c.hotkeys[..3].iter().all(|h| h.1.shared()) && c.params.channel(2).is_some() && c.lost_keys.is_empty());
        assert!(matches!(c.hotkeys[3].0, Action::Mute(Target::Voice(id)) if c.params.voice(id).is_some()));
    }

    /// Nothing plays and nobody sounds different until they ask for it.
    #[test]
    fn settings_from_0_9_2_lose_nothing() {
        let text = include_str!("../tests/config-0.9.2.json");
        let old = all_but_the_stream_switch(text);
        let (c, converted) = Config::read(text).unwrap();
        assert!(!converted && keeps(&serde_json::to_value(&c).unwrap(), &old));
        assert!(c.params.voices.len() == 2 && c.hotkeys.len() == old["hotkeys"].as_array().unwrap().len());
        assert!(c.sounds.sounds().next().is_none() && c.params.disguises.is_empty() && !c.keep_voice);
        assert!(!c.params.mic.worn.on && c.params.voices.iter().all(|v| !v.mic.worn.on));
    }

    #[test]
    fn a_shortcut_that_does_nothing_says_so() {
        let (alone, held) = (Hotkey { ctrl: false, alt: false, shift: false, key: 0x6B }, KEYS);
        let (a, b) = (Action::Up(Target::Master), Action::Mute(Target::Mic));
        let mut s = Status::default();
        assert!(s.no_use(a, alone).is_none() && s.no_use(b, held).is_none());
        s.deaf = true;
        assert!(s.no_use(a, alone).unwrap().contains("listen") && s.no_use(b, held).is_none());
        s.refused = vec![b];
        assert!(s.no_use(b, held).unwrap().contains("Another program"));
    }

    #[test]
    fn a_mic_brings_its_devices_and_takes_everything_along() {
        let mut c = Config::default();
        let usual = c.wanted_cards();
        let id = c.params.add_voice("Voice", Source::Own).unwrap();
        c.cards.set_format(Key::Voice(id), Some(Format { bits: 16, rate: 16_000 }));
        c.bind(Action::Mute(Target::Voice(id)), Some(KEYS));
        let all = c.wanted_cards();
        assert_eq!(all[..usual.len()], usual[..]);
        assert_eq!(all[usual.len()..], [(Key::Return(id), "To SiR Voice".into(), Format::default()), (Key::Voice(id), "SiR Voice".into(), Format { bits: 16, rate: 16_000 })]);
        // Named like a channel, it still can be told apart.
        c.params.voice_mut(id).unwrap().name = "game".into();
        assert_eq!(c.wanted_cards().last().unwrap().1, "SiR game 2");
        let (back, _) = Config::read(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        c.remove_voice(id);
        assert_eq!(c.wanted_cards(), usual);
        // Only the number stays taken, so that nothing old is mistaken for new.
        c.params.next_id = Config::default().params.next_id;
        assert_eq!(c, Config::default());
    }

    #[test]
    fn removing_a_channel_leaves_nothing_pointing_at_it() {
        let mut c = Config::default();
        let id = c.params.add_channel().unwrap();
        c.rules.insert("a.exe".into(), Some(id));
        c.bind(Action::Up(Target::Channel(id)), Some(KEYS));
        assert_eq!(c.channel_for("a.exe"), Some(id));
        c.remove_channel(id);
        assert_eq!(c.channel_for("a.exe"), Some(GAME));
        assert!(c.hotkeys.is_empty());
        // The id is never handed out again.
        assert_ne!(c.params.add_channel(), Some(id));
        c.remove_channel(GAME);
        assert_eq!(c.channel_for("a.exe"), Some(CHAT));
        for channel in c.params.channels.clone() {
            c.remove_channel(channel.id);
        }
        assert_eq!(c.channel_for("discord.exe"), None);
    }

    #[test]
    fn shortcuts_follow_a_channel_and_never_share_keys() {
        let mut c = Config::default();
        c.bind(Action::Down(Target::Channel(CHAT)), Some(KEYS));
        c.params.move_channel(CHAT, 3);
        c.params.channel_mut(CHAT).unwrap().name = "Friends".into();
        c.hotkeys[0].0.apply(&mut c.params);
        assert_eq!(c.params.channel(CHAT).unwrap().strip.monitor.level, 0.95);
        assert_eq!(c.hotkeys[0].0.label(&c.params), "Friends, volume down");
        assert_eq!(c.used_by(KEYS), Some(Action::Down(Target::Channel(CHAT))));
        c.bind(Action::Mute(Target::Master), Some(KEYS));
        assert_eq!(c.hotkeys, vec![(Action::Mute(Target::Master), KEYS)]);
    }

    #[test]
    fn copies_keep_their_settings_and_get_their_own_name() {
        let mut p = Params::default();
        p.channels[0].strip.boost_db = 6.0;
        let id = p.duplicate(GAME).unwrap();
        assert_eq!((p.channels[1].id, p.channels[1].name.as_str()), (id, "Game 2"));
        assert_eq!(p.channels[1].strip, p.channels[0].strip);
    }
}

//! What the page and the mixer say to each other. The page can only ask for what
//! is listed in `Command`.
use super::catalog::{self, APP, STRIP, VOICE};
use super::{Saved, MAX_SAVED};
use crate::cards::{CardState, Format, Key};
use crate::config::{Action, Ask, Config, DeviceRef, DriverState, Spot, State, Status, Target};
use crate::dsp::eq::Curve;
use crate::disguises::{self, Disguise, DisguiseId, Fx, Worn};
use crate::engine::{MASTER_METER, MIC_METER, STREAM_METER, VOICE_METER};
use crate::looks::*;
use crate::params::*;
use crate::presets::{built_in, Kind, Preset};
use crate::sounds::{self, Play, Shelf, SoundId};
use crate::ui::{icons, theme, voices};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A fader, as the page names it: `master`, `mic`, `c3` for a channel or `v4` for
/// an added mic, with `s:` in front for the stream mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    target: Target,
    stream: bool,
}

fn number(name: &str, kind: char) -> Option<ChannelId> {
    name.strip_prefix(kind)?.parse().ok()
}

impl<'de> Deserialize<'de> for Place {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let (stream, name) = s.strip_prefix("s:").map_or((false, s.as_str()), |n| (true, n));
        let target = match name {
            "master" => Some(Target::Master),
            "mic" => Some(Target::Mic),
            _ => number(name, 'c').map(Target::Channel).or_else(|| number(name, 'v').map(Target::Voice)),
        };
        Ok(Self { target: target.ok_or_else(|| serde::de::Error::custom("no such fader"))?, stream })
    }
}

impl Place {
    fn fader(self, p: &mut Params) -> Option<&mut Fader> {
        if !self.stream {
            return self.target.fader(p);
        }
        match self.target {
            Target::Master => Some(&mut p.stream_master),
            Target::Mic => Some(&mut p.mic.stream),
            Target::Channel(id) => p.channel_mut(id).map(|c| &mut c.strip.stream),
            Target::Voice(id) => p.voice_mut(id).map(|v| &mut v.mic.stream),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Denoise,
    Gate,
    Compressor,
    Smart,
    Spatial,
    Background,
    Impact,
    Sidetone,
}

/// Where a setting lives: the app itself, or a channel or a mic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Home {
    App,
    Mic,
    Channel(ChannelId),
    Voice(ChannelId),
}

impl<'de> Deserialize<'de> for Home {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "app" => Some(Self::App),
            "mic" => Some(Self::Mic),
            _ => number(&s, 'c').map(Self::Channel).or_else(|| number(&s, 'v').map(Self::Voice)),
        }
        .ok_or_else(|| serde::de::Error::custom("no such place"))
    }
}

/// One of the strips in the mixer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mixed(Target);

impl<'de> Deserialize<'de> for Mixed {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "master" => Some(Target::Master),
            "mic" => Some(Target::Mic),
            _ => number(&s, 'c').map(Target::Channel).or_else(|| number(&s, 'v').map(Target::Voice)),
        }
        .map(Self)
        .ok_or_else(|| serde::de::Error::custom("no such strip"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Output,
    Mic,
    MicOut,
    StreamOut,
    Spare,
}

/// A button that can last for as long as it is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Sound,
    /// A voice on SiR Mic, only while held.
    Voice,
}

impl Button {
    pub fn action(self, id: u32) -> Action {
        match self {
            Self::Sound => Action::Play(id),
            Self::Voice => Action::WearHeld(id),
        }
    }
}

/// Everything a paired device can do on its line. No programs, and the only files
/// are sounds, which come in a way of their own (`/sound`). Pairing, the
/// dashboard itself, the firewall, updates, shortcuts and the driver can only
/// be changed on the PC.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    Level { id: Place, v: f32 },
    Mute { id: Place, v: bool },
    Mix { v: f32 },
    Run { v: bool },
    Fx { id: Place, k: Effect, v: bool },
    /// Without `id`, for SiR Mic.
    Noise { v: String, id: Option<Home> },
    Preset { id: Place, kind: Kind, mine: bool, v: String },
    /// One setting from the table in `catalog`.
    Set { id: Home, k: String, v: Value },
    /// A card back to the standard, or `all` of a channel's or the mic's sound.
    Reset { id: Home, k: String },
    Band { id: Home, n: usize, on: bool, kind: BandKind, freq: f32, gain: f32, q: f32 },
    /// The gains of several bands at once, as drawn with a finger.
    Gains { id: Home, v: Vec<(usize, f32)> },
    /// These bands back to 0 dB, at their own frequency and width.
    Flat { id: Home, v: Vec<usize> },
    /// The equalizer with 32 bands instead of the usual.
    Mode { id: Home, v: bool },
    /// The 32 bands once more from the ten.
    Widen { id: Home },
    /// One more mic, made from this source.
    Addmic { from: String, changer: bool },
    /// Adds a source to a mic, or takes it away.
    Feed { id: Home, from: String, v: bool },
    Feedlevel { id: Home, from: String, v: f32 },
    Feedmute { id: Home, from: String, v: bool },
    /// Whether a mic's page says how to set up a voice changer.
    Guide { id: Home, v: bool },
    /// Bit depth and sample rate of one of our devices, or of all others. Without
    /// a value, a device goes along with those.
    Quality { k: Option<String>, v: Option<(u8, u32)> },
    Save { id: Home, v: String },
    Forget { mic: bool, v: String },
    Add {},
    Copy { id: Home },
    /// To a place among everything in the mixer.
    Move { id: Mixed, to: usize },
    Remove { id: Home },
    Name { id: Home, v: String },
    /// Without a value, the mic and Master wear the theme's again.
    Icon { id: Place, v: Option<String> },
    Color { id: Place, v: Option<[u8; 3]> },
    Side { id: Home, v: i8 },
    /// Where an app plays. `null` is outside the mixer.
    App { exe: String, v: Option<Home> },
    /// The same for apps nobody chose anything for.
    Rest { v: Option<Home> },
    Unlearn {},
    Device { k: Slot, v: Option<String> },
    Retake {},
    Accent { v: Option<[u8; 3]> },
    Spot { x: u8, y: u8 },
    Screen { v: Option<String> },
    Show {},
    Autostart { v: bool },
    /// A sound's button, or a voice that is held.
    Press { k: Button, id: u32 },
    /// It is still held. Without this it ends by itself.
    Keep { k: Button, id: u32 },
    Let { k: Button, id: u32 },
    /// Stops all sounds.
    Hush {},
    /// What a mic wears.
    Worn { id: Home, v: DisguiseId, on: bool },
    /// One thing about a sound.
    Sound { id: SoundId, k: String, v: Value },
    Shift { id: SoundId, board: u32, to: usize },
    Twin { id: SoundId },
    Drop { id: SoundId },
    /// A new board, or a new name for one.
    Board { id: Option<u32>, v: String },
    Boardmove { id: u32, to: usize },
    Boarddrop { id: u32 },
    /// Where the sounds of a board go: `mic`, `me`, `stream` or an added mic.
    Route { id: u32, k: String, v: bool },
    /// A new voice: a copy of this one, or one from a file.
    Newvoice { from: Option<DisguiseId>, v: Option<Value> },
    /// One thing about a voice of one's own.
    Voice { id: DisguiseId, k: String, v: Value },
    Voicedrop { id: DisguiseId },
    /// Keeps a page as a layout for all devices, or gives one a new name.
    Savelayout { id: Option<u32>, v: String, page: Option<Value> },
    Droplayout { id: u32 },
    /// The device's own pages. Kept, never looked into.
    Layout { v: Value },
}

/// Does what was asked, or else says why not. Without a reason, it was about
/// something that isn't there.
pub fn apply(cmd: Command, state: &State) -> Result<(), &'static str> {
    match cmd {
        Command::Show {} => state.asks.lock().unwrap().push(Ask::ShowPopup),
        Command::Autostart { v } => state.asks.lock().unwrap().push(Ask::Autostart(v)),
        Command::Hush {} => state.stop_sounds(),
        Command::Retake {} => state.retake.store(true, std::sync::atomic::Ordering::Relaxed),
        _ => {
            let status = state.status.lock().unwrap().clone();
            let mut why = "";
            return state.edit(|c| change(cmd, c, &status, &mut why)).ok_or(why);
        }
    }
    Ok(())
}

const PRESETS: usize = 200;
const MOST_CHANNELS: &str = "48 channels is the most there can be.";
const MOST_MICS: &str = "8 added mics is the most there can be.";

/// What the page calls a source of a mic.
fn feed_key(s: &Source) -> String {
    match s {
        Source::Sir => "sir".into(),
        Source::Raw => "raw".into(),
        Source::Own => "own".into(),
        Source::Mic(id) => format!("v{id}"),
        Source::Device(d) => format!("d:{}", d.id),
    }
}

/// Only what is really there can be chosen.
fn source(key: &str, status: &Status) -> Option<Source> {
    Some(match key {
        "sir" => Source::Sir,
        "raw" => Source::Raw,
        "own" => Source::Own,
        _ => match key.strip_prefix("d:") {
            Some(id) => Source::Device(status.inputs.iter().find(|d| d.id == id)?.clone()),
            None => Source::Mic(number(key, 'v')?),
        },
    })
}

fn card_name(key: Key) -> String {
    match key {
        Key::Channel(id) => format!("c{id}"),
        Key::Voice(id) => format!("v{id}"),
        Key::Return(id) => format!("r{id}"),
        Key::Mic => "mic".into(),
        Key::Stream => "stream".into(),
    }
}

fn card_key(s: &str, p: &Params) -> Option<Key> {
    let voice = |k| number(s, k).filter(|id| p.voice(*id).is_some());
    match s {
        "mic" => Some(Key::Mic),
        "stream" => Some(Key::Stream),
        _ => number(s, 'c').filter(|id| p.channel(*id).is_some()).map(Key::Channel).or_else(|| voice('v').map(Key::Voice)).or_else(|| voice('r').map(Key::Return)),
    }
}

fn voice_of(id: Home, p: &mut Params) -> Option<&mut Voice> {
    if let Home::Voice(id) = id { p.voice_mut(id) } else { None }
}

/// A name without anything odd in it.
pub(super) fn tidy(s: &str, most: usize) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).take(most).collect();
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

fn sound(id: Home, p: &mut Params) -> Option<&mut Eq> {
    match id {
        Home::App => None,
        Home::Mic => Some(&mut p.mic.eq),
        Home::Channel(id) => p.channel_mut(id).map(|c| &mut c.strip.eq),
        Home::Voice(id) => p.voice_mut(id).map(|v| &mut v.mic.eq),
    }
}

fn change(cmd: Command, c: &mut Config, status: &Status, why: &mut &'static str) -> Option<()> {
    let own = c.own_devices(&status.driver);
    let there = |p: &Params, id: Option<Home>| match id {
        None => Some(None),
        Some(Home::Channel(id)) => p.channel(id).map(|c| Some(c.id)),
        _ => None,
    };
    let p = &mut c.params;
    match cmd {
        Command::Level { id, v } => id.fader(p)?.level = v.clamp(0.0, 1.0),
        Command::Mute { id, v } => id.fader(p)?.mute = v,
        Command::Mix { v } => p.chatmix = v.clamp(-1.0, 1.0),
        Command::Run { v } => {
            if let Some(problem) = c.device_problem(own).filter(|_| v) {
                *why = problem;
                return None;
            }
            c.running = v;
        }
        Command::Fx { id, k, v } => *effect(p, id.target, k)? = v,
        Command::Noise { v, id } => {
            let new = Denoise::PRESETS.iter().find(|d| d.0 == v)?.1;
            match id {
                None | Some(Home::Mic) => p.mic.denoise = new,
                Some(id) => voice_of(id, p)?.mic.denoise = new,
            }
        }
        Command::Preset { id, kind, mine, v } => {
            let mic = matches!(id.target, Target::Mic | Target::Voice(_));
            if kind.is_mic() != mic {
                return None;
            }
            let list = if mine { c.presets.clone() } else { built_in(kind) };
            let eq = list.into_iter().find(|p| p.kind == kind && p.name == v)?.eq;
            match id.target {
                Target::Mic => p.mic.eq.load(eq),
                Target::Channel(id) => p.channel_mut(id)?.strip.eq.load(eq),
                Target::Voice(id) => p.voice_mut(id)?.mic.eq.load(eq),
                Target::Master => return None,
            }
        }
        Command::Set { id, k, v } => {
            let done = match id {
                Home::App => catalog::set(&APP, c, &k, &v),
                Home::Mic => catalog::set(&VOICE, &mut p.mic, &k, &v),
                Home::Channel(id) => catalog::set(&STRIP, &mut p.channel_mut(id)?.strip, &k, &v),
                Home::Voice(id) => catalog::set(&VOICE, &mut p.voice_mut(id)?.mic, &k, &v),
            };
            if !done {
                return None;
            }
            if matches!(k.as_str(), "eq.bass" | "eq.voice" | "eq.treble") {
                sound(id, &mut c.params)?.preset = "Custom".into();
            }
        }
        Command::Reset { id, k } => match (id, k.as_str()) {
            (Home::App, "looks") => c.looks = Looks::default(),
            (Home::App, "popup") => c.popup = Default::default(),
            (Home::App, k) => return catalog::reset(&APP, c, k).then_some(()),
            (_, "eq") => {
                sound(id, p)?.flatten();
            }
            // Volumes stay: nobody wants a sudden 100%.
            (Home::Mic, "all") => p.mic = Mic { out: p.mic.out, stream: p.mic.stream, gain_db: p.mic.gain_db, ..Default::default() },
            (Home::Channel(id), "all") => {
                let s = &mut p.channel_mut(id)?.strip;
                *s = Strip { monitor: s.monitor, stream: s.stream, ..Default::default() };
            }
            (Home::Voice(id), "all") => {
                let m = &mut p.voice_mut(id)?.mic;
                *m = Mic { out: m.out, stream: m.stream, gain_db: m.gain_db, ..Mic::plain() };
            }
            (Home::Voice(id), k) => return catalog::reset(&VOICE, &mut p.voice_mut(id)?.mic, k).then_some(()),
            (Home::Mic, k) => return catalog::reset(&VOICE, &mut p.mic, k).then_some(()),
            (Home::Channel(id), k) => return catalog::reset(&STRIP, &mut p.channel_mut(id)?.strip, k).then_some(()),
        },
        Command::Band { id, n, on, kind, freq, gain, q } => {
            let eq = sound(id, p)?;
            let within = |v: f32, r: std::ops::RangeInclusive<f32>| v.is_finite().then(|| v.clamp(*r.start(), *r.end()));
            let wide = eq.advanced;
            *eq.active_mut().get_mut(n)? = Band { on, kind, freq: within(freq, if wide { range::WIDE_FREQ } else { range::FREQ })?, gain: within(gain, range::BAND)?, q: within(q, range::WIDTH)? };
            eq.preset = "Custom".into();
        }
        Command::Gains { id, v } => {
            let eq = sound(id, p)?;
            for (n, gain) in v.into_iter().take(WIDE) {
                let b = eq.active_mut().get_mut(n).filter(|_| gain.is_finite())?;
                if b.kind.has_gain() {
                    (b.gain, b.on) = (gain.clamp(*range::BAND.start(), *range::BAND.end()), true);
                }
            }
            (eq.preset, eq.on) = ("Custom".into(), true);
        }
        Command::Flat { id, v } => {
            let eq = sound(id, p)?;
            let usual = if eq.advanced { wide_flat().to_vec() } else { Eq::default().bands.to_vec() };
            for n in v.into_iter().take(WIDE) {
                *eq.active_mut().get_mut(n)? = *usual.get(n)?;
            }
            eq.preset = "Custom".into();
        }
        Command::Mode { id, v } => sound(id, p)?.choose(v),
        Command::Widen { id } => sound(id, p).filter(|e| e.advanced)?.widen_again(),
        Command::Addmic { from, changer } => {
            let from = source(&from, status).filter(|s| !matches!(s, Source::Mic(id) if p.voice(*id).is_none()))?;
            let name = if changer { "Voice" } else { "Mic 2" };
            let Some(id) = p.add_voice(name, from) else {
                *why = MOST_MICS;
                return None;
            };
            let v = p.voice_mut(id)?;
            v.changer = changer;
            if changer {
                v.icon = "mask".into();
            }
        }
        Command::Feed { id: Home::Voice(id), from, v } => {
            if v {
                let s = source(&from, status)?;
                if let Some(problem) = p.feed_problem(id, &s) {
                    *why = problem;
                    return None;
                }
                p.voice_mut(id)?.feeds.push(Feed::new(s));
            } else {
                p.voice_mut(id)?.feeds.retain(|f| feed_key(&f.from) != from);
            }
        }
        Command::Feedlevel { id, from, v } => voice_of(id, p)?.feeds.iter_mut().find(|f| feed_key(&f.from) == from)?.level.level = v.clamp(0.0, 1.0),
        Command::Feedmute { id, from, v } => voice_of(id, p)?.feeds.iter_mut().find(|f| feed_key(&f.from) == from)?.level.mute = v,
        Command::Guide { id, v } => voice_of(id, p)?.changer = v,
        Command::Quality { k, v } => {
            let new = v.map(|(bits, rate)| Format { bits, rate });
            match k {
                Some(k) => {
                    let key = card_key(&k, p)?;
                    if new.is_some_and(|f| f != f.valid(key.records())) {
                        return None;
                    }
                    c.cards.set_format(key, new);
                }
                None => c.cards.format = new.filter(|f| *f == f.valid(false))?,
            }
        }
        Command::Save { id, v } => {
            let name = tidy(&v, 40)?;
            let kind = match id {
                Home::App => return None,
                Home::Mic | Home::Voice(_) => Kind::Mic,
                Home::Channel(CHAT) => Kind::Chat,
                Home::Channel(MEDIA) => Kind::Media,
                Home::Channel(_) => Kind::Game,
            };
            let eq = sound(id, p)?;
            eq.preset = name.clone();
            let eq = eq.clone();
            c.presets.retain(|p| p.kind.is_mic() != kind.is_mic() || p.name != name);
            if c.presets.len() >= PRESETS {
                *why = "There are too many presets. Delete one first.";
                return None;
            }
            c.presets.push(Preset { name, kind, eq });
        }
        Command::Forget { mic, v } => c.presets.retain(|p| p.kind.is_mic() != mic || p.name != v),
        Command::Add {} => {
            if p.add_channel().is_none() {
                *why = MOST_CHANNELS;
                return None;
            }
        }
        Command::Copy { id: Home::Channel(id) } => {
            if p.duplicate(id).is_none() {
                *why = MOST_CHANNELS;
                return None;
            }
        }
        Command::Copy { id: Home::Voice(id) } => {
            p.voice(id)?;
            if p.duplicate_voice(id).is_none() {
                *why = MOST_MICS;
                return None;
            }
        }
        Command::Move { id, to } => p.move_strip(id.0, to),
        Command::Remove { id: Home::Voice(id) } => {
            p.voice(id)?;
            c.remove_voice(id);
        }
        Command::Name { id: Home::Voice(id), v } => p.voice_mut(id)?.name = tidy(&v, 32)?,
        Command::Remove { id: Home::Channel(id) } => {
            p.channel(id)?;
            c.remove_channel(id);
        }
        Command::Name { id: Home::Channel(id), v } => p.channel_mut(id)?.name = tidy(&v, 32)?,
        Command::Side { id: Home::Channel(id), v } => {
            p.channel_mut(id)?.side = match v {
                -1 => Side::Left,
                0 => Side::None,
                1 => Side::Right,
                _ => return None,
            }
        }
        Command::Feed { .. } | Command::Copy { .. } | Command::Remove { .. } | Command::Name { .. } | Command::Side { .. } => return None,
        Command::Icon { id, v } => {
            if v.as_ref().is_some_and(|v| !icons::CHOICES.iter().any(|c| c.0 == v)) {
                return None;
            }
            match id.target {
                Target::Mic => p.mic_mark.icon = v,
                Target::Master => p.master_mark.icon = v,
                Target::Channel(id) => p.channel_mut(id)?.icon = v?,
                Target::Voice(id) => p.voice_mut(id)?.icon = v?,
            }
        }
        Command::Color { id, v } => match id.target {
            Target::Mic => p.mic_mark.color = v,
            Target::Master => p.master_mark.color = v,
            Target::Channel(id) => p.channel_mut(id)?.color = v?,
            Target::Voice(id) => p.voice_mut(id)?.color = v?,
        },
        Command::App { exe, v } => {
            let exe = exe.to_lowercase();
            // Only for apps this PC has shown, not for anything made up.
            if !status.apps.iter().any(|a| a.exe.to_lowercase() == exe) && !c.rules.contains_key(&exe) {
                return None;
            }
            let to = there(p, v)?;
            c.rules.insert(exe, to);
        }
        Command::Rest { v } => c.catch_all = there(p, v)?,
        Command::Unlearn {} => c.rules.clear(),
        Command::Device { k, v } => {
            let list = if k == Slot::Mic { &status.inputs } else { &status.outputs };
            let new = match v {
                Some(id) => Some(list.iter().find(|d| d.id == id)?.clone()),
                None if matches!(k, Slot::Output | Slot::Spare) => return None,
                None => None,
            };
            let (before, fine) = (c.devices.clone(), c.device_problem(own).is_none());
            let d = &mut c.devices;
            *match k {
                Slot::Output => &mut d.output,
                Slot::Mic => &mut d.mic,
                Slot::MicOut => &mut d.mic_out,
                Slot::StreamOut => &mut d.stream_out,
                Slot::Spare => &mut d.spare,
            } = new;
            // From far away nobody should talk the mixer into silence.
            if let Some(problem) = c.device_problem(own).filter(|_| fine) {
                c.devices = before;
                *why = problem;
                return None;
            }
        }
        Command::Worn { id, v, on } => {
            p.disguise(v)?;
            let m = match id {
                Home::Mic => &mut p.mic,
                _ => &mut voice_of(id, p)?.mic,
            };
            m.worn = Worn { on, id: v };
        }
        Command::Sound { id, k, v } => return change_sound(c, id, &k, &v),
        Command::Shift { id, board, to } => {
            c.sounds.sound(id)?;
            c.sounds.board(board)?;
            c.sounds.move_to(id, board, to);
        }
        Command::Twin { id } => {
            c.sounds.sound(id)?;
            if c.sounds.duplicate(id).is_none() {
                *why = "The soundboard is full.";
                return None;
            }
        }
        Command::Drop { id } => {
            c.sounds.sound(id)?;
            c.sounds.remove(id);
            c.tidy_keys();
        }
        Command::Board { id, v } => {
            let name = tidy(&v, 24)?;
            match id {
                Some(id) => c.sounds.board(id).map(|_| ()).and_then(|_| c.sounds.board_mut(id))?.name = name,
                None => {
                    if c.sounds.add_board(&name).is_none() {
                        *why = "24 boards is the most there can be.";
                        return None;
                    }
                }
            }
        }
        Command::Boardmove { id, to } => {
            c.sounds.board(id)?;
            c.sounds.move_board(id, to);
        }
        Command::Boarddrop { id } => {
            c.sounds.board(id)?;
            c.sounds.remove_board(id);
            c.tidy_keys();
        }
        Command::Route { id, k, v } => {
            c.sounds.board(id)?;
            let mic = number(&k, 'v').filter(|m| p.voice(*m).is_some());
            let to = &mut c.sounds.board_mut(id)?.to;
            match (k.as_str(), mic) {
                ("mic", _) => to.mic = v,
                ("me", _) => to.me = v,
                ("stream", _) => to.stream = v,
                (_, Some(m)) => {
                    to.mics.retain(|o| *o != m);
                    if v {
                        to.mics.push(m);
                    }
                }
                _ => return None,
            }
        }
        Command::Newvoice { from, v } => {
            let d = match (from, v) {
                (Some(id), None) => {
                    let d = p.disguise(id)?;
                    Disguise { name: if id < disguises::OWN { format!("My {}", d.name.to_lowercase()) } else { d.name.clone() }, ..d.clone() }
                }
                (None, Some(v)) => {
                    let Some(d) = disguises::import(&v.to_string()) else {
                        *why = "That file isn't a SiR Audio voice.";
                        return None;
                    };
                    d
                }
                (None, None) => Disguise::default(),
                _ => return None,
            };
            if p.add_disguise(d).is_none() {
                *why = "There is no room for another voice.";
                return None;
            }
        }
        Command::Voice { id, k, v } => return change_voice(p, id, &k, &v),
        Command::Voicedrop { id } => {
            p.disguises.iter().find(|d| d.id == id)?;
            p.remove_disguise(id);
            c.tidy_keys();
        }
        Command::Savelayout { id: None, v, page: Some(page) } => {
            let name = tidy(&v, 24)?;
            if !Saved::fits(&page) {
                *why = "That page is too large to keep as a layout.";
                return None;
            }
            if c.layouts.len() >= MAX_SAVED {
                *why = "24 layouts is the most there can be. Delete one first.";
                return None;
            }
            let id = c.layouts.iter().map(|l| l.id).max().unwrap_or(0) + 1;
            c.layouts.push(Saved { id, name, page });
        }
        Command::Savelayout { id: Some(id), v, page: None } => {
            let i = c.layouts.iter().position(|l| l.id == id)?;
            c.layouts[i].name = tidy(&v, 24)?;
        }
        Command::Savelayout { .. } => return None,
        Command::Droplayout { id } => {
            c.layouts.iter().position(|l| l.id == id)?;
            c.layouts.retain(|l| l.id != id);
        }
        Command::Accent { v } => c.looks.accent = v,
        Command::Spot { x, y } if x < 3 && y < 3 => c.popup.spot = Spot::At(x, y),
        Command::Spot { .. } => return None,
        Command::Screen { v } => {
            if v.as_ref().is_some_and(|v| !status.screens.iter().any(|s| s.0 == *v)) {
                return None;
            }
            c.popup.screen = v;
        }
        // Done elsewhere.
        Command::Layout { .. } | Command::Show {} | Command::Autostart { .. } | Command::Retake {} => return None,
        // By the connection itself, which knows when it ends.
        Command::Press { .. } | Command::Keep { .. } | Command::Let { .. } | Command::Hush {} => return None,
    }
    Some(())
}

/// A name, icon or colour, for whatever has them.
fn paint(k: &str, v: &Value, name: &mut String, icon: &mut String, color: &mut [u8; 3]) -> Option<()> {
    match k {
        "name" => *name = tidy(v.as_str()?, 40)?,
        "icon" => *icon = icons::CHOICES.iter().find(|c| Some(c.0) == v.as_str())?.0.into(),
        "color" => *color = serde_json::from_value(v.clone()).ok()?,
        _ => return None,
    }
    Some(())
}

fn change_sound(c: &mut Config, id: SoundId, k: &str, v: &Value) -> Option<()> {
    // Looked at first: only what is really changed is written.
    let mut s = c.sounds.sound(id)?.clone();
    let ms = |v: &Value| v.as_f64().map(|v| v.clamp(0.0, sounds::FADE as f64).round() as u32);
    match k {
        "gain" => s.gain_db = (v.as_f64()? as f32).clamp(*sounds::GAIN.start(), *sounds::GAIN.end()),
        "how" => s.how = serde_json::from_value(v.clone()).ok()?,
        "repeat" => s.repeat = v.as_bool()?,
        "fade_in" => s.fade_in = ms(v)?,
        "fade_out" => s.fade_out = ms(v)?,
        _ => paint(k, v, &mut s.name, &mut s.icon, &mut s.color)?,
    }
    *c.sounds.sound_mut(id)? = s;
    Some(())
}

fn change_voice(p: &mut Params, id: DisguiseId, k: &str, v: &Value) -> Option<()> {
    let mut d = p.disguises.iter().find(|d| d.id == id)?.clone();
    match k {
        "carrier" => d.fx.carrier = serde_json::from_value(v.clone()).ok()?,
        "follow" => d.fx.follow = v.as_bool()?,
        "fx" => d.fx = serde_json::from_value(v.as_object().map(|_| v.clone())?).ok()?,
        _ => match disguises::part(k) {
            Some(part) => *(part.of)(&mut d.fx) = v.as_f64()? as f32,
            None => paint(k, v, &mut d.name, &mut d.icon, &mut d.color)?,
        },
    }
    d.fx.tidy();
    *p.disguises.iter_mut().find(|d| d.id == id)? = d;
    Some(())
}

fn effect(p: &mut Params, t: Target, k: Effect) -> Option<&mut bool> {
    Some(match t {
        Target::Mic | Target::Voice(_) => {
            let m = if let Target::Voice(id) = t { &mut p.voice_mut(id)?.mic } else { &mut p.mic };
            match k {
                Effect::Denoise => &mut m.denoise.on,
                Effect::Gate => &mut m.gate.on,
                Effect::Compressor => &mut m.compressor.on,
                Effect::Smart => &mut m.smart.on,
                Effect::Background => &mut m.background.on,
                Effect::Impact => &mut m.impact.on,
                Effect::Sidetone => &mut m.sidetone.on,
                Effect::Spatial => return None,
            }
        }
        Target::Channel(id) => {
            let s = &mut p.channel_mut(id)?.strip;
            match k {
                Effect::Denoise => &mut s.denoise.on,
                Effect::Gate => &mut s.gate.on,
                Effect::Compressor => &mut s.compressor.on,
                Effect::Smart => &mut s.smart.on,
                Effect::Spatial => &mut s.spatial.on,
                _ => return None,
            }
        }
        Target::Master => return None,
    })
}

/// The last picture of the mixer, shared by every open page.
pub struct Cache {
    at: Option<Instant>,
    state: Arc<str>,
    meters: Arc<str>,
    /// All settings of the app, the mic and each channel. A moving fader isn't
    /// in there, so these are only sent when one of them changes.
    parts: Vec<(String, Arc<str>)>,
    edits: Option<u32>,
    /// Working out the curve of 32 bands takes a moment, so it is kept.
    curves: Vec<(String, Eq, Value)>,
    /// The boards, voices and layouts the parts were made from.
    played: Option<(Shelf, crate::kept::Kept<Vec<Disguise>>, crate::kept::Kept<Vec<Saved>>)>,
}

impl Default for Cache {
    fn default() -> Self {
        Self { at: None, state: "".into(), meters: "".into(), parts: Vec::new(), edits: None, curves: Vec::new(), played: None }
    }
}

pub struct News {
    pub state: Arc<str>,
    pub meters: Arc<str>,
    pub parts: Vec<(String, Arc<str>)>,
}

/// How often pages get news.
pub const PACE: Duration = Duration::from_millis(40);

impl Cache {
    pub fn look(&mut self, state: &State) -> News {
        if self.at.is_none_or(|t| t.elapsed() >= PACE) {
            // Before the settings, so that a change in between isn't missed.
            let edits = Some(state.edits.load(std::sync::atomic::Ordering::Relaxed));
            let c = state.get();
            let status = state.status.lock().unwrap().clone();
            let new = picture(&c, &status).to_string();
            if *self.state != *new {
                self.state = new.into();
            }
            let mut parts = vec![("app".to_string(), about_app(&c, &status, state))];
            if edits != self.edits {
                let mics = [("mic".to_string(), &c.params.mic)].into_iter().chain(c.params.voices.iter().map(|v| (format!("v{}", v.id), &v.mic)));
                let all: Vec<_> = mics.map(|(id, m)| (id, catalog::values(&VOICE, m), &m.eq))
                    .chain(c.params.channels.iter().map(|ch| (format!("c{}", ch.id), catalog::values(&STRIP, &ch.strip), &ch.strip.eq))).collect();
                self.curves.retain(|k| all.iter().any(|a| a.0 == k.0));
                for (id, values, eq) in all {
                    let curve = self.curve(&id, eq);
                    parts.push((id, about_sound(values, eq, curve)));
                }
                // Boards can be long, so they are only written out when they changed.
                let played = Some((c.sounds.clone(), c.params.disguises.clone(), c.layouts.clone()));
                if self.played != played {
                    parts.push(("sounds".into(), about_sounds(&c.sounds)));
                    parts.push(("voices".into(), about_voices(&c.params)));
                    parts.push(("layouts".into(), json!({ "own": *c.layouts })));
                    self.played = played;
                }
                self.parts.retain(|old| matches!(old.0.as_str(), "sounds" | "voices" | "layouts") || parts.iter().any(|new| new.0 == old.0));
                self.edits = edits;
            }
            for (id, v) in parts {
                let text = json!({ "t": "part", "id": id, "v": v }).to_string();
                match self.parts.iter_mut().find(|p| p.0 == id) {
                    Some(p) if *p.1 == *text => {}
                    Some(p) => p.1 = text.into(),
                    None => self.parts.push((id, text.into())),
                }
            }
            self.meters = meters(&c.params, state).to_string().into();
            self.at = Some(Instant::now());
        }
        News { state: self.state.clone(), meters: self.meters.clone(), parts: self.parts.clone() }
    }
}

/// Points of the curve sent for 32 bands, evenly spread over their octaves.
const POINTS: usize = 192;

impl Cache {
    fn curve(&mut self, id: &str, eq: &Eq) -> Value {
        if !eq.advanced {
            return Value::Null;
        }
        if let Some(k) = self.curves.iter().find(|k| k.0 == id && k.1 == *eq) {
            return k.2.clone();
        }
        let c = Curve::new(eq);
        let at = |i: usize| 16.0 * 2f32.powf(((i as f32 + 0.5) / POINTS as f32 * WIDE as f32 - 0.5) / 3.0);
        let v = json!({ "db": (0..POINTS).map(|i| (c.db(at(i).min(23_000.0)) as f64 * 100.0).round() / 100.0).collect::<Vec<_>>(), "top": round(c.top), "room": round(c.room) });
        self.curves.retain(|k| k.0 != id);
        self.curves.push((id.into(), eq.clone(), v.clone()));
        v
    }
}

pub(super) fn round(v: f32) -> f64 {
    (v as f64 * 1000.0).round() / 1000.0
}

fn fader(f: &Fader) -> Value {
    json!({ "v": round(f.level), "m": f.mute })
}

/// Everything the page shows, except the moving bars.
fn picture(c: &Config, status: &Status) -> Value {
    let p = &c.params;
    let channels: Vec<_> = p.channels.iter().map(|ch| {
        let s = &ch.strip;
        let apps: Vec<_> = status.apps.iter().filter(|a| a.playing && a.channel == Some(ch.id)).map(|a| plain(&a.exe)).collect();
        json!({
            "id": format!("c{}", ch.id), "name": ch.name, "icon": icons::channel(&ch.icon), "color": ch.color,
            "side": match ch.side { Side::None => 0, Side::Left => -1, Side::Right => 1 },
            "f": fader(&s.monitor), "s": fader(&s.stream), "apps": apps, "preset": s.eq.preset,
            "fx": { "denoise": s.denoise.on, "gate": s.gate.on, "compressor": s.compressor.on, "smart": s.smart.on, "spatial": s.spatial.on },
        })
    }).collect();
    let mic = |m: &Mic, voice: Option<ChannelId>| {
        let noise = Denoise::PRESETS.iter().find(|n| Denoise { on: true, ..m.denoise } == n.1).map_or("Custom", |n| n.0);
        let apps: Vec<_> = status.mic_apps.iter().filter(|a| a.active && a.voice == voice).map(|a| plain(&a.exe)).collect();
        json!({
            "f": fader(&m.out), "s": fader(&m.stream), "apps": apps, "preset": m.eq.preset, "noise": noise, "worn": m.worn,
            "fx": {
                "denoise": m.denoise.on, "gate": m.gate.on, "compressor": m.compressor.on, "smart": m.smart.on,
                "background": m.background.on, "impact": m.impact.on, "sidetone": m.sidetone.on,
            },
        })
    };
    let mut own = mic(&p.mic, None);
    own["icon"] = theme::look(Target::Mic, p).0.into();
    own["color"] = json!(p.mic_mark.color);
    let mics: Vec<_> = p.voices.iter().map(|v| {
        let mut m = mic(&v.mic, Some(v.id));
        m["id"] = format!("v{}", v.id).into();
        m["name"] = v.name.clone().into();
        m["icon"] = icons::channel(&v.icon).into();
        m["color"] = json!(v.color);
        m["warn"] = status.loops.contains_key(&v.id).into();
        m
    }).collect();
    let mine = |mic: bool| -> Vec<Value> { c.presets.iter().filter(|p| p.kind.is_mic() == mic).map(|p| json!({ "kind": p.kind, "name": p.name })).collect() };
    json!({
        "t": "state",
        "channels": channels,
        "order": p.strips().into_iter().map(|t| match t {
            Target::Master => "master".to_string(),
            Target::Mic => "mic".into(),
            Target::Channel(id) => format!("c{id}"),
            Target::Voice(id) => format!("v{id}"),
        }).collect::<Vec<_>>(),
        "mic": own,
        "mics": mics,
        "master": { "icon": theme::look(Target::Master, p).0, "color": p.master_mark.color, "f": fader(&p.master), "s": fader(&p.stream_master) },
        "mix": round(p.chatmix),
        "stream": p.streamer_mode,
        "run": c.running, "live": status.live, "error": status.error,
        "mine": { "sound": mine(false), "mic": mine(true) },
        "looks": c.looks,
    })
}

fn about_sounds(b: &sounds::Soundboard) -> Value {
    let one = |s: &sounds::Sound| json!({
        "id": s.id, "name": s.name, "icon": icons::channel(&s.icon), "color": s.color, "s": round(s.seconds()), "how": s.how, "repeat": s.repeat,
        "gain": round(s.gain_db), "fade_in": s.fade_in, "fade_out": s.fade_out, "own": s.to.is_some(),
    });
    json!({ "boards": b.boards.iter().map(|b| json!({
        "id": b.id, "name": b.name, "sounds": b.sounds.iter().map(one).collect::<Vec<_>>(),
        "to": { "mic": b.to.mic, "me": b.to.me, "stream": b.to.stream, "mics": b.to.mics.iter().map(|m| format!("v{m}")).collect::<Vec<_>>() },
    })).collect::<Vec<_>>() })
}

fn about_voice(d: &Disguise) -> Value {
    let mut fx: Map<String, Value> = disguises::parts().map(|p| (p.key.to_string(), round(p.get(&d.fx)).into())).collect();
    fx.insert("carrier".into(), json!(d.fx.carrier));
    fx.insert("follow".into(), d.fx.follow.into());
    json!({ "id": d.id, "name": d.name, "icon": icons::channel(&d.icon), "key": d.icon, "color": d.color, "fx": fx })
}

fn about_voices(p: &Params) -> Value {
    json!({ "own": p.disguises.iter().map(about_voice).collect::<Vec<_>>() })
}

/// What a voice is made of, for its editor.
fn voice_parts() -> Value {
    let usual = Fx::default();
    disguises::GROUPS.iter().map(|g| json!({ "name": g.name, "about": g.about, "glyph": icons::channel(g.glyph), "parts": g.parts.iter().map(|p| json!({
        "key": p.key, "label": p.label, "hint": p.hint, "min": p.range.start(), "max": p.range.end(), "unit": format!("{:?}", p.unit), "log": p.log, "usual": p.get(&usual),
    })).collect::<Vec<_>>() })).collect()
}

fn about_sound(mut v: Map<String, Value>, eq: &Eq, curve: Value) -> Value {
    v.insert("wide".into(), eq.advanced.into());
    v.insert("curve".into(), curve);
    v.insert("bands".into(), eq.active().iter().map(|b| json!([b.on, b.kind, round(b.freq), round(b.gain), round(b.q)])).collect());
    v.into()
}

/// The settings of the app itself, and what there is to choose from.
fn about_app(c: &Config, status: &Status, state: &State) -> Value {
    use crate::update::Phase;
    let own = c.own_devices(&status.driver);
    let place = |id: Option<ChannelId>| id.filter(|id| c.params.channel(*id).is_some()).map(|id| format!("c{id}"));
    let list = |l: &[DeviceRef]| l.iter().map(|d| json!([d.id, d.name])).collect::<Vec<_>>();
    let chosen = |d: &Option<DeviceRef>| d.as_ref().map(|d| json!([d.id, d.name]));
    let d = &c.devices;
    let cards: Map<String, Value> = c.wanted_cards().into_iter().map(|(key, name, _)| {
        let id = card_name(key);
        let at = match status.cards.get(&key) {
            _ if !c.running => json!("off"),
            Some(CardState::On) => json!("on"),
            Some(CardState::Failed(_)) => json!("failed"),
            Some(CardState::Lost) => json!("lost"),
            Some(CardState::TurnedOff) => json!("turnedoff"),
            _ => json!("coming"),
        };
        (id, json!([name, at]))
    }).collect();
    let mut v = catalog::values(&APP, c);
    let more = json!({
        "accent": c.looks.accent,
        "devices": { "output": chosen(&d.output), "mic": chosen(&d.mic), "mic_out": chosen(&d.mic_out), "stream_out": chosen(&d.stream_out), "spare": chosen(&d.spare) },
        "outputs": list(&status.outputs), "inputs": list(&status.inputs),
        "own": own, "cards_on": c.cards.on, "cards": cards, "driver": status.driver == DriverState::Ready, "left": status.defaults_left,
        "problem": c.device_problem(own),
        "apps": status.apps.iter().map(|a| json!({ "exe": a.exe, "name": plain(&a.exe), "to": place(a.channel), "on": a.playing, "stuck": a.stuck })).collect::<Vec<_>>(),
        "listeners": status.mic_apps.iter().map(|a| json!({ "name": plain(&a.exe), "on": a.active, "direct": a.direct, "mic": a.voice.map(|v| format!("v{v}")) })).collect::<Vec<_>>(),
        "quality": {
            "all": c.cards.format, "own": c.cards.formats.iter().map(|(k, f)| (card_name(*k), json!(f))).collect::<Map<_, _>>(),
            "names": Format::rates(true).map(|r| json!([r, Format::rate_name(r)])).collect::<Vec<_>>(), "bits": Format::BITS, "speech": Format::SPEECH,
        },
        "mics": c.params.voices.iter().map(|v| (format!("v{}", v.id), about_mic(c, status, v))).collect::<Map<_, _>>(),
        "rest": place(c.catch_all), "learned": c.rules.len(),
        "spot": if let Spot::At(x, y) = c.popup.spot { json!([x, y]) } else { json!(null) },
        "screen": c.popup.screen, "screens": status.screens, "autostart": status.autostart,
        "news": match state.updates.phase() {
            Phase::Found(l) | Phase::Loading(l, _) | Phase::Ready(l, _) => Some(l.version),
            _ => None,
        },
        "devices_known": state.remote.devices().len(),
    });
    if let Value::Object(more) = more {
        v.extend(more);
    }
    v.into()
}

/// What an added mic is made from, and what goes on with it.
fn about_mic(c: &Config, status: &Status, v: &Voice) -> Value {
    let feeds: Vec<_> = v.feeds.iter().map(|f| {
        let gone = match &f.from {
            Source::Device(d) => !status.inputs.is_empty() && !status.inputs.iter().any(|i| i.id == d.id),
            Source::Raw => c.devices.mic.is_none(),
            _ => false,
        };
        json!({ "key": feed_key(&f.from), "name": voices::source_name(&f.from, c), "glyph": voices::source_glyph(&f.from), "v": round(f.level.level), "m": f.level.mute, "gone": gone })
    }).collect();
    let more: Vec<_> = voices::choices(c, status, v.id).into_iter()
        .map(|(s, why)| json!([feed_key(&s), voices::source_name(&s, c), voices::source_glyph(&s), why])).collect();
    json!({
        "feeds": feeds, "more": more, "guide": v.changer, "own": v.has_own(), "treated": !v.feeds.is_empty() && v.feeds.iter().all(|f| f.from.treated()),
        "loop": status.loops.get(&v.id).map(|e| voices::loop_text(e, &format!("SiR {}", v.name))),
        "players": status.voice_players.get(&v.id).map(|p| p.iter().map(|e| plain(e)).collect::<Vec<_>>()),
    })
}

fn plain(exe: &str) -> &str {
    if exe.to_lowercase().ends_with(".exe") { &exe[..exe.len() - 4] } else { exe }
}

/// Peaks on the same scale as the faders, from 0 to 100.
fn meters(p: &Params, state: &State) -> Value {
    let mut v = Map::new();
    let mut put = |name: String, i: usize| {
        let peak = state.shared.take_remote_meter(i);
        v.insert(name, ((peak.max(0.0).sqrt().min(1.0) * 100.0).round() as u32).into());
    };
    for (i, c) in p.channels.iter().enumerate() {
        put(format!("c{}", c.id), i);
    }
    for (i, v) in p.voices.iter().enumerate() {
        put(format!("v{}", v.id), VOICE_METER + i);
    }
    put("mic".into(), MIC_METER);
    put("master".into(), MASTER_METER);
    put("s:master".into(), STREAM_METER);
    let read = |v: &std::sync::atomic::AtomicU32| f32::from_bits(v.load(std::sync::atomic::Ordering::Relaxed));
    let shared = &state.shared;
    let level = (((read(&shared.gate_level) + 80.0) / 80.0).clamp(0.0, 1.0) * 100.0).round() as u32;
    let mut m = json!({ "t": "m", "v": v, "gate": [level, shared.gate_open.load(std::sync::atomic::Ordering::Relaxed)] });
    // What plays, and how far it is.
    let playing = shared.deck.playing();
    if !playing.is_empty() {
        m["p"] = playing.into_iter().map(|(id, at)| json!([id, round(at)])).collect();
    }
    m
}

/// Sent once: who the page is, and everything it needs to look like the app.
pub fn hello(d: &super::Device) -> Value {
    let hex = |c: eframe::egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let themes: Vec<_> = Theme::ALL.iter().map(|t| {
        let styles: Map<String, Value> = Style::ALL.iter().map(|s| {
            let p = theme::Palette::of(&Looks { theme: *t, style: *s, ..Default::default() });
            (format!("{s:?}"), json!({
                "back": hex(p.back), "rail": hex(p.rail), "panel": hex(p.panel), "well": hex(p.well), "raised": hex(p.raised),
                "hover": hex(p.hover), "line": hex(p.line), "edge": hex(p.edge), "window": hex(p.window), "lamp": hex(p.lamp),
                "track": hex(p.track), "cap": hex(p.cap), "text": hex(p.text), "dim": hex(p.dim), "faint": hex(p.faint),
                "master": hex(p.master), "mic": hex(p.mic), "accent": hex(p.accent), "mute": hex(p.mute), "warn": hex(p.warn),
                "live": hex(p.live), "card": hex(p.card_edge), "outlined": p.outlined,
            }))
        }).collect();
        json!({ "id": t, "label": t.label(), "styles": styles })
    }).collect();
    let styles: Vec<_> = Style::ALL.iter().map(|s| json!({ "id": s, "label": s.label(), "small": theme::round_in(*s, 8.0), "big": theme::round_in(*s, 12.0) })).collect();
    let sets: Vec<_> = IconSet::ALL.iter().map(|s| json!({ "id": s, "label": s.label() })).collect();
    let bars: Vec<_> = Bars::ALL.iter().map(|s| json!({ "id": s, "label": s.label() })).collect();
    let kinds: Vec<_> = [Kind::Game, Kind::Media, Kind::Chat, Kind::Mic].iter().map(|k| {
        json!({ "kind": k, "label": k.label(), "names": built_in(*k).into_iter().map(|p| p.name).collect::<Vec<_>>() })
    }).collect();
    let glyphs: Map<String, Value> = [
        ("mic", icons::MIC), ("micoff", icons::MIC_MUTED), ("sound", icons::SOUND), ("muted", icons::MUTED), ("output", icons::OUTPUT), ("mix", icons::CHATMIX),
        ("eq", icons::EQUALIZER), ("denoise", icons::DENOISE), ("gate", icons::GATE), ("compressor", icons::COMPRESS), ("smart", icons::SMART),
        ("spatial", icons::SPATIAL), ("background", icons::REDUCE), ("impact", icons::KEYS), ("sidetone", icons::EAR), ("power", icons::POWER),
        ("edit", icons::EDIT), ("gear", icons::SETTINGS), ("add", icons::ADD), ("check", icons::CHECK), ("close", icons::CLOSE), ("undo", icons::UNDO),
        ("remove", icons::REMOVE), ("copy", icons::COPY), ("left", icons::LEFT), ("right", icons::RIGHT), ("down", icons::DOWN), ("warn", icons::WARN),
        ("info", icons::INFO), ("bars", icons::BARS), ("stream", icons::STREAM), ("save", icons::SAVE), ("paste", icons::PASTE), ("looks", icons::LOOKS),
        ("text", icons::LOG), ("mixer", icons::MIXER), ("move", icons::MOVE), ("size", icons::RESIZE),
        ("send", icons::SEND), ("card", icons::CARD), ("style", icons::STYLE), ("icons", icons::ICONS), ("update", icons::UPDATE), ("screen", icons::SCREEN),
        ("play", icons::PLAY), ("app", icons::APP), ("out", icons::LEFT_OUT), ("drop", icons::DROP), ("spare", icons::SPARE), ("phone", icons::PHONE),
        ("devices", icons::DEVICES), ("preset", icons::PRESET),
        ("changer", icons::CHANGER), ("voice", icons::VOICE), ("quality", icons::QUALITY), ("loop", icons::LOOP), ("draw", icons::DRAW), ("select", icons::SELECT),
        ("board", icons::BOARD), ("stop", icons::STOP), ("folder", icons::FOLDER), ("keys", icons::KEYS), ("awake", icons::AWAKE), ("asleep", icons::ASLEEP),
    ].into_iter().map(|(k, v)| (k.to_string(), v.into())).collect();
    json!({
        "t": "hello", "name": d.name, "view": d.view_only, "layout": d.layout, "version": env!("CARGO_PKG_VERSION"),
        "themes": themes, "styles": styles, "sets": sets, "bars": bars, "presets": kinds,
        "noise": Denoise::PRESETS.map(|n| n.0), "glyphs": glyphs,
        "strip": catalog::describe(&STRIP), "voice": catalog::describe(&VOICE), "app": catalog::describe(&APP),
        "ready": disguises::READY.iter().map(about_voice).collect::<Vec<_>>(), "voiceparts": voice_parts(),
        "hows": Play::ALL.map(|h| json!([h, h.label(), h.about()])), "gain": [sounds::GAIN.start(), sounds::GAIN.end()], "fade": sounds::FADE,
        "upload": super::server::UPLOAD, "colors": COLORS, "most_mics": MAX_MICS, "choices": &icons::CHOICES[..],
        "bands": BandKind::ALL.map(|k| json!({ "id": k, "label": k.label(), "gain": k.has_gain() })),
    })
}

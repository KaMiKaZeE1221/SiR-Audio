//! What the page and the mixer say to each other. The page can only ask for what
//! is listed in `Command`.
use super::catalog::{self, APP, STRIP, VOICE};
use crate::cards::{CardState, Key};
use crate::config::{Ask, Config, DeviceRef, DriverState, Spot, State, Status, Target};
use crate::engine::{MASTER_METER, MIC_METER, STREAM_METER};
use crate::looks::*;
use crate::params::*;
use crate::presets::{built_in, Kind, Preset};
use crate::ui::{icons, theme};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A fader, as the page names it: `master`, `mic` or `c3`, with `s:` in front for
/// the stream mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    target: Target,
    stream: bool,
}

impl<'de> Deserialize<'de> for Place {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let (stream, name) = s.strip_prefix("s:").map_or((false, s.as_str()), |n| (true, n));
        let target = match name {
            "master" => Some(Target::Master),
            "mic" => Some(Target::Mic),
            _ => name.strip_prefix('c').and_then(|n| n.parse().ok()).map(Target::Channel),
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

/// Where a setting lives: the app itself, or a channel or the mic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Home {
    App,
    Mic,
    Channel(ChannelId),
}

impl<'de> Deserialize<'de> for Home {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "app" => Some(Self::App),
            "mic" => Some(Self::Mic),
            _ => s.strip_prefix('c').and_then(|n| n.parse().ok()).map(Self::Channel),
        }
        .ok_or_else(|| serde::de::Error::custom("no such place"))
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

/// Everything a paired device can do. No files, no programs. Pairing, the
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
    Noise { v: String },
    Preset { id: Place, kind: Kind, mine: bool, v: String },
    /// One setting from the table in `catalog`.
    Set { id: Home, k: String, v: Value },
    /// A card back to the standard, or `all` of a channel's or the mic's sound.
    Reset { id: Home, k: String },
    Band { id: Home, n: usize, on: bool, kind: BandKind, freq: f32, gain: f32, q: f32 },
    Save { id: Home, v: String },
    Forget { mic: bool, v: String },
    Add {},
    Copy { id: Home },
    Move { id: Home, to: usize },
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
    /// The device's own pages. Kept, never looked into.
    Layout { v: Value },
}

/// Does what was asked, or else says why not. Without a reason, it was about
/// something that isn't there.
pub fn apply(cmd: Command, state: &State) -> Result<(), &'static str> {
    match cmd {
        Command::Show {} => state.asks.lock().unwrap().push(Ask::ShowPopup),
        Command::Autostart { v } => state.asks.lock().unwrap().push(Ask::Autostart(v)),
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

/// A name without anything odd in it.
fn tidy(s: &str, most: usize) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).take(most).collect();
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

fn sound(id: Home, p: &mut Params) -> Option<&mut Eq> {
    match id {
        Home::App => None,
        Home::Mic => Some(&mut p.mic.eq),
        Home::Channel(id) => p.channel_mut(id).map(|c| &mut c.strip.eq),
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
        Command::Noise { v } => p.mic.denoise = Denoise::PRESETS.iter().find(|d| d.0 == v)?.1,
        Command::Preset { id, kind, mine, v } => {
            let mic = id.target == Target::Mic;
            if kind.is_mic() != mic {
                return None;
            }
            let list = if mine { c.presets.clone() } else { built_in(kind) };
            let eq = list.into_iter().find(|p| p.kind == kind && p.name == v)?.eq;
            match id.target {
                Target::Mic => p.mic.eq = eq,
                Target::Channel(id) => p.channel_mut(id)?.strip.eq = eq,
                Target::Master => return None,
            }
        }
        Command::Set { id, k, v } => {
            let done = match id {
                Home::App => catalog::set(&APP, c, &k, &v),
                Home::Mic => catalog::set(&VOICE, &mut p.mic, &k, &v),
                Home::Channel(id) => catalog::set(&STRIP, &mut p.channel_mut(id)?.strip, &k, &v),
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
                let eq = sound(id, p)?;
                *eq = Eq { on: eq.on, ..Default::default() };
            }
            // Volumes stay: nobody wants a sudden 100%.
            (Home::Mic, "all") => p.mic = Mic { out: p.mic.out, stream: p.mic.stream, gain_db: p.mic.gain_db, ..Default::default() },
            (Home::Channel(id), "all") => {
                let s = &mut p.channel_mut(id)?.strip;
                *s = Strip { monitor: s.monitor, stream: s.stream, ..Default::default() };
            }
            (Home::Mic, k) => return catalog::reset(&VOICE, &mut p.mic, k).then_some(()),
            (Home::Channel(id), k) => return catalog::reset(&STRIP, &mut p.channel_mut(id)?.strip, k).then_some(()),
        },
        Command::Band { id, n, on, kind, freq, gain, q } => {
            let eq = sound(id, p)?;
            let within = |v: f32, r: std::ops::RangeInclusive<f32>| v.is_finite().then(|| v.clamp(*r.start(), *r.end()));
            *eq.bands.get_mut(n)? = Band { on, kind, freq: within(freq, range::FREQ)?, gain: within(gain, range::BAND)?, q: within(q, range::WIDTH)? };
            eq.preset = "Custom".into();
        }
        Command::Save { id, v } => {
            let name = tidy(&v, 40)?;
            let kind = match id {
                Home::App => return None,
                Home::Mic => Kind::Mic,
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
                *why = "48 channels is the most there can be.";
                return None;
            }
        }
        Command::Copy { id: Home::Channel(id) } => {
            if p.duplicate(id).is_none() {
                *why = "48 channels is the most there can be.";
                return None;
            }
        }
        Command::Move { id: Home::Channel(id), to } => p.move_channel(id, to),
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
        Command::Copy { .. } | Command::Move { .. } | Command::Remove { .. } | Command::Name { .. } | Command::Side { .. } => return None,
        Command::Icon { id, v } => {
            if v.as_ref().is_some_and(|v| !icons::CHOICES.iter().any(|c| c.0 == v)) {
                return None;
            }
            match id.target {
                Target::Mic => p.mic_mark.icon = v,
                Target::Master => p.master_mark.icon = v,
                Target::Channel(id) => p.channel_mut(id)?.icon = v?,
            }
        }
        Command::Color { id, v } => match id.target {
            Target::Mic => p.mic_mark.color = v,
            Target::Master => p.master_mark.color = v,
            Target::Channel(id) => p.channel_mut(id)?.color = v?,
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
    }
    Some(())
}

fn effect(p: &mut Params, t: Target, k: Effect) -> Option<&mut bool> {
    Some(match t {
        Target::Mic => {
            let m = &mut p.mic;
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
}

impl Default for Cache {
    fn default() -> Self {
        Self { at: None, state: "".into(), meters: "".into(), parts: Vec::new(), edits: None }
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
                parts.push(("mic".into(), about_sound(catalog::values(&VOICE, &c.params.mic), &c.params.mic.eq)));
                parts.extend(c.params.channels.iter().map(|ch| (format!("c{}", ch.id), about_sound(catalog::values(&STRIP, &ch.strip), &ch.strip.eq))));
                self.parts.retain(|old| parts.iter().any(|new| new.0 == old.0));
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
    let m = &p.mic;
    let noise = Denoise::PRESETS.iter().find(|n| Denoise { on: true, ..m.denoise } == n.1).map_or("Custom", |n| n.0);
    let apps: Vec<_> = status.mic_apps.iter().filter(|a| a.active).map(|a| plain(&a.exe)).collect();
    let mine = |mic: bool| -> Vec<Value> { c.presets.iter().filter(|p| p.kind.is_mic() == mic).map(|p| json!({ "kind": p.kind, "name": p.name })).collect() };
    json!({
        "t": "state",
        "channels": channels,
        "mic": {
            "icon": theme::look(Target::Mic, p).0, "color": p.mic_mark.color,
            "f": fader(&m.out), "s": fader(&m.stream), "apps": apps, "preset": m.eq.preset, "noise": noise,
            "fx": {
                "denoise": m.denoise.on, "gate": m.gate.on, "compressor": m.compressor.on, "smart": m.smart.on,
                "background": m.background.on, "impact": m.impact.on, "sidetone": m.sidetone.on,
            },
        },
        "master": { "icon": theme::look(Target::Master, p).0, "color": p.master_mark.color, "f": fader(&p.master), "s": fader(&p.stream_master) },
        "mix": round(p.chatmix),
        "stream": p.streamer_mode,
        "run": c.running, "live": status.live, "error": status.error,
        "mine": { "sound": mine(false), "mic": mine(true) },
        "looks": c.looks,
    })
}

fn about_sound(mut v: Map<String, Value>, eq: &Eq) -> Value {
    v.insert("bands".into(), eq.bands.iter().map(|b| json!([b.on, b.kind, round(b.freq), round(b.gain), round(b.q)])).collect());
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
    let cards: Map<String, Value> = c.wanted_cards().into_iter().map(|(key, name)| {
        let id = match key {
            Key::Channel(id) => format!("c{id}"),
            Key::Mic => "mic".into(),
            Key::Stream => "stream".into(),
        };
        let at = match status.cards.get(&key) {
            _ if !c.running => json!("off"),
            Some(CardState::On) => json!("on"),
            Some(CardState::Failed(_)) => json!("failed"),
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
        "listeners": status.mic_apps.iter().map(|a| json!({ "name": plain(&a.exe), "on": a.active, "direct": a.direct })).collect::<Vec<_>>(),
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
    put("mic".into(), MIC_METER);
    put("master".into(), MASTER_METER);
    put("s:master".into(), STREAM_METER);
    let read = |v: &std::sync::atomic::AtomicU32| f32::from_bits(v.load(std::sync::atomic::Ordering::Relaxed));
    let shared = &state.shared;
    let level = (((read(&shared.gate_level) + 80.0) / 80.0).clamp(0.0, 1.0) * 100.0).round() as u32;
    json!({ "t": "m", "v": v, "gate": [level, shared.gate_open.load(std::sync::atomic::Ordering::Relaxed)] })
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
    ].into_iter().map(|(k, v)| (k.to_string(), v.into())).collect();
    json!({
        "t": "hello", "name": d.name, "view": d.view_only, "layout": d.layout, "version": env!("CARGO_PKG_VERSION"),
        "themes": themes, "styles": styles, "sets": sets, "bars": bars, "presets": kinds,
        "noise": Denoise::PRESETS.map(|n| n.0), "glyphs": glyphs,
        "strip": catalog::describe(&STRIP), "voice": catalog::describe(&VOICE), "app": catalog::describe(&APP),
        "colors": COLORS, "choices": &icons::CHOICES[..],
        "bands": BandKind::ALL.map(|k| json!({ "id": k, "label": k.label(), "gain": k.has_gain() })),
    })
}

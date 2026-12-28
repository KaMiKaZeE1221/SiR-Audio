//! What the page and the mixer say to each other. The page can only ask for what
//! is listed in `Command`.
use crate::config::{Config, State, Status, Target};
use crate::engine::{MASTER_METER, MIC_METER, STREAM_METER};
use crate::looks::*;
use crate::params::*;
use crate::presets::{built_in, Kind};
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

/// Everything a paired device can do. No files, no programs, no other settings.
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
    /// The device's own pages. Kept, never looked into.
    Layout { v: Value },
}

/// Does what was asked. False if that isn't possible.
pub fn apply(cmd: Command, state: &State) -> bool {
    let own = {
        let driver = state.status.lock().unwrap().driver.clone();
        state.peek(|c| c.own_devices(&driver))
    };
    state.edit(|c| change(cmd, c, own)).is_some()
}

fn change(cmd: Command, c: &mut Config, own: bool) -> Option<()> {
    let p = &mut c.params;
    match cmd {
        Command::Level { id, v } => id.fader(p)?.level = v.clamp(0.0, 1.0),
        Command::Mute { id, v } => id.fader(p)?.mute = v,
        Command::Mix { v } => p.chatmix = v.clamp(-1.0, 1.0),
        Command::Run { v } => {
            if v && c.device_problem(own).is_some() {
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
        Command::Layout { .. } => return None,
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
    pub state: Arc<str>,
    pub meters: Arc<str>,
}

impl Default for Cache {
    fn default() -> Self {
        Self { at: None, state: "".into(), meters: "".into() }
    }
}

/// How often pages get news.
pub const PACE: Duration = Duration::from_millis(40);

impl Cache {
    pub fn look(&mut self, state: &State) -> (Arc<str>, Arc<str>) {
        if self.at.is_none_or(|t| t.elapsed() >= PACE) {
            let c = state.get();
            let status = state.status.lock().unwrap().clone();
            let new = picture(&c, &status).to_string();
            if *self.state != *new {
                self.state = new.into();
            }
            self.meters = meters(&c.params, state).to_string().into();
            self.at = Some(Instant::now());
        }
        (self.state.clone(), self.meters.clone())
    }
}

fn round(v: f32) -> f64 {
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
    json!({ "t": "m", "v": v })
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
    let glyphs = json!({
        "mic": icons::MIC, "micoff": icons::MIC_MUTED, "sound": icons::SOUND, "muted": icons::MUTED, "output": icons::OUTPUT, "mix": icons::CHATMIX,
        "eq": icons::EQUALIZER, "denoise": icons::DENOISE, "gate": icons::GATE, "compressor": icons::COMPRESS, "smart": icons::SMART,
        "spatial": icons::SPATIAL, "background": icons::REDUCE, "impact": icons::KEYS, "sidetone": icons::EAR, "power": icons::POWER,
        "edit": icons::EDIT, "gear": icons::SETTINGS, "add": icons::ADD, "check": icons::CHECK, "close": icons::CLOSE, "undo": icons::UNDO,
        "remove": icons::REMOVE, "copy": icons::COPY, "left": icons::LEFT, "right": icons::RIGHT, "down": icons::DOWN, "warn": icons::WARN,
        "info": icons::INFO, "bars": icons::BARS, "stream": icons::STREAM, "save": icons::SAVE, "paste": icons::PASTE, "looks": icons::LOOKS,
        "text": icons::LOG, "mixer": icons::MIXER, "move": icons::MOVE, "size": icons::RESIZE,
    });
    json!({
        "t": "hello", "name": d.name, "view": d.view_only, "layout": d.layout, "version": env!("CARGO_PKG_VERSION"),
        "themes": themes, "styles": styles, "sets": sets, "bars": bars, "presets": kinds,
        "noise": Denoise::PRESETS.map(|n| n.0), "glyphs": glyphs,
    })
}

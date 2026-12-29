//! Voices for the voice changer: those that come with the app, and people's own.
use crate::params::COLORS;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::sync::LazyLock;

/// Those that come with the app are below `OWN`, and keep their number forever.
pub type DisguiseId = u32;
pub const OWN: DisguiseId = 1000;
pub const MAX_OWN: usize = 60;

/// What the robot hums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Carrier {
    #[default]
    Hum,
    Chord,
}

/// Everything a voice can be made of. The default changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    /// Both in semitones.
    pub pitch: f32,
    pub body: f32,
    /// How much of the ups and downs of speech is kept. 0 is one note.
    pub melody: f32,
    /// That note, in Hz. Also what a robot hums.
    pub note: f32,
    /// In semitones up and down.
    pub wobble: f32,
    pub wobble_hz: f32,
    pub robot: f32,
    pub carrier: Carrier,
    /// The robot's hum follows the voice instead of keeping to its note.
    pub follow: bool,
    pub whisper: f32,
    pub ring: f32,
    pub ring_hz: f32,
    pub crush: f32,
    pub drive: f32,
    /// In Hz. At the ends of their range they do nothing.
    pub low_cut: f32,
    pub high_cut: f32,
    pub shake: f32,
    pub shake_hz: f32,
    pub chorus: f32,
    pub echo: f32,
    pub echo_ms: f32,
    pub echo_back: f32,
    pub room: f32,
    pub room_size: f32,
    pub level_db: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            pitch: 0.0, body: 0.0, melody: 1.0, note: 120.0, wobble: 0.0, wobble_hz: 5.0, robot: 0.0, carrier: Carrier::Hum, follow: false, whisper: 0.0,
            ring: 0.0, ring_hz: 60.0, crush: 0.0, drive: 0.0, low_cut: 20.0, high_cut: 20_000.0, shake: 0.0, shake_hz: 6.0, chorus: 0.0,
            echo: 0.0, echo_ms: 280.0, echo_back: 0.35, room: 0.0, room_size: 0.5, level_db: 0.0,
        }
    }
}

/// One slider of the voice editor.
pub struct Part {
    /// What it is called in the settings and on the dashboard.
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub range: RangeInclusive<f32>,
    pub unit: Unit,
    /// Moves in even steps to the ear.
    pub log: bool,
    pub of: fn(&mut Fx) -> &mut f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Part,
    Semitones,
    Hz,
    Ms,
    Db,
}

impl Unit {
    pub fn show(self, v: f32) -> String {
        match self {
            Self::Part => format!("{:.0}%", v * 100.0),
            Self::Semitones if v.abs() < 0.05 => "0".into(),
            Self::Semitones => format!("{v:+.1}"),
            Self::Hz if v >= 1000.0 => format!("{:.1} kHz", v / 1000.0),
            Self::Hz if v < 20.0 => format!("{v:.1} Hz"),
            Self::Hz => format!("{v:.0} Hz"),
            Self::Ms => format!("{v:.0} ms"),
            Self::Db => format!("{v:+.1} dB"),
        }
    }
}

macro_rules! part {
    ($key:ident, $label:expr, $hint:expr, $range:expr, $unit:ident) => { part!($key, $label, $hint, $range, $unit, false) };
    ($key:ident, $label:expr, $hint:expr, $range:expr, $unit:ident, $log:expr) => {
        Part { key: stringify!($key), label: $label, hint: $hint, range: $range, unit: Unit::$unit, log: $log, of: |f| &mut f.$key }
    };
}

pub struct Group {
    pub name: &'static str,
    pub about: &'static str,
    pub glyph: &'static str,
    pub parts: &'static [Part],
}

pub const GROUPS: &[Group] = &[
    Group { name: "Voice", about: "How high it is, and how large the person sounds", glyph: "voice", parts: &[
        part!(pitch, "Pitch", "Higher or lower, in semitones. 12 is an octave.", -24.0..=24.0, Semitones),
        part!(body, "Body size", "The mouth and throat: left for a larger person, right for a smaller one.", -12.0..=12.0, Semitones),
        part!(melody, "Melody", "How much the voice goes up and down. At 0% it stays on one note.", 0.0..=2.0, Part),
        part!(note, "Note", "The note it stays on, and what a robot hums.", 50.0..=400.0, Hz, true),
        part!(wobble, "Wobble", "Lets the pitch waver.", 0.0..=6.0, Semitones),
        part!(wobble_hz, "Wobble speed", "How often it wavers in a second.", 0.5..=20.0, Hz, true),
    ] },
    Group { name: "Robot and whisper", about: "Speaks with another sound in place of your voice", glyph: "robot", parts: &[
        part!(robot, "Robot", "Your words, spoken by a humming machine.", 0.0..=1.0, Part),
        part!(whisper, "Whisper", "Your words, spoken by breath alone.", 0.0..=1.0, Part),
        part!(ring, "Metal", "Makes the voice clang like metal.", 0.0..=1.0, Part),
        part!(ring_hz, "Metal pitch", "Low growls, high rings.", 10.0..=1500.0, Hz, true),
    ] },
    Group { name: "Dirt", about: "Distortion and poor equipment", glyph: "lightning", parts: &[
        part!(drive, "Distortion", "From a little rough to a broken loudspeaker.", 0.0..=1.0, Part),
        part!(crush, "Old computer", "Fewer and coarser steps, like an early game.", 0.0..=1.0, Part),
        part!(low_cut, "Cut lows below", "A phone or a radio has no bass.", 20.0..=2000.0, Hz, true),
        part!(high_cut, "Cut highs above", "Lower is duller, as through a wall.", 500.0..=20000.0, Hz, true),
    ] },
    Group { name: "Movement", about: "More voices, and trembling", glyph: "wind", parts: &[
        part!(chorus, "Several voices", "As if a few people spoke at once.", 0.0..=1.0, Part),
        part!(shake, "Tremble", "Lets the loudness go up and down.", 0.0..=1.0, Part),
        part!(shake_hz, "Tremble speed", "How often it does in a second.", 0.5..=40.0, Hz, true),
    ] },
    Group { name: "Space", about: "Where the voice seems to be", glyph: "mountains", parts: &[
        part!(echo, "Echo", "Says it again.", 0.0..=1.0, Part),
        part!(echo_ms, "Echo after", "How long until it does.", 40.0..=900.0, Ms, true),
        part!(echo_back, "Echo repeats", "How many times it comes back.", 0.0..=0.85, Part),
        part!(room, "Room", "The sound of a hall around the voice.", 0.0..=1.0, Part),
        part!(room_size, "Room size", "From a bathroom to a cathedral.", 0.0..=1.0, Part),
        part!(level_db, "Volume", "Makes up for a voice that comes out quieter or louder.", -18.0..=18.0, Db),
    ] },
];

pub fn parts() -> impl Iterator<Item = &'static Part> {
    GROUPS.iter().flat_map(|g| g.parts)
}

pub fn part(key: &str) -> Option<&'static Part> {
    parts().find(|p| p.key == key)
}

impl Part {
    pub fn get(&self, f: &Fx) -> f32 {
        *(self.of)(&mut f.clone())
    }
}

impl Fx {
    /// Whether the voice has to be taken apart, which is what costs time.
    pub fn shifts(&self) -> bool {
        self.pitch.abs() > 0.02 || self.body.abs() > 0.02 || (self.melody - 1.0).abs() > 0.01 || self.wobble > 0.01 || (self.follow && self.robot > 0.001)
    }

    /// Goes part of the way to other settings.
    pub fn approach(&mut self, to: &Fx, k: f32) {
        let k = k.min(1.0);
        macro_rules! go { ($($f:ident)*) => { $(
            let d = to.$f - self.$f;
            self.$f = if d.abs() < 1e-3 * to.$f.abs().max(1.0) { to.$f } else { self.$f + d * k };
        )* } }
        go!(pitch body melody note wobble wobble_hz robot whisper ring ring_hz crush drive low_cut high_cut shake shake_hz chorus echo echo_ms echo_back room room_size level_db);
        (self.carrier, self.follow) = (to.carrier, to.follow);
    }

    /// Whatever a file or another device says, it stays within what the sliders
    /// can do.
    pub fn tidy(&mut self) {
        let usual = Self::default();
        for p in parts() {
            let v = (p.of)(self);
            *v = if v.is_finite() { v.clamp(*p.range.start(), *p.range.end()) } else { p.get(&usual) };
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disguise {
    pub id: DisguiseId,
    pub name: String,
    pub icon: String,
    pub color: [u8; 3],
    pub fx: Fx,
}

impl Default for Disguise {
    fn default() -> Self {
        Self { id: 0, name: "New voice".into(), icon: "mask".into(), color: COLORS[5], fx: Fx::default() }
    }
}

/// What a mic wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Worn {
    pub on: bool,
    pub id: DisguiseId,
}

impl Default for Worn {
    fn default() -> Self {
        Self { on: false, id: 1 }
    }
}

/// Never changed by anyone. To change one, make a copy.
pub static READY: LazyLock<Vec<Disguise>> = LazyLock::new(|| {
    let f = Fx::default;
    let list = [
        (1, "Deep", "mountains", 4, Fx { pitch: -5.0, body: -2.5, ..f() }),
        (2, "Giant", "bomb", 0, Fx { pitch: -8.0, body: -4.5, drive: 0.06, room: 0.07, room_size: 0.7, level_db: 1.0, ..f() }),
        (3, "High", "bird", 2, Fx { pitch: 5.0, body: 2.2, ..f() }),
        (4, "Child", "baby", 3, Fx { pitch: 8.0, body: 4.5, melody: 1.15, ..f() }),
        (5, "Helium", "confetti", 6, Fx { pitch: 4.0, body: 6.5, melody: 1.1, ..f() }),
        (6, "Tiny", "rabbit", 7, Fx { pitch: 12.0, body: 5.5, ..f() }),
        (7, "Robot", "robot", 1, Fx { robot: 1.0, note: 98.0, high_cut: 12_000.0, level_db: 1.0, ..f() }),
        (8, "Robot choir", "users", 5, Fx { robot: 1.0, carrier: Carrier::Chord, note: 131.0, chorus: 0.45, room: 0.15, level_db: 1.3, ..f() }),
        (9, "Monotone", "metronome", 11, Fx { melody: 0.0, note: 110.0, ..f() }),
        (10, "Metal", "knife", 11, Fx { ring: 0.75, ring_hz: 58.0, body: -1.0, drive: 0.1, level_db: 2.2, ..f() }),
        (11, "Alien", "alien", 8, Fx { pitch: 4.0, body: -3.5, wobble: 1.4, wobble_hz: 6.5, ring: 0.22, ring_hz: 340.0, chorus: 0.4, level_db: 3.7, ..f() }),
        (12, "Monster", "skull", 9, Fx { pitch: -10.0, body: -3.0, drive: 0.28, shake: 0.22, shake_hz: 27.0, chorus: 0.12, level_db: 2.0, ..f() }),
        (13, "Ghost", "ghost", 5, Fx { pitch: 2.0, whisper: 0.35, wobble: 0.7, wobble_hz: 3.2, echo: 0.16, echo_ms: 330.0, room: 0.32, room_size: 0.8, level_db: 4.0, ..f() }),
        (14, "Whisper", "wind", 10, Fx { whisper: 1.0, level_db: -1.0, ..f() }),
        (15, "Phone", "phone", 1, Fx { low_cut: 380.0, high_cut: 3200.0, drive: 0.12, level_db: 2.5, ..f() }),
        (16, "Two-way radio", "radio", 3, Fx { low_cut: 550.0, high_cut: 2700.0, drive: 0.35, crush: 0.2, level_db: 5.0, ..f() }),
        (17, "Megaphone", "megaphone", 0, Fx { low_cut: 480.0, high_cut: 4200.0, drive: 0.4, echo: 0.12, echo_ms: 120.0, echo_back: 0.25, level_db: 3.7, ..f() }),
        (18, "Old game", "game", 4, Fx { crush: 0.62, high_cut: 6000.0, melody: 0.7, ..f() }),
        (19, "Cathedral", "church", 9, Fx { room: 0.42, room_size: 0.85, echo: 0.06, echo_ms: 190.0, level_db: 1.7, ..f() }),
        (20, "Crowd", "users", 2, Fx { chorus: 1.0, body: 0.6, room: 0.12, room_size: 0.4, ..f() }),
    ];
    list.into_iter().map(|(id, name, icon, color, fx)| Disguise { id, name: name.into(), icon: icon.into(), color: COLORS[color % COLORS.len()], fx }).collect()
});

pub fn ready(id: DisguiseId) -> Option<&'static Disguise> {
    READY.iter().find(|d| d.id == id)
}

/// Takes out what a settings file must not contain.
pub fn tidy(own: &mut Vec<Disguise>) {
    let mut used = Vec::new();
    own.retain(|d| {
        let fresh = d.id >= OWN && d.id < u32::MAX - 1 && !used.contains(&d.id);
        used.push(d.id);
        fresh
    });
    own.truncate(MAX_OWN);
    for d in own {
        d.fx.tidy();
        d.name = short(&d.name);
    }
}

fn short(name: &str) -> String {
    let s: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.trim().is_empty() { "Voice".into() } else { s }
}

const MARK: &str = "SiR Audio voice";

/// A voice as text, to give to someone else.
pub fn export(d: &Disguise) -> String {
    let mut v = serde_json::json!({ "kind": MARK, "name": d.name, "icon": d.icon, "color": d.color });
    v["fx"] = serde_json::to_value(&d.fx).unwrap_or_default();
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The other way round, from anyone.
pub fn import(text: &str) -> Option<Disguise> {
    if text.len() > 20_000 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    if v.get("kind")?.as_str()? != MARK {
        return None;
    }
    let mut d: Disguise = serde_json::from_value(serde_json::json!({ "name": v.get("name")?, "icon": v.get("icon")?, "color": v.get("color")?, "fx": v.get("fx")? })).ok()?;
    d.fx.tidy();
    d.name = short(&d.name);
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_come_along_are_sound() {
        assert!(READY.len() >= 12);
        for (i, d) in READY.iter().enumerate() {
            assert_eq!(d.id as usize, i + 1);
            let mut fx = d.fx.clone();
            fx.tidy();
            assert_eq!(fx, d.fx, "{} is out of range", d.name);
            assert_ne!(fx, Fx::default(), "{} does nothing", d.name);
            assert!(crate::ui::icons::CHOICES.iter().any(|c| c.0 == d.icon), "{} has no icon", d.name);
        }
    }

    #[test]
    fn every_setting_has_a_slider_and_a_way_there() {
        let mut to = Fx::default();
        for p in parts() {
            *(p.of)(&mut to) = *p.range.end();
        }
        let json = serde_json::to_value(&to).unwrap();
        assert_eq!(json.as_object().unwrap().len(), parts().count() + 2, "carrier and follow are no sliders");
        let mut f = Fx::default();
        for _ in 0..400 {
            f.approach(&to, 0.1);
        }
        assert_eq!(f, to);
    }

    #[test]
    fn a_voice_travels_as_text() {
        let d = READY[3].clone();
        let back = import(&export(&d)).unwrap();
        assert_eq!((back.name, back.icon, back.color, back.fx), (d.name, d.icon, d.color, d.fx));
        assert!(import("{}").is_none() && import("nonsense").is_none());
        let wild = export(&READY[0]).replace("-5.0", "-5e30");
        assert_eq!(import(&wild).unwrap().fx.pitch, -24.0);
    }

    #[test]
    fn nobody_can_replace_those_that_come_along() {
        let own = |id| Disguise { id, name: "\u{7}".into(), ..Default::default() };
        let mut list = vec![own(1), own(OWN), own(OWN), own(OWN + 1)];
        tidy(&mut list);
        assert_eq!(list.iter().map(|d| d.id).collect::<Vec<_>>(), [OWN, OWN + 1]);
        assert_eq!(list[0].name, "Voice");
    }
}

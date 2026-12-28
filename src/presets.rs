use crate::params::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Game,
    Chat,
    Media,
    Mic,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub kind: Kind,
    pub eq: Eq,
}

/// Gains for the ten standard bands, 31 Hz to 16 kHz.
type Gains = [f32; BANDS];

const BUILT_IN: &[(Kind, &str, Gains)] = &[
    (Kind::Game, "Footsteps", [-6., -5., -3., 0., 1., 2., 5., 6., 3., 0.]),
    (Kind::Game, "Tactical shooter", [-5., -4., -2., -1., 0., 2., 4., 5., 2., 1.]),
    (Kind::Game, "Battle royale", [-4., -3., -2., 0., 1., 2., 4., 4., 3., 1.]),
    (Kind::Game, "Extraction shooter", [-7., -5., -2., 1., 2., 3., 5., 4., 2., -1.]),
    (Kind::Game, "Tame explosions", [-9., -7., -4., -1., 0., 0., 1., 1., 0., 0.]),
    (Kind::Game, "Racing", [3., 4., 2., 0., -1., 0., 2., 2., 1., 0.]),
    (Kind::Game, "MOBA", [0., 1., 0., -1., 0., 2., 3., 2., 1., 0.]),
    (Kind::Game, "Story and atmosphere", [3., 3., 2., 0., -1., 0., 1., 2., 3., 3.]),
    (Kind::Game, "Horror", [4., 3., 1., 0., 0., 1., 2., 3., 4., 3.]),
    (Kind::Media, "Bass boost", [6., 5., 3., 1., 0., 0., 0., 0., 0., 0.]),
    (Kind::Media, "Music, lively", [4., 3., 1., -1., -2., -1., 1., 2., 3., 4.]),
    (Kind::Media, "Film", [4., 3., 1., 0., 0., 2., 2., 1., 1., 1.]),
    (Kind::Media, "Podcast", [-8., -5., -1., 0., 1., 2., 3., 2., 0., -2.]),
    (Kind::Media, "Late night", [-8., -6., -3., 0., 1., 2., 2., 1., 0., -1.]),
    (Kind::Chat, "Clear voices", [-10., -6., -2., -1., 0., 2., 4., 3., 1., 0.]),
    (Kind::Chat, "Warm voices", [-6., -2., 2., 2., 0., 0., 1., 1., -1., -2.]),
    (Kind::Chat, "Less harsh", [-4., -2., 0., 1., 1., 0., -2., -4., -4., -3.]),
    (Kind::Mic, "Broadcast", [-12., -4., 3., 1., -2., 0., 2., 3., 2., 1.]),
    (Kind::Mic, "Clarity", [-12., -8., -2., -2., -1., 1., 3., 4., 2., 1.]),
    (Kind::Mic, "Deep", [-6., 2., 4., 2., -1., -1., 1., 2., 0., -1.]),
    (Kind::Mic, "Less sibilance", [-12., -6., 0., 0., 0., 1., 1., -2., -5., -3.]),
];

impl Kind {
    pub fn is_mic(self) -> bool {
        self == Self::Mic
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "Games",
            Self::Chat => "Voices",
            Self::Media => "Music and film",
            Self::Mic => "Your mic",
        }
    }
}

/// Built-in presets for this kind of channel, "Flat" first.
pub fn built_in(kind: Kind) -> Vec<Preset> {
    let flat = Preset { name: "Flat".into(), kind, eq: Eq::default() };
    let rest = BUILT_IN.iter().filter(|p| p.0 == kind).map(|(_, name, gains)| {
        let mut eq = Eq { preset: name.to_string(), ..Default::default() };
        for (b, g) in eq.bands.iter_mut().zip(gains) {
            b.gain = *g;
        }
        Preset { name: name.to_string(), kind, eq }
    });
    std::iter::once(flat).chain(rest).collect()
}

/// Compact text for sharing a preset through the clipboard.
pub fn to_text(p: &Preset) -> String {
    serde_json::to_string(p).unwrap_or_default()
}

pub fn from_text(s: &str, kind: Kind) -> Option<Preset> {
    let mut p: Preset = serde_json::from_str(s.trim()).ok()?;
    let ok = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
    let good = p.eq.bands.iter().all(|b| ok(b.freq, 20.0, 20_000.0) && ok(b.gain, -18.0, 18.0) && ok(b.q, 0.1, 20.0))
        && [p.eq.bass, p.eq.voice, p.eq.treble].iter().all(|v| ok(*v, -12.0, 12.0));
    if !good || p.name.trim().is_empty() {
        return None;
    }
    p.name = p.name.trim().chars().take(40).collect();
    p.kind = kind;
    p.eq.preset = p.name.clone();
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_round_trips_and_rejects_junk() {
        let p = built_in(Kind::Game).remove(1);
        assert_eq!(from_text(&to_text(&p), Kind::Game), Some(p.clone()));
        assert_eq!(from_text("hello", Kind::Game), None);
        let mut bad = p;
        bad.eq.bands[0].gain = 900.0;
        assert_eq!(from_text(&to_text(&bad), Kind::Game), None);
    }
}

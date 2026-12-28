//! Every setting the user can change. This is what gets saved to disk and what
//! the audio engine reads.
use serde::{Deserialize, Serialize};

pub const CHANNELS: usize = 4;
pub const BANDS: usize = 10;
pub const CHANNEL_NAMES: [&str; CHANNELS] = ["Game", "Chat", "Media", "Aux"];
pub const GAME: usize = 0;
pub const CHAT: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BandKind {
    Peak,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    Notch,
}

impl BandKind {
    pub const ALL: [Self; 6] =
        [Self::Peak, Self::LowShelf, Self::HighShelf, Self::LowCut, Self::HighCut, Self::Notch];

    pub fn label(self) -> &'static str {
        match self {
            Self::Peak => "Peak",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::LowCut => "Low cut",
            Self::HighCut => "High cut",
            Self::Notch => "Notch",
        }
    }

    pub fn has_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub on: bool,
    pub kind: BandKind,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub on: bool,
    pub bands: [Band; BANDS],
    pub bass: f32,
    pub voice: f32,
    pub treble: f32,
    pub preset: String,
}

pub const DEFAULT_FREQS: [f32; BANDS] =
    [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

impl Default for Eq {
    fn default() -> Self {
        let mut bands = DEFAULT_FREQS
            .map(|freq| Band { on: true, kind: BandKind::Peak, freq, gain: 0.0, q: 1.0 });
        bands[0].kind = BandKind::LowShelf;
        bands[0].q = 0.7;
        bands[BANDS - 1].kind = BandKind::HighShelf;
        bands[BANDS - 1].q = 0.7;
        Self { on: true, bands, bass: 0.0, voice: 0.0, treble: 0.0, preset: "Flat".into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spatial {
    pub on: bool,
    /// 0 = performance (dry, precise), 1 = immersive (wide, enveloping)
    pub immersion: f32,
    /// 0 = speakers close to the head, 1 = far away
    pub distance: f32,
}

impl Default for Spatial {
    fn default() -> Self {
        Self { on: false, immersion: 0.5, distance: 0.4 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Smart {
    pub on: bool,
    /// 0 quiet, 1 balanced, 2 loud
    pub mode: u8,
}

impl Default for Smart {
    fn default() -> Self {
        Self { on: false, mode: 1 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Toggle {
    pub on: bool,
    pub amount: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub on: bool,
    pub auto: bool,
    pub threshold_db: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Self { on: false, auto: true, threshold_db: -45.0 }
    }
}

/// Position of one source in one mix.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fader {
    pub level: f32,
    pub mute: bool,
}

impl Default for Fader {
    fn default() -> Self {
        Self { level: 1.0, mute: false }
    }
}

impl Fader {
    pub fn gain(self) -> f32 {
        if self.mute { 0.0 } else { self.level * self.level }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    /// What you hear.
    pub monitor: Fader,
    /// What your stream hears.
    pub stream: Fader,
    pub eq: Eq,
    pub spatial: Spatial,
    pub boost_db: f32,
    pub smart: Smart,
    pub denoise: Toggle,
    pub gate: Gate,
    pub compressor: Toggle,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            monitor: Fader::default(),
            stream: Fader::default(),
            eq: Eq::default(),
            spatial: Spatial::default(),
            boost_db: 0.0,
            smart: Smart::default(),
            denoise: Toggle { on: false, amount: 0.8 },
            gate: Gate::default(),
            compressor: Toggle { on: false, amount: 0.4 },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mic {
    /// Level sent to other apps through the virtual mic.
    pub out: Fader,
    /// Level sent to the stream mix.
    pub stream: Fader,
    /// Hearing yourself.
    pub sidetone: Toggle,
    pub gain_db: f32,
    /// Remove the whine that USB microphones pick up.
    pub dewhine: bool,
    pub eq: Eq,
    pub gate: Gate,
    pub denoise: Toggle,
    /// Steady noise such as fans.
    pub background: Toggle,
    /// Short noise such as key presses.
    pub impact: Toggle,
    pub compressor: Toggle,
    pub smart: Smart,
}

impl Default for Mic {
    fn default() -> Self {
        Self {
            out: Fader::default(),
            stream: Fader::default(),
            sidetone: Toggle { on: false, amount: 0.5 },
            gain_db: 0.0,
            dewhine: true,
            eq: Eq::default(),
            gate: Gate::default(),
            denoise: Toggle { on: true, amount: 0.8 },
            background: Toggle { on: false, amount: 0.4 },
            impact: Toggle { on: false, amount: 0.4 },
            compressor: Toggle { on: false, amount: 0.4 },
            smart: Smart::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub master: Fader,
    pub stream_master: Fader,
    pub streamer_mode: bool,
    /// -1 = game only, 0 = both, 1 = chat only
    pub chatmix: f32,
    pub strips: [Strip; CHANNELS],
    pub mic: Mic,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            master: Fader::default(),
            stream_master: Fader::default(),
            streamer_mode: false,
            chatmix: 0.0,
            strips: std::array::from_fn(|_| Strip::default()),
            mic: Mic::default(),
        }
    }
}

/// How much ChatMix turns a channel down.
pub fn chatmix_gain(chatmix: f32, channel: usize) -> f32 {
    let g = match channel {
        GAME => 1.0 - chatmix.max(0.0),
        CHAT => 1.0 + chatmix.min(0.0),
        _ => 1.0,
    };
    g * g
}

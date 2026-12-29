//! Every setting the user can change. This is what gets saved to disk and what
//! the audio engine reads.
use serde::{Deserialize, Serialize};

pub const BANDS: usize = 10;

/// Never reused, so that shortcuts, app rules and sound devices keep pointing
/// at the right channel through renames and reordering.
pub type ChannelId = u32;
pub const GAME: ChannelId = 0;
pub const CHAT: ChannelId = 1;
pub const MEDIA: ChannelId = 2;
pub const AUX: ChannelId = 3;
/// Stands for the mic where a channel id is expected.
pub const MIC: ChannelId = u32::MAX;
pub const MAX_CHANNELS: usize = 48;

/// How far each setting goes, in the window and on the dashboard.
pub mod range {
    use std::ops::RangeInclusive;
    type R = RangeInclusive<f32>;
    pub const PART: R = 0.0..=1.0;
    pub const FREQ: R = 20.0..=20_000.0;
    /// Of one band, up and down.
    pub const BAND: R = -18.0..=18.0;
    pub const WIDTH: R = 0.2..=12.0;
    /// Bass, voice and treble.
    pub const QUICK: R = -12.0..=12.0;
    pub const BOOST: R = 0.0..=12.0;
    pub const GAIN: R = -20.0..=20.0;
    pub const OPENS_AT: R = -80.0..=0.0;
    pub const ATTACK: R = 1.0..=50.0;
    pub const HOLD: R = 0.0..=1000.0;
    pub const RELEASE: R = 10.0..=1000.0;
    pub const STAY_OPEN: R = 50.0..=1500.0;
    /// Seconds the volume display stays.
    pub const STAYS: R = 0.5..=10.0;
}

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
    /// How fast it opens and closes, and how long it waits in between.
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Self { on: false, auto: true, threshold_db: -45.0, attack_ms: 2.0, hold_ms: 200.0, release_ms: 50.0 }
    }
}

/// The networks that clean up your voice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Engine {
    /// DeepFilterNet: removes key clicks too.
    #[default]
    Strong,
    /// RNNoise: quicker and lighter.
    Light,
}

impl<'de> Deserialize<'de> for Engine {
    /// Anything unknown is the default, not a reason to refuse the whole file.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(if v.as_str() == Some("Light") { Self::Light } else { Self::Strong })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Denoise {
    pub on: bool,
    /// At 1 nothing of the original sound is left in.
    pub amount: f32,
    pub engine: Engine,
    /// A second pass for what the first one leaves of steady noise.
    pub cleanup: bool,
    /// How sure it has to be that someone speaks; 0 leaves the mic open.
    pub voice: f32,
    /// How long the mic stays open after the last word.
    pub hold_ms: f32,
}

impl Default for Denoise {
    fn default() -> Self {
        Self { on: true, amount: 1.0, engine: Engine::Strong, cleanup: true, voice: 0.25, hold_ms: 400.0 }
    }
}

impl Denoise {
    pub const PRESETS: [(&'static str, Self); 4] = {
        const fn p(engine: Engine, cleanup: bool, voice: f32, hold_ms: f32) -> Denoise {
            Denoise { on: true, amount: 1.0, engine, cleanup, voice, hold_ms }
        }
        [
            ("Light", p(Engine::Light, false, 0.0, 400.0)),
            ("Natural", p(Engine::Strong, false, 0.0, 400.0)),
            ("Balanced", p(Engine::Strong, true, 0.25, 400.0)),
            ("Aggressive", p(Engine::Strong, true, 0.5, 200.0)),
        ]
    };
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
    pub eq: Eq,
    pub gate: Gate,
    pub denoise: Denoise,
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
            eq: Eq::default(),
            gate: Gate::default(),
            denoise: Denoise::default(),
            background: Toggle { on: false, amount: 0.4 },
            impact: Toggle { on: false, amount: 0.4 },
            compressor: Toggle { on: false, amount: 0.4 },
            smart: Smart::default(),
        }
    }
}

/// Which end of ChatMix a channel belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    #[default]
    None,
    Left,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    /// A key from `ui::icons`.
    pub icon: String,
    pub color: [u8; 3],
    pub side: Side,
    pub strip: Strip,
}

impl Channel {
    fn new(id: ChannelId, name: &str, icon: &str, color: [u8; 3], side: Side) -> Self {
        Self { id, name: name.into(), icon: icon.into(), color, side, strip: Strip::default() }
    }
}

/// Colours offered for channels. New ones take the first that isn't in use.
pub const COLORS: [[u8; 3]; 12] = [
    [255, 138, 76],
    [84, 160, 255],
    [190, 124, 255],
    [72, 207, 160],
    [255, 196, 72],
    [255, 105, 140],
    [70, 205, 226],
    [160, 210, 80],
    [124, 134, 255],
    [240, 120, 214],
    [214, 164, 118],
    [158, 176, 200],
];

/// Icon and colour of the mic and of Master. `None` is what the theme gives them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub icon: Option<String>,
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub master: Fader,
    pub stream_master: Fader,
    pub streamer_mode: bool,
    /// -1 = only the left side, 0 = both, 1 = only the right side
    pub chatmix: f32,
    pub channels: Vec<Channel>,
    pub next_id: ChannelId,
    pub mic: Mic,
    pub mic_mark: Mark,
    pub master_mark: Mark,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            master: Fader::default(),
            stream_master: Fader::default(),
            streamer_mode: false,
            chatmix: 0.0,
            channels: vec![
                Channel::new(GAME, "Game", "game", COLORS[0], Side::Left),
                Channel::new(CHAT, "Chat", "chat", COLORS[1], Side::Right),
                Channel::new(MEDIA, "Media", "music", COLORS[2], Side::None),
                Channel::new(AUX, "Aux", "aux", COLORS[3], Side::None),
            ],
            next_id: 4,
            mic: Mic::default(),
            mic_mark: Mark::default(),
            master_mark: Mark::default(),
        }
    }
}

impl Params {
    pub fn channel(&self, id: ChannelId) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    pub fn channel_mut(&mut self, id: ChannelId) -> Option<&mut Channel> {
        self.channels.iter_mut().find(|c| c.id == id)
    }

    fn take_id(&mut self) -> ChannelId {
        // Holds even if a hand-edited file has the counter wrong.
        let id = self.channels.iter().map(|c| c.id + 1).max().unwrap_or(0).max(self.next_id);
        self.next_id = id + 1;
        id
    }

    fn free_name(&self, wanted: &str) -> String {
        let taken = |n: &str| self.channels.iter().any(|c| c.name.eq_ignore_ascii_case(n));
        if !taken(wanted) {
            return wanted.into();
        }
        (2..).map(|n| format!("{wanted} {n}")).find(|n| !taken(n)).unwrap_or_default()
    }

    pub fn add_channel(&mut self) -> Option<ChannelId> {
        if self.channels.len() >= MAX_CHANNELS {
            return None;
        }
        let id = self.take_id();
        let uses = |c: &[u8; 3]| self.channels.iter().filter(|x| x.color == *c).count();
        let color = COLORS.into_iter().min_by_key(uses).unwrap_or(COLORS[0]);
        let name = self.free_name("New channel");
        self.channels.push(Channel::new(id, &name, "wave", color, Side::None));
        Some(id)
    }

    /// A copy with all settings, placed right after the original.
    pub fn duplicate(&mut self, id: ChannelId) -> Option<ChannelId> {
        let at = self.channels.iter().position(|c| c.id == id)?;
        if self.channels.len() >= MAX_CHANNELS {
            return None;
        }
        let mut copy = self.channels[at].clone();
        copy.id = self.take_id();
        copy.name = self.free_name(&copy.name);
        let new = copy.id;
        self.channels.insert(at + 1, copy);
        Some(new)
    }

    /// Moves a channel so that it ends up at position `to` among the others.
    pub fn move_channel(&mut self, id: ChannelId, to: usize) {
        if let Some(from) = self.channels.iter().position(|c| c.id == id) {
            let c = self.channels.remove(from);
            self.channels.insert(to.min(self.channels.len()), c);
        }
    }
}

/// How much ChatMix turns a channel down.
pub fn chatmix_gain(chatmix: f32, side: Side) -> f32 {
    let g = match side {
        Side::Left => 1.0 - chatmix.max(0.0),
        Side::Right => 1.0 + chatmix.min(0.0),
        Side::None => 1.0,
    };
    g * g
}

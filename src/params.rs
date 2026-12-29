//! Every setting the user can change. This is what gets saved to disk and what
//! the audio engine reads.
use crate::config::{DeviceRef, Target};
use crate::disguises::{self, Disguise, DisguiseId, Worn};
use crate::kept::Kept;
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
/// Microphones besides SiR Mic, and what one of them can be mixed from.
pub const MAX_MICS: usize = 8;
pub const MAX_FEEDS: usize = 6;

/// How far each setting goes, in the window and on the dashboard.
pub mod range {
    use std::ops::RangeInclusive;
    type R = RangeInclusive<f32>;
    pub const PART: R = 0.0..=1.0;
    pub const FREQ: R = 20.0..=20_000.0;
    /// The same with 32 bands.
    pub const WIDE_FREQ: R = 16.0..=20_000.0;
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
    /// Of the mode in use.
    pub preset: String,
    /// 32 bands instead of the ten above. Each mode keeps its own curve.
    pub advanced: bool,
    /// Made from the ten when they are first asked for.
    pub wide: Option<Box<[Band; WIDE]>>,
    /// The preset of the mode that isn't in use.
    pub other_preset: String,
    /// Turns everything down by as much as the highest point is up.
    pub room: bool,
}

/// Bands in the advanced equalizer: the usual third octaves, 16 Hz to 20 kHz.
pub const WIDE: usize = 32;
pub const WIDE_FREQS: [f32; WIDE] = [
    16.0, 20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0,
    630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10_000.0, 12_500.0, 16_000.0, 20_000.0,
];
pub const WIDE_Q: f32 = 2.6;

pub fn wide_flat() -> Box<[Band; WIDE]> {
    let mut w = WIDE_FREQS.map(|freq| Band { on: true, kind: BandKind::Peak, freq, gain: 0.0, q: WIDE_Q });
    // Everything above the last one goes along with it.
    (w[WIDE - 1].kind, w[WIDE - 1].q) = (BandKind::HighShelf, 0.7);
    Box::new(w)
}

impl Eq {
    /// The bands of the mode in use.
    pub fn active(&self) -> &[Band] {
        match &self.wide {
            Some(w) if self.advanced => &w[..],
            _ => &self.bands,
        }
    }

    pub fn active_mut(&mut self) -> &mut [Band] {
        match &mut self.wide {
            Some(w) if self.advanced => &mut w[..],
            _ => &mut self.bands,
        }
    }

    /// Changes the mode. The first time, the 32 bands take over the sound of the
    /// ten; after that each has its own curve.
    pub fn choose(&mut self, advanced: bool) {
        if self.advanced == advanced {
            return;
        }
        if advanced && self.wide.is_none() {
            self.wide = Some(crate::dsp::eq::widened(self));
            self.other_preset = self.preset.clone();
        } else {
            std::mem::swap(&mut self.preset, &mut self.other_preset);
        }
        self.advanced = advanced;
    }

    /// The 32 bands once more from the ten.
    pub fn widen_again(&mut self) {
        self.wide = Some(crate::dsp::eq::widened(self));
        self.preset = self.other_preset.clone();
    }

    /// Takes over a preset, in the mode it was made in. The curve of the other
    /// mode stays, and so does making room.
    pub fn load(&mut self, from: Eq) {
        if self.advanced != from.advanced {
            std::mem::swap(&mut self.preset, &mut self.other_preset);
        }
        (self.on, self.preset, self.advanced) = (from.on, from.preset, from.advanced);
        if from.advanced {
            self.wide = Some(from.wide.unwrap_or_else(wide_flat));
        } else {
            (self.bands, self.bass, self.voice, self.treble) = (from.bands, from.bass, from.voice, from.treble);
        }
    }

    /// Flattens the mode in use.
    pub fn flatten(&mut self) {
        if self.advanced {
            self.wide = Some(wide_flat());
        } else {
            let usual = Eq::default();
            (self.bands, self.bass, self.voice, self.treble) = (usual.bands, 0.0, 0.0, 0.0);
        }
        self.preset = "Flat".into();
    }

    fn tidy(&mut self) {
        let good = |b: &Band| b.freq.is_finite() && b.gain.is_finite() && b.q.is_finite();
        self.advanced &= self.wide.as_ref().is_some_and(|w| w.iter().all(good));
    }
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
        Self { on: true, bands, bass: 0.0, voice: 0.0, treble: 0.0, preset: "Flat".into(), advanced: false, wide: None, other_preset: "Flat".into(), room: false }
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
    /// Fills the holes that loud key presses tear into a voice.
    pub smooth: bool,
}

impl Default for Denoise {
    fn default() -> Self {
        Self { on: true, amount: 1.0, engine: Engine::Strong, cleanup: true, voice: 0.25, hold_ms: 400.0, smooth: true }
    }
}

impl Denoise {
    pub const PRESETS: [(&'static str, Self); 4] = {
        const fn p(engine: Engine, cleanup: bool, voice: f32, hold_ms: f32) -> Denoise {
            Denoise { on: true, amount: 1.0, engine, cleanup, voice, hold_ms, smooth: true }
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
    /// The voice changer.
    pub worn: Worn,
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
            worn: Worn::default(),
        }
    }
}

/// Where an added mic gets sound from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// SiR Mic, just as apps hear it, but without the soundboard.
    Sir,
    /// The microphone you speak into, untouched.
    Raw,
    /// What apps play into this mic's own output: a voice changer, usually.
    Own,
    /// Another added mic, as apps hear it.
    Mic(ChannelId),
    /// Any other microphone, or a voice changer's own.
    Device(DeviceRef),
}

impl Source {
    /// A number that stands for it where comparing names would take too long.
    pub fn key(&self) -> u64 {
        match self {
            Self::Sir => 0,
            Self::Raw => 1,
            Self::Own => 2,
            Self::Mic(id) => 1 << 32 | *id as u64,
            Self::Device(d) => d.id.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3)) | 1 << 63,
        }
    }

    /// Comes with noise cancellation of its own, so it is never done twice.
    pub fn treated(&self) -> bool {
        matches!(self, Self::Sir | Self::Mic(_))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub from: Source,
    #[serde(default)]
    pub level: Fader,
}

impl Feed {
    pub fn new(from: Source) -> Self {
        Self { from, level: Fader::default() }
    }
}

/// A microphone that was added: "SiR" and its name in Windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// Counted together with the channels, so no two things share one.
    pub id: ChannelId,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: [u8; 3],
    #[serde(default)]
    pub feeds: Vec<Feed>,
    /// The same effects as SiR Mic has.
    #[serde(default)]
    pub mic: Mic,
    /// Made for a voice changer, so its page says how to set that up.
    #[serde(default)]
    pub changer: bool,
}

impl Voice {
    /// Has an output in Windows for a voice changer to play into.
    pub fn has_own(&self) -> bool {
        self.feeds.iter().any(|f| f.from == Source::Own)
    }
}

impl Mic {
    /// Everything off, and not in the stream mix: SiR Mic is there already.
    pub fn plain() -> Self {
        Self { denoise: Denoise { on: false, ..Default::default() }, stream: Fader { mute: true, ..Default::default() }, ..Default::default() }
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
    /// Added mics.
    pub voices: Vec<Voice>,
    pub next_id: ChannelId,
    pub mic: Mic,
    pub mic_mark: Mark,
    pub master_mark: Mark,
    /// Voices that people made themselves.
    pub disguises: Kept<Vec<Disguise>>,
    /// Where the strips are in the mixer, from left to right, once one was
    /// moved. See `strips`.
    #[serde(deserialize_with = "whatever_fits")]
    pub order: Kept<Vec<Target>>,
}

/// Leaves out what this version doesn't know.
fn whatever_fits<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Kept<Vec<Target>>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(d).unwrap_or_default();
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect::<Vec<_>>().into())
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
            voices: Vec::new(),
            next_id: 4,
            mic: Mic::default(),
            mic_mark: Mark::default(),
            master_mark: Mark::default(),
            disguises: Kept::default(),
            order: Kept::default(),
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
        let id = self.channels.iter().map(|c| c.id).chain(self.voices.iter().map(|v| v.id)).map(|id| id + 1).max().unwrap_or(0).max(self.next_id);
        self.next_id = id + 1;
        id
    }

    fn free_name(&self, wanted: &str) -> String {
        let names = || self.channels.iter().map(|c| c.name.as_str()).chain(self.voices.iter().map(|v| v.name.as_str())).chain(["Mic", "Stream"]);
        let taken = |n: &str| names().any(|c| c.trim().eq_ignore_ascii_case(n));
        if !taken(wanted) {
            return wanted.into();
        }
        (2..).map(|n| format!("{wanted} {n}")).find(|n| !taken(n)).unwrap_or_default()
    }

    fn free_color(&self) -> [u8; 3] {
        let uses = |c: &[u8; 3]| self.channels.iter().map(|x| x.color).chain(self.voices.iter().map(|x| x.color)).filter(|x| x == c).count();
        COLORS.into_iter().min_by_key(uses).unwrap_or(COLORS[0])
    }

    pub fn voice(&self, id: ChannelId) -> Option<&Voice> {
        self.voices.iter().find(|v| v.id == id)
    }

    pub fn voice_mut(&mut self, id: ChannelId) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.id == id)
    }

    /// A mic that passes on SiR Mic until something else is chosen.
    pub fn add_voice(&mut self, name: &str, from: Source) -> Option<ChannelId> {
        if self.voices.len() >= MAX_MICS {
            return None;
        }
        let id = self.take_id();
        let voice = Voice { id, name: self.free_name(name), icon: "voice".into(), color: self.free_color(), feeds: vec![Feed::new(from)], mic: Mic::plain(), changer: false };
        self.voices.push(voice);
        Some(id)
    }

    pub fn duplicate_voice(&mut self, id: ChannelId) -> Option<ChannelId> {
        let at = self.voices.iter().position(|v| v.id == id)?;
        if self.voices.len() >= MAX_MICS {
            return None;
        }
        let mut copy = self.voices[at].clone();
        copy.id = self.take_id();
        copy.name = self.free_name(&copy.name);
        let new = copy.id;
        self.voices.insert(at + 1, copy);
        Some(new)
    }

    /// Everything in the mixer, from left to right: channels, added mics, the mic
    /// and Master, unless they were moved. Channels stay in the order of
    /// `channels` among themselves, and added mics in that of `voices`.
    pub fn strips(&self) -> Vec<Target> {
        let mut all: Vec<Target> = Vec::new();
        for t in self.order.iter().copied().chain([Target::Mic, Target::Master]) {
            let there = match t {
                Target::Channel(id) => self.channel(id).is_some(),
                Target::Voice(id) => self.voice(id).is_some(),
                Target::Mic | Target::Master => true,
            };
            if there && !all.contains(&t) {
                all.push(t);
            }
        }
        // New ones go after the last of their kind.
        let last = |all: &[Target], kind: fn(&Target) -> bool| all.iter().rposition(kind).map(|i| i + 1);
        let channel: fn(&Target) -> bool = |t| matches!(t, Target::Channel(_));
        let voice: fn(&Target) -> bool = |t| matches!(t, Target::Voice(_));
        for t in self.channels.iter().map(|c| Target::Channel(c.id)) {
            if !all.contains(&t) {
                all.insert(last(&all, channel).unwrap_or(0), t);
            }
        }
        for t in self.voices.iter().map(|v| Target::Voice(v.id)) {
            if !all.contains(&t) {
                let mic = all.iter().position(|t| *t == Target::Mic).unwrap_or(0);
                all.insert(last(&all, voice).unwrap_or(mic), t);
            }
        }
        let (mut channels, mut voices) = (self.channels.iter(), self.voices.iter());
        for t in &mut all {
            match t {
                Target::Channel(id) => *id = channels.next().map_or(*id, |c| c.id),
                Target::Voice(id) => *id = voices.next().map_or(*id, |v| v.id),
                Target::Mic | Target::Master => {}
            }
        }
        all
    }

    /// Moves a strip so that it ends up at position `to` among all of them.
    pub fn move_strip(&mut self, what: Target, to: usize) {
        let mut all = self.strips();
        let Some(from) = all.iter().position(|t| *t == what) else { return };
        all.remove(from);
        all.insert(to.min(all.len()), what);
        let place = |t: Target| all.iter().position(|a| *a == t);
        self.channels.sort_by_key(|c| place(Target::Channel(c.id)));
        self.voices.sort_by_key(|v| place(Target::Voice(v.id)));
        self.order = all.into();
    }

    pub fn move_voice(&mut self, id: ChannelId, to: usize) {
        if let Some(from) = self.voices.iter().position(|v| v.id == id) {
            let v = self.voices.remove(from);
            self.voices.insert(to.min(self.voices.len()), v);
        }
    }

    pub fn disguise(&self, id: DisguiseId) -> Option<&Disguise> {
        disguises::ready(id).or_else(|| self.disguises.iter().find(|d| d.id == id))
    }

    /// A voice of one's own, from a copy of another or from nothing.
    pub fn add_disguise(&mut self, mut d: Disguise) -> Option<DisguiseId> {
        if self.disguises.len() >= disguises::MAX_OWN {
            return None;
        }
        d.id = self.disguises.iter().map(|d| d.id + 1).max().unwrap_or(0).max(disguises::OWN);
        let taken = |n: &str| disguises::READY.iter().chain(self.disguises.iter()).any(|d| d.name.eq_ignore_ascii_case(n));
        if taken(&d.name) {
            let base = d.name.clone();
            d.name = (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap_or_default();
        }
        let id = d.id;
        self.disguises.push(d);
        Some(id)
    }

    pub fn mics_mut(&mut self) -> impl Iterator<Item = &mut Mic> {
        std::iter::once(&mut self.mic).chain(self.voices.iter_mut().map(|v| &mut v.mic))
    }

    /// Mics that wear it go back to the plain voice.
    pub fn remove_disguise(&mut self, id: DisguiseId) {
        self.disguises.retain(|d| d.id != id);
        self.mics_mut().filter(|m| m.worn.id == id).for_each(|m| m.worn = Worn::default());
    }

    /// What a mic wears right now, if anything.
    pub fn wearing(&self, m: &Mic) -> Option<&Disguise> {
        if m.worn.on { self.disguise(m.worn.id) } else { None }
    }

    /// Whether the sound of `from` is part of the mic `id`, directly or through
    /// others. A mic is part of itself.
    pub fn hears(&self, id: ChannelId, from: ChannelId) -> bool {
        let (mut todo, mut seen) = (vec![id], Vec::new());
        while let Some(id) = todo.pop() {
            if id == from {
                return true;
            }
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let feeds = self.voice(id).into_iter().flat_map(|v| &v.feeds);
            todo.extend(feeds.filter_map(|f| if let Source::Mic(id) = f.from { Some(id) } else { None }));
        }
        false
    }

    /// Why a mic can't have this source, if it can't.
    pub fn feed_problem(&self, id: ChannelId, from: &Source) -> Option<&'static str> {
        let v = self.voice(id)?;
        if v.feeds.iter().any(|f| f.from == *from) {
            return Some("That is one of its sources already.");
        }
        if v.feeds.len() >= MAX_FEEDS {
            return Some("A mic can be mixed from six sources at most.");
        }
        match from {
            Source::Mic(other) if self.voice(*other).is_none() => Some("That mic is gone."),
            Source::Mic(other) if self.hears(*other, id) => Some("It would hear itself, in a loop."),
            _ => None,
        }
    }

    pub fn remove_voice(&mut self, id: ChannelId) {
        self.voices.retain(|v| v.id != id);
        for v in &mut self.voices {
            v.feeds.retain(|f| f.from != Source::Mic(id));
        }
    }

    /// Takes out what a settings file must not contain, whoever wrote it.
    pub fn tidy(&mut self) {
        disguises::tidy(&mut self.disguises);
        self.channels.iter_mut().map(|c| &mut c.strip.eq).chain([&mut self.mic.eq]).chain(self.voices.iter_mut().map(|v| &mut v.mic.eq)).for_each(Eq::tidy);
        let mut used: Vec<ChannelId> = self.channels.iter().map(|c| c.id).collect();
        self.voices.retain(|v| {
            let fresh = !used.contains(&v.id) && v.id < MIC - 1;
            used.push(v.id);
            fresh
        });
        self.voices.truncate(MAX_MICS);
        for i in 0..self.voices.len() {
            let (id, feeds) = (self.voices[i].id, std::mem::take(&mut self.voices[i].feeds));
            for f in feeds {
                if self.feed_problem(id, &f.from).is_none() {
                    self.voices[i].feeds.push(f);
                }
            }
        }
    }

    pub fn add_channel(&mut self) -> Option<ChannelId> {
        if self.channels.len() >= MAX_CHANNELS {
            return None;
        }
        let id = self.take_id();
        let color = self.free_color();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mics_have_limits_names_and_no_loops() {
        let mut p = Params::default();
        let ids: Vec<_> = (0..MAX_MICS).map(|_| p.add_voice("Voice", Source::Sir).unwrap()).collect();
        assert!(p.add_voice("Voice", Source::Sir).is_none() && p.duplicate_voice(ids[0]).is_none());
        let mut names: Vec<_> = p.voices.iter().map(|v| v.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), MAX_MICS);
        // A chain through all of them is fine, closing it isn't.
        for w in ids.windows(2) {
            let from = Source::Mic(w[0]);
            assert_eq!(p.feed_problem(w[1], &from), None);
            p.voice_mut(w[1]).unwrap().feeds.push(Feed::new(from));
        }
        for later in &ids {
            assert!(p.feed_problem(ids[0], &Source::Mic(*later)).is_some());
        }
        assert!(p.feed_problem(ids[1], &Source::Sir).unwrap().contains("already"));
        assert_eq!(p.feed_problem(ids[7], &Source::Mic(ids[2])), None);
        // Someone wrote a loop into the file by hand.
        p.voice_mut(ids[0]).unwrap().feeds.push(Feed::new(Source::Mic(ids[7])));
        p.tidy();
        assert!(ids.iter().all(|a| !p.voice(*a).unwrap().feeds.iter().any(|f| matches!(f.from, Source::Mic(b) if p.hears(b, *a)))));
        // Order, copies and removal.
        p.move_voice(ids[7], 0);
        assert_eq!(p.voices[0].id, ids[7]);
        p.remove_voice(ids[3]);
        assert!(p.voices.iter().all(|v| v.feeds.iter().all(|f| f.from != Source::Mic(ids[3]))));
        let copy = p.duplicate_voice(ids[4]).unwrap();
        assert!(p.voice(copy).unwrap().feeds == p.voice(ids[4]).unwrap().feeds && !ids.contains(&copy));
        assert!(p.channel(copy).is_none());
    }

    #[test]
    fn a_new_mic_is_heard_by_nobody_unasked() {
        let mut p = Params::default();
        let id = p.add_voice("Voice", Source::Own).unwrap();
        let v = p.voice(id).unwrap();
        assert!(!v.mic.sidetone.on && v.mic.stream.mute && !v.mic.denoise.on && !v.mic.out.mute);
        for i in 0..MAX_FEEDS as u32 + 3 {
            let from = Source::Device(crate::config::DeviceRef { id: i.to_string(), name: "Mic".into() });
            if p.feed_problem(id, &from).is_none() {
                p.voice_mut(id).unwrap().feeds.push(Feed::new(from));
            }
        }
        assert_eq!(p.voice(id).unwrap().feeds.len(), MAX_FEEDS);
    }

    #[test]
    fn strips_go_anywhere_and_stay_there() {
        use Target::{Channel as C, Master, Mic, Voice as V};
        let mut p = Params::default();
        assert_eq!(p.strips(), [C(GAME), C(CHAT), C(MEDIA), C(AUX), Mic, Master]);
        p.move_strip(Master, 0);
        p.move_strip(Mic, 2);
        assert_eq!(p.strips(), [Master, C(GAME), Mic, C(CHAT), C(MEDIA), C(AUX)]);
        // Channels among themselves are in the same order everywhere.
        p.move_strip(C(AUX), 1);
        assert_eq!(p.channels.iter().map(|c| c.id).collect::<Vec<_>>(), [AUX, GAME, CHAT, MEDIA]);
        assert_eq!(p.strips(), [Master, C(AUX), C(GAME), Mic, C(CHAT), C(MEDIA)]);
        // New ones go beside others of their kind.
        let (a, b) = (p.add_channel().unwrap(), p.add_voice("Voice", Source::Sir).unwrap());
        assert_eq!(p.strips(), [Master, C(AUX), C(GAME), V(b), Mic, C(CHAT), C(MEDIA), C(a)]);
        let kept: Params = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(kept.strips(), p.strips());
        // What is gone leaves no gap, and what comes back is where it was.
        let game = p.channels.remove(1);
        assert_eq!(p.strips(), [Master, C(AUX), V(b), Mic, C(CHAT), C(MEDIA), C(a)]);
        p.channels.insert(1, game);
        assert_eq!(p.strips(), kept.strips());
        p.move_strip(C(999), 0);
        p.move_strip(Master, 999);
        assert_eq!(p.strips().last(), Some(&Master));
        // Nonsense in the file.
        for order in [r#"5"#, r#"["Mic","Mic",{"Channel":77},{"Thing":1},"Master"]"#] {
            let p: Params = serde_json::from_str(&format!(r#"{{"order":{order}}}"#)).unwrap();
            assert_eq!(p.strips(), Params::default().strips());
        }
    }
}

//! The mixer itself. No devices in here: audio goes in, mixes come out.
use crate::disguises::Fx;
use crate::dsp::{db, disguise::Wardrobe, dynamics::*, eq::{Curve, EqChain}, from_db, noise::*, spatial::Virtualizer};
use crate::params::*;
use crate::sounds::player::{Deck, Player};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const TAP: usize = 4096;
pub const MASTER_METER: usize = MAX_CHANNELS;
pub const STREAM_METER: usize = MAX_CHANNELS + 1;
pub const MIC_METER: usize = MAX_CHANNELS + 2;
/// Added mics, in their order.
pub const VOICE_METER: usize = MAX_CHANNELS + 3;
pub const METERS: usize = VOICE_METER + MAX_MICS;
/// Longest block, in frames, that fits without asking for more memory.
const BLOCK: usize = 4800;

/// The settings, with every equalizer worked out already.
struct Plan {
    params: Params,
    mic_curve: Arc<Curve>,
    channel_curves: Vec<Arc<Curve>>,
    voice_curves: Vec<Arc<Curve>>,
    /// What each mic wears: SiR Mic first, then the added ones.
    worn: Vec<Option<(u32, Fx)>>,
}

impl Plan {
    /// Only works out what changed since `last`.
    fn new(params: Params, last: Option<&Plan>) -> Self {
        let make = |eq: &Eq, before: Option<(&Eq, &Arc<Curve>)>| match before {
            Some((old, curve)) if old == eq => curve.clone(),
            _ => Arc::new(Curve::new(eq)),
        };
        let mic_curve = make(&params.mic.eq, last.map(|l| (&l.params.mic.eq, &l.mic_curve)));
        let channel_curves = params.channels.iter().map(|c| {
            make(&c.strip.eq, last.and_then(|l| l.params.channels.iter().zip(&l.channel_curves).find(|o| o.0.id == c.id)).map(|o| (&o.0.strip.eq, o.1)))
        }).collect();
        let voice_curves = params.voices.iter().map(|v| {
            make(&v.mic.eq, last.and_then(|l| l.params.voices.iter().zip(&l.voice_curves).find(|o| o.0.id == v.id)).map(|o| (&o.0.mic.eq, o.1)))
        }).collect();
        let worn = std::iter::once(&params.mic).chain(params.voices.iter().map(|v| &v.mic)).map(|m| params.wearing(m).map(|d| (d.id, d.fx.clone()))).collect();
        Self { params, mic_curve, channel_curves, voice_curves, worn }
    }
}

impl std::ops::Deref for Plan {
    type Target = Params;

    fn deref(&self) -> &Params {
        &self.params
    }
}

/// What the window hands to the audio thread and gets back. The window makes and
/// frees everything in here, so the audio thread doesn't have to.
struct Mailbox {
    params: Arc<Plan>,
    /// Channels the audio thread has, or is about to pick up.
    known: Vec<ChannelId>,
    fresh: Vec<Box<Node>>,
    retired: Vec<Box<Node>>,
    /// The same for added mics.
    known_voices: Vec<ChannelId>,
    fresh_voices: Vec<Box<VoiceNode>>,
    retired_voices: Vec<Box<VoiceNode>>,
    /// Mics that have a voice changer, or are about to get it. None is made
    /// before it is first used.
    dressed: Vec<ChannelId>,
    fresh_wear: Vec<(ChannelId, Box<Wardrobe>)>,
    old: Vec<Arc<Plan>>,
}

/// The mics that wear something.
fn wearers(p: &Params) -> impl Iterator<Item = ChannelId> + '_ {
    std::iter::once((MIC, &p.mic)).chain(p.voices.iter().map(|v| (v.id, &v.mic))).filter(|m| p.wearing(m.1).is_some()).map(|m| m.0)
}

/// Shared between the audio thread and the window.
pub struct Shared {
    mail: Mutex<Mailbox>,
    version: AtomicU32,
    /// Peak levels: channels in their order, then master, stream, mic, added mics.
    meters: [AtomicU32; METERS],
    /// The same again for the dashboard, as reading a peak clears it.
    remote_meters: [AtomicU32; METERS],
    /// Which channel (or `MIC`) the spectrum display is looking at.
    pub tap_source: AtomicU32,
    tap: Mutex<Vec<f32>>,
    /// For the thread that reads the mic, where the AI runs. A hiccup there
    /// can't disturb what you hear.
    denoise: Mutex<Denoise>,
    pub gate_open: AtomicBool,
    pub gate_level: AtomicU32,
    /// The way to the soundboard's player, and what it plays.
    pub deck: Arc<Deck>,
    /// How much later SiR Mic comes out because of the voice changer.
    pub worn_ms: AtomicU32,
    /// What a voice is turned down to while a sound plays.
    pub duck: AtomicU32,
}

impl Shared {
    pub fn new(p: Params) -> Arc<Self> {
        Arc::new(Self {
            denoise: Mutex::new(p.mic.denoise),
            mail: Mutex::new(Mailbox {
                dressed: wearers(&p).collect(),
                fresh_wear: Vec::with_capacity(MAX_MICS + 1),
                known: p.channels.iter().map(|c| c.id).collect(),
                known_voices: p.voices.iter().map(|v| v.id).collect(),
                fresh_voices: Vec::with_capacity(MAX_MICS * 2),
                retired_voices: Vec::with_capacity(MAX_MICS * 2),
                params: Arc::new(Plan::new(p, None)),
                fresh: Vec::with_capacity(MAX_CHANNELS),
                retired: Vec::with_capacity(MAX_CHANNELS),
                old: Vec::with_capacity(MAX_CHANNELS),
            }),
            version: AtomicU32::new(1),
            meters: std::array::from_fn(|_| AtomicU32::new(0)),
            remote_meters: std::array::from_fn(|_| AtomicU32::new(0)),
            tap_source: AtomicU32::new(GAME),
            tap: Mutex::new(vec![0.0; TAP]),
            gate_open: AtomicBool::new(true),
            gate_level: AtomicU32::new((-60f32).to_bits()),
            deck: Arc::default(),
            worn_ms: AtomicU32::new(0),
            duck: AtomicU32::new(1f32.to_bits()),
        })
    }

    pub fn set_params(&self, p: &Params) {
        *self.denoise.lock().unwrap() = p.mic.denoise;
        let has = |id: ChannelId| p.channels.iter().any(|c| c.id == id);
        // Built before taking the lock, freed after giving it back.
        let last = self.mail.lock().unwrap().params.clone();
        let new = Arc::new(Plan::new(p.clone(), Some(&last)));
        let has_voice = |id: ChannelId| p.voices.iter().any(|v| v.id == id);
        let (known, known_voices, dressed) = {
            let m = self.mail.lock().unwrap();
            (m.known.clone(), m.known_voices.clone(), m.dressed.clone())
        };
        let made_wear: Vec<_> = wearers(p).filter(|id| !dressed.contains(id)).map(|id| (id, Box::new(Wardrobe::new(BLOCK)))).collect();
        let made: Vec<_> = p.channels.iter().filter(|c| !known.contains(&c.id)).map(|c| Box::new(Node::new(c.id))).collect();
        let made_voices: Vec<_> = p.voices.iter().filter(|v| !known_voices.contains(&v.id)).map(|v| Box::new(VoiceNode::new(v.id))).collect();
        let rubbish = {
            let mut m = self.mail.lock().unwrap();
            m.known.retain(|id| has(*id));
            for node in made {
                if !m.known.contains(&node.id) {
                    m.known.push(node.id);
                    m.fresh.push(node);
                }
            }
            m.known_voices.retain(|id| has_voice(*id));
            for node in made_voices {
                if !m.known_voices.contains(&node.id) {
                    m.known_voices.push(node.id);
                    m.fresh_voices.push(node);
                }
            }
            m.dressed.retain(|id| *id == MIC || has_voice(*id));
            for (id, w) in made_wear {
                if !m.dressed.contains(&id) {
                    m.dressed.push(id);
                    m.fresh_wear.push((id, w));
                }
            }
            let unworn: Vec<_> = m.fresh_wear.extract_if(.., |w| w.0 != MIC && !has_voice(w.0)).collect();
            let last = std::mem::replace(&mut m.params, new);
            self.version.fetch_add(1, Relaxed);
            let nodes: Vec<_> = m.retired.drain(..).collect();
            let old: Vec<_> = m.old.drain(..).collect();
            let unused: Vec<_> = m.fresh.extract_if(.., |n| !has(n.id)).collect();
            let voices: Vec<_> = m.retired_voices.drain(..).collect();
            let unused_voices: Vec<_> = m.fresh_voices.extract_if(.., |n| !has_voice(n.id)).collect();
            (nodes, old, unused, last, voices, unused_voices, unworn)
        };
        drop(rubbish);
    }

    pub fn denoise(&self) -> Denoise {
        *self.denoise.lock().unwrap()
    }

    /// Highest peak since the last call.
    pub fn take_meter(&self, i: usize) -> f32 {
        f32::from_bits(self.meters[i].swap(0, Relaxed))
    }

    /// Whether there was any sound since the window last looked.
    pub fn loud(&self) -> bool {
        self.meters.iter().any(|m| f32::from_bits(m.load(Relaxed)) > 1e-4)
    }

    pub fn take_remote_meter(&self, i: usize) -> f32 {
        f32::from_bits(self.remote_meters[i].swap(0, Relaxed))
    }

    fn meter(&self, i: usize, buf: &[f32], gain: f32) {
        let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs())) * gain;
        for m in [&self.meters, &self.remote_meters].into_iter().filter_map(|m| m.get(i)) {
            if peak > f32::from_bits(m.load(Relaxed)) {
                m.store(peak.to_bits(), Relaxed);
            }
        }
    }

    pub fn read_tap(&self) -> Vec<f32> {
        self.tap.lock().unwrap().clone()
    }

    fn write_tap(&self, id: ChannelId, buf: &[f32]) {
        if self.tap_source.load(Relaxed) != id {
            return;
        }
        // Never make the audio thread wait for the window.
        if let Ok(mut t) = self.tap.try_lock() {
            let n = (buf.len() / 2).min(TAP);
            t.rotate_left(n);
            for (d, f) in t[TAP - n..].iter_mut().zip(buf[buf.len() - n * 2..].chunks_exact(2)) {
                *d = (f[0] + f[1]) * 0.5;
            }
        }
    }
}

fn buffer() -> Vec<f32> {
    Vec::with_capacity(BLOCK * 2)
}

fn clear(buf: &mut Vec<f32>, frames: usize) {
    buf.clear();
    buf.resize(frames * 2, 0.0);
}

/// Everything one channel remembers between blocks.
struct Node {
    id: ChannelId,
    buf: Vec<f32>,
    eq: EqChain,
    denoise: AiDenoise,
    gate: NoiseGate,
    comp: Compressor,
    smart: SmartVolume,
    spatial: Virtualizer,
    boost: Glide,
    to_monitor: Glide,
    to_stream: Glide,
}

impl Node {
    fn new(id: ChannelId) -> Self {
        Self {
            id,
            buf: buffer(),
            eq: Default::default(),
            denoise: Default::default(),
            gate: Default::default(),
            comp: Default::default(),
            smart: Default::default(),
            spatial: Default::default(),
            boost: Default::default(),
            to_monitor: Default::default(),
            to_stream: Default::default(),
        }
    }
}

/// An added mic between blocks.
struct VoiceNode {
    id: ChannelId,
    buf: Vec<f32>,
    /// What apps hear, once it has been worked out.
    out: Vec<f32>,
    done: bool,
    /// How loud each source is right now, by its key.
    levels: [(u64, Glide); MAX_FEEDS],
    fx: MicFx,
    limiter: Limiter,
}

impl VoiceNode {
    fn new(id: ChannelId) -> Self {
        Self { id, buf: buffer(), out: buffer(), done: false, levels: [(u64::MAX, Glide::default()); MAX_FEEDS], fx: MicFx::default(), limiter: Limiter::default() }
    }

    /// Mixes in one of the sources. New ones fade in.
    fn feed(&mut self, feeds: &[Feed], key: u64, sound: &[f32]) {
        let Some(feed) = feeds.iter().find(|f| f.from.key() == key) else { return };
        let at = self.levels.iter().position(|l| l.0 == key).unwrap_or_else(|| {
            let free = self.levels.iter().position(|l| !feeds.iter().any(|f| f.from.key() == l.0)).unwrap_or(0);
            self.levels[free] = (key, Glide::default());
            free
        });
        self.levels[at].1.add(feed.level.gain(), sound, &mut self.buf);
    }
}

#[derive(Default)]
struct MicFx {
    eq: EqChain,
    reduction: NoiseReduction,
    gate: NoiseGate,
    comp: Compressor,
    smart: SmartVolume,
    wear: Option<Box<Wardrobe>>,
    gain: Glide,
    to_monitor: Glide,
    to_stream: Glide,
    to_out: Glide,
}

impl MicFx {
    /// The effects of a mic. Returns the level its gate goes by.
    fn process(&mut self, m: &Mic, worn: &Option<(u32, Fx)>, mic: &mut [f32]) -> f32 {
        self.gain.scale(from_db(m.gain_db), mic);
        self.reduction.process(m.background, m.impact, mic);
        // Right before the gate: this is what the threshold is compared with.
        let raw = mic.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        self.gate.process(m.gate, mic);
        // After everything that listens for noise, so that it hears a plain
        // voice, and an echo isn't cut off.
        if let Some(w) = &mut self.wear {
            w.process(worn.as_ref().map(|w| (w.0, &w.1)), mic);
        }
        self.eq.process(mic);
        self.comp.process(m.compressor, mic);
        self.smart.process(m.smart, mic);
        raw
    }
}

/// Glides between gain settings so faders never click.
#[derive(Default, Clone, Copy)]
struct Glide(f32);

impl Glide {
    fn add(&mut self, target: f32, from: &[f32], to: &mut [f32]) {
        let step = (target - self.0) / (from.len() / 2).max(1) as f32;
        for (s, d) in from.chunks_exact(2).zip(to.chunks_exact_mut(2)) {
            self.0 += step;
            d[0] += s[0] * self.0;
            d[1] += s[1] * self.0;
        }
        self.0 = target;
    }

    fn scale(&mut self, target: f32, buf: &mut [f32]) {
        let step = (target - self.0) / (buf.len() / 2).max(1) as f32;
        for f in buf.chunks_exact_mut(2) {
            self.0 += step;
            f[0] *= self.0;
            f[1] *= self.0;
        }
        self.0 = target;
    }
}

/// Use: `begin`, add sound to `input` and `mic`, `process`, then read the mixes.
/// All audio is interleaved stereo.
pub struct Engine {
    shared: Arc<Shared>,
    params: Arc<Plan>,
    version: u32,
    /// In the same order as `params.channels`.
    nodes: Vec<Box<Node>>,
    /// In the same order as `params.voices`.
    voices: Vec<Box<VoiceNode>>,
    fx: MicFx,
    player: Player,
    master: Glide,
    stream_master: Glide,
    limiters: [Limiter; 3],
    /// Sound for a channel that has just been removed.
    stray: Vec<f32>,
    /// One source of an added mic at a time.
    scratch: Vec<f32>,
    pub mic: Vec<f32>,
    pub monitor: Vec<f32>,
    pub stream: Vec<f32>,
    pub mic_out: Vec<f32>,
}

impl Engine {
    pub fn new(shared: Arc<Shared>) -> Self {
        let (params, dressed) = {
            let mut m = shared.mail.lock().unwrap();
            // One that came before had them; so does this one.
            drop(m.fresh_wear.drain(..).collect::<Vec<_>>());
            (m.params.clone(), m.dressed.clone())
        };
        let wear = |id: ChannelId| dressed.contains(&id).then(|| Box::new(Wardrobe::new(BLOCK)));
        let mut nodes = Vec::with_capacity(MAX_CHANNELS * 2);
        nodes.extend(params.channels.iter().map(|c| Box::new(Node::new(c.id))));
        let mut voices = Vec::with_capacity(MAX_MICS * 2);
        voices.extend(params.voices.iter().map(|v| {
            let mut n = Box::new(VoiceNode::new(v.id));
            n.fx.wear = wear(v.id);
            n
        }));
        Self {
            params,
            player: Player::new(shared.deck.clone(), BLOCK),
            shared,
            version: 0,
            nodes,
            voices,
            fx: MicFx { wear: wear(MIC), ..Default::default() },
            master: Glide::default(),
            stream_master: Glide::default(),
            limiters: Default::default(),
            stray: buffer(),
            scratch: buffer(),
            mic: buffer(),
            monitor: buffer(),
            stream: buffer(),
            mic_out: buffer(),
        }
    }

    /// Picks up changed settings, unless the window is busy with them right now.
    fn sync(&mut self) {
        if self.shared.version.load(Relaxed) == self.version {
            return;
        }
        let Ok(mut m) = self.shared.mail.try_lock() else { return };
        self.version = self.shared.version.load(Relaxed);
        let old = std::mem::replace(&mut self.params, m.params.clone());
        if m.old.len() < m.old.capacity() {
            m.old.push(old);
        }
        for (i, c) in self.params.channels.iter().enumerate() {
            let at = self.nodes.iter().position(|n| n.id == c.id).unwrap_or_else(|| {
                let made = m.fresh.iter().position(|n| n.id == c.id).map(|f| m.fresh.swap_remove(f));
                self.nodes.push(made.unwrap_or_else(|| Box::new(Node::new(c.id))));
                self.nodes.len() - 1
            });
            self.nodes.swap(i, at);
            self.nodes[i].eq.set(&self.params.channel_curves[i]);
        }
        while self.nodes.len() > self.params.channels.len() {
            let node = self.nodes.pop();
            if m.retired.len() < m.retired.capacity() {
                m.retired.extend(node);
            }
        }
        for (i, v) in self.params.voices.iter().enumerate() {
            let at = self.voices.iter().position(|n| n.id == v.id).unwrap_or_else(|| {
                let made = m.fresh_voices.iter().position(|n| n.id == v.id).map(|f| m.fresh_voices.swap_remove(f));
                self.voices.push(made.unwrap_or_else(|| Box::new(VoiceNode::new(v.id))));
                self.voices.len() - 1
            });
            self.voices.swap(i, at);
            self.voices[i].fx.eq.set(&self.params.voice_curves[i]);
        }
        while self.voices.len() > self.params.voices.len() {
            let node = self.voices.pop();
            if m.retired_voices.len() < m.retired_voices.capacity() {
                m.retired_voices.extend(node);
            }
        }
        self.fx.eq.set(&self.params.mic_curve);
        while let Some((id, w)) = m.fresh_wear.pop() {
            if id == MIC {
                self.fx.wear = Some(w);
            } else if let Some(n) = self.voices.iter_mut().find(|n| n.id == id) {
                n.fx.wear = Some(w);
            }
        }
    }

    /// Starts a block of silence.
    pub fn begin(&mut self, frames: usize) {
        self.sync();
        for n in &mut self.nodes {
            clear(&mut n.buf, frames);
        }
        for n in &mut self.voices {
            clear(&mut n.buf, frames);
            clear(&mut n.out, frames);
            n.done = false;
        }
        for b in [&mut self.stray, &mut self.mic, &mut self.monitor, &mut self.stream, &mut self.mic_out] {
            clear(b, frames);
        }
    }

    /// Where to add the sound of one channel.
    pub fn input(&mut self, id: ChannelId) -> &mut [f32] {
        match self.nodes.iter_mut().find(|n| n.id == id) {
            Some(n) => &mut n.buf,
            None => &mut self.stray,
        }
    }

    /// Adds the sound of one source of an added mic. `fill` adds to silence.
    pub fn feed(&mut self, id: ChannelId, key: u64, fill: impl FnOnce(&mut [f32])) {
        let frames = self.monitor.len() / 2;
        clear(&mut self.scratch, frames);
        // Even if nobody listens, so that the sound doesn't pile up.
        fill(&mut self.scratch);
        if let Some(i) = self.voices.iter().position(|n| n.id == id) {
            self.voices[i].feed(&self.params.voices[i].feeds, key, &self.scratch);
        }
    }

    /// What apps hear from an added mic.
    pub fn voice(&self, id: ChannelId) -> Option<&[f32]> {
        self.voices.iter().find(|n| n.id == id).map(|n| &n.out[..])
    }

    /// Each added mic after those it is mixed from. Settings never have a loop
    /// in them; if one got here anyway, those mics stay silent.
    fn process_voices(&mut self) {
        let Self { params: p, shared, voices, monitor, stream, mic_out, .. } = self;
        for _ in 0..voices.len() {
            let mut more = false;
            for (i, v) in p.voices.iter().enumerate() {
                let waits = |f: &Feed| matches!(f.from, Source::Mic(id) if voices.iter().any(|n| n.id == id && !n.done));
                if voices[i].done || v.feeds.iter().any(waits) {
                    continue;
                }
                let (before, rest) = voices.split_at_mut(i);
                let Some((n, after)) = rest.split_first_mut() else { continue };
                let n = &mut **n;
                for f in &v.feeds {
                    match f.from {
                        Source::Sir => n.feed(&v.feeds, f.from.key(), mic_out),
                        Source::Mic(id) => {
                            if let Some(other) = before.iter().chain(after.iter()).find(|n| n.id == id) {
                                n.feed(&v.feeds, f.from.key(), &other.out);
                            }
                        }
                        _ => {}
                    }
                }
                let m = &v.mic;
                n.fx.process(m, &p.worn[i + 1], &mut n.buf);
                shared.write_tap(v.id, &n.buf);
                shared.meter(VOICE_METER + i, &n.buf, m.out.gain());
                n.fx.to_out.add(m.out.gain(), &n.buf, &mut n.out);
                n.limiter.process(&mut n.out);
                let side = if m.sidetone.on { m.sidetone.amount * m.sidetone.amount } else { 0.0 };
                n.fx.to_monitor.add(side, &n.buf, monitor);
                n.fx.to_stream.add(if p.streamer_mode { m.stream.gain() } else { 0.0 }, &n.buf, stream);
                n.done = true;
                more = true;
            }
            if !more {
                break;
            }
        }
    }

    pub fn process(&mut self) {
        let (p, shared) = (self.params.clone(), self.shared.clone());
        for (i, (c, n)) in p.channels.iter().zip(&mut self.nodes).enumerate() {
            let (s, buf) = (&c.strip, &mut n.buf);
            n.denoise.process(s.denoise, buf);
            n.gate.process(s.gate, buf);
            n.comp.process(s.compressor, buf);
            n.eq.process(buf);
            n.smart.process(s.smart, buf);
            n.spatial.process(s.spatial, buf);
            n.boost.scale(from_db(s.boost_db), buf);
            shared.write_tap(c.id, buf);
            let mon = s.monitor.gain() * chatmix_gain(p.chatmix, c.side);
            shared.meter(i, buf, mon);
            n.to_monitor.add(mon, buf, &mut self.monitor);
            let stream = if p.streamer_mode { s.stream.gain() } else { mon };
            n.to_stream.add(stream, buf, &mut self.stream);
        }

        let (m, fx, mic) = (&p.mic, &mut self.fx, &mut self.mic);
        let raw = fx.process(m, &p.worn[0], mic);
        if let Some(w) = &fx.wear {
            shared.worn_ms.store(w.delay_ms().to_bits(), Relaxed);
        }
        shared.gate_open.store(fx.gate.open, Relaxed);
        shared.gate_level.store(db(raw).to_bits(), Relaxed);
        shared.write_tap(MIC, mic);
        shared.meter(MIC_METER, mic, m.out.gain());
        fx.to_out.add(m.out.gain(), mic, &mut self.mic_out);
        let side = if m.sidetone.on { m.sidetone.amount * m.sidetone.amount } else { 0.0 };
        fx.to_monitor.add(side, mic, &mut self.monitor);
        let stream = if p.streamer_mode { m.stream.gain() } else { 0.0 };
        fx.to_stream.add(stream * self.player.duck(), mic, &mut self.stream);
        self.limiters[2].process(&mut self.mic_out);
        self.process_voices();
        // After everything a voice goes through, and after added mics have taken
        // theirs: nothing cuts a sound up or plays it twice.
        if !self.player.idle() {
            let duck = f32::from_bits(shared.duck.load(Relaxed));
            let sir = std::iter::once((MIC, &mut self.mic_out[..]));
            let mics = p.voices.iter().zip(&mut self.voices).map(|(v, n)| (v.id, &mut n.out[..]));
            self.player.process(duck, &mut self.monitor, &mut self.stream, sir.chain(mics));
        }

        self.master.scale(p.master.gain(), &mut self.monitor);
        self.stream_master.scale(p.stream_master.gain(), &mut self.stream);
        let [l0, l1, _] = &mut self.limiters;
        l0.process(&mut self.monitor);
        l1.process(&mut self.stream);
        shared.meter(MASTER_METER, &self.monitor, 1.0);
        shared.meter(STREAM_METER, &self.stream, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One block with a constant level on every channel, by position, and the mic.
    fn block(e: &mut Engine, ids: &[ChannelId], inputs: &[f32], mic: f32) -> (f32, f32, f32) {
        e.begin(480);
        for (id, v) in ids.iter().zip(inputs) {
            e.input(*id).fill(*v);
        }
        e.mic.fill(mic);
        e.process();
        (e.monitor[900], e.stream[900], e.mic_out[900])
    }

    /// Runs one second; returns the final (monitor, stream, mic) levels.
    fn run(p: Params, inputs: &[f32], mic: f32) -> (f32, f32, f32) {
        let ids: Vec<_> = p.channels.iter().map(|c| c.id).collect();
        let mut e = Engine::new(Shared::new(p));
        (0..100).map(|_| block(&mut e, &ids, inputs, mic)).last().unwrap()
    }

    fn quiet_mic() -> Params {
        Params::default()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn channels_sum_and_mic_stays_out_of_your_headphones() {
        let (mon, _, mic) = run(quiet_mic(), &[0.1, 0.05, 0.02, 0.01], 0.3);
        assert!(near(mon, 0.18), "{mon}");
        assert!(near(mic, 0.3), "{mic}");
    }

    #[test]
    fn stream_mix_is_independent_of_yours() {
        let mut p = quiet_mic();
        p.streamer_mode = true;
        p.channel_mut(CHAT).unwrap().strip.stream.mute = true;
        p.channel_mut(GAME).unwrap().strip.monitor.level = 0.5;
        let (mon, stream, _) = run(p, &[0.2, 0.1], 0.05);
        assert!(near(mon, 0.2 * 0.25 + 0.1), "{mon}");
        assert!(near(stream, 0.2 + 0.05), "{stream}");
    }

    #[test]
    fn chatmix_ends_leave_only_one_side() {
        for (mix, want) in [(-1.0, 0.24), (0.0, 0.34), (1.0, 0.1)] {
            let mut p = quiet_mic();
            p.chatmix = mix;
            // Any channel can join a side.
            p.channel_mut(AUX).unwrap().side = Side::Left;
            let (mon, _, _) = run(p, &[0.2, 0.1, 0.0, 0.04], 0.0);
            assert!(near(mon, want), "chatmix {mix}: {mon}");
        }
    }

    #[test]
    fn mute_and_sidetone() {
        let mut p = quiet_mic();
        p.mic.out.mute = true;
        p.mic.sidetone = Toggle { on: true, amount: 1.0 };
        p.channel_mut(GAME).unwrap().strip.monitor.mute = true;
        let (mon, _, mic) = run(p, &[0.4], 0.1);
        assert!(near(mic, 0.0) && near(mon, 0.1), "{mon} {mic}");
    }

    /// Loud, pure and endless, as a howl would be. "Hear yourself" used to turn
    /// that down by itself; now only the user's own settings may.
    #[test]
    fn nothing_turns_the_mic_down_by_itself() {
        let mut p = quiet_mic();
        p.mic.sidetone = Toggle { on: true, amount: 1.0 };
        let mut e = Engine::new(Shared::new(p));
        let (mut n, mut levels) = (0u32, Vec::new());
        for _ in 0..1000 {
            e.begin(480);
            for f in e.mic.chunks_exact_mut(2) {
                n += 1;
                f.fill((n as f32 * 0.35).sin() * 0.7);
            }
            e.process();
            let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            levels.push((peak(&e.mic_out), peak(&e.monitor)));
        }
        assert!(levels[10..].iter().all(|(out, side)| (out - 0.7).abs() < 0.01 && (side - 0.7).abs() < 0.01), "{:?}", levels.last());
    }

    #[test]
    fn channels_can_change_while_sound_plays() {
        let mut p = quiet_mic();
        let shared = Shared::new(p.clone());
        let mut e = Engine::new(shared.clone());
        let settle = |e: &mut Engine, ids: &[ChannelId], v: &[f32]| (0..60).map(|_| block(e, ids, v, 0.0).0).last().unwrap();
        assert!(near(settle(&mut e, &[GAME, CHAT], &[0.1, 0.2]), 0.3));
        let id = p.add_channel().unwrap();
        p.move_channel(id, 0);
        p.channel_mut(id).unwrap().strip.monitor.level = 0.5;
        shared.set_params(&p);
        assert!(near(settle(&mut e, &[GAME, id], &[0.1, 0.4]), 0.2));
        // The spare parts were made by the window, not by the audio thread.
        assert!(shared.mail.lock().unwrap().fresh.is_empty());
        p.channels.retain(|c| c.id != GAME);
        shared.set_params(&p);
        assert!(near(settle(&mut e, &[GAME, id], &[0.1, 0.4]), 0.1));
        assert_eq!(shared.mail.lock().unwrap().retired.len(), 1);
        shared.set_params(&p);
        assert!(shared.mail.lock().unwrap().retired.is_empty());
        // Changes keep arriving when the audio thread isn't running.
        for _ in 0..200 {
            let id = p.add_channel().unwrap();
            shared.set_params(&p);
            p.channels.retain(|c| c.id != id);
            shared.set_params(&p);
        }
        assert!(shared.mail.lock().unwrap().fresh.is_empty());
        assert!(near(settle(&mut e, &[id], &[0.4]), 0.1));
    }

    #[test]
    fn many_channels_with_everything_on_stay_finite_and_fast() {
        let mut p = Params { streamer_mode: true, ..Default::default() };
        while p.channels.len() < 12 {
            p.add_channel();
        }
        for s in p.channels.iter_mut().map(|c| &mut c.strip) {
            s.spatial.on = true;
            s.smart.on = true;
            s.gate.on = true;
            s.denoise.on = true;
            s.compressor.on = true;
            s.boost_db = 12.0;
            s.eq.bands.iter_mut().for_each(|b| b.gain = 12.0);
        }
        p.mic.background.on = true;
        p.mic.impact.on = true;
        p.mic.gate.on = true;
        p.mic.compressor.on = true;
        p.mic.smart.on = true;
        p.mic.sidetone.on = true;
        let ids: Vec<_> = p.channels.iter().map(|c| c.id).collect();
        let mut e = Engine::new(Shared::new(p));
        let mut s = 1u32;
        let mut noise = |b: &mut [f32]| {
            for v in b {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (s >> 16) as f32 / 32768.0 - 1.0;
            }
        };
        let t = std::time::Instant::now();
        for _ in 0..200 {
            e.begin(480);
            ids.iter().for_each(|id| noise(e.input(*id)));
            noise(&mut e.mic);
            e.process();
            assert!(e.monitor.iter().chain(&e.stream).chain(&e.mic_out).all(|v| v.abs() <= 1.0));
        }
        println!("12 channels, everything on: {:.1}% of one core", t.elapsed().as_secs_f32() / 2.0 * 100.0);
    }

    /// One second of constant levels. `feeds` are what comes from outside.
    fn voices(e: &mut Engine, mic: f32, feeds: &[(ChannelId, u64, f32)]) -> f32 {
        for _ in 0..100 {
            e.begin(480);
            e.mic.fill(mic);
            for (id, key, v) in feeds {
                e.feed(*id, *key, |b| b.iter_mut().for_each(|s| *s += v));
            }
            e.process();
        }
        e.monitor[900]
    }

    #[test]
    fn added_mics_are_mixed_from_their_sources() {
        let mut p = Params::default();
        // Listed before the one it is made from.
        let mix = p.add_voice("Mix", Source::Own).unwrap();
        let copy = p.add_voice("Copy", Source::Sir).unwrap();
        p.voice_mut(mix).unwrap().feeds.push(Feed::new(Source::Mic(copy)));
        p.voice_mut(mix).unwrap().feeds[0].level.level = 0.5;
        p.voice_mut(copy).unwrap().mic.out.level = 0.5;
        let shared = Shared::new(p.clone());
        let mut e = Engine::new(shared.clone());
        let own = Source::Own.key();
        let heard = voices(&mut e, 0.2, &[(mix, own, 0.4)]);
        let level = |e: &Engine, id| e.voice(id).unwrap()[900];
        assert!(near(level(&e, copy), 0.05), "{}", level(&e, copy));
        assert!(near(level(&e, mix), 0.4 * 0.25 + 0.05), "{}", level(&e, mix));
        assert!(near(e.mic_out[900], 0.2), "SiR Mic itself stays as it was");
        assert_eq!(heard, 0.0, "nothing of it in the headphones");
        // The voice changer is closed: only its part goes quiet.
        voices(&mut e, 0.2, &[]);
        assert!(near(level(&e, mix), 0.05));
        // Muting SiR Mic also silences what is made from it.
        p.mic.out.mute = true;
        p.voice_mut(mix).unwrap().mic.sidetone = Toggle { on: true, amount: 1.0 };
        shared.set_params(&p);
        let heard = voices(&mut e, 0.2, &[(mix, own, 0.4)]);
        assert!(near(level(&e, copy), 0.0) && near(level(&e, mix), 0.1) && near(heard, 0.1), "{heard}");
        p.voices.clear();
        shared.set_params(&p);
        voices(&mut e, 0.2, &[(mix, own, 0.4)]);
        assert!(e.voice(mix).is_none());
    }

    /// The settings never allow it, but if it happened it must not howl.
    #[test]
    fn a_loop_that_got_through_is_silent() {
        let mut p = Params::default();
        let a = p.add_voice("A", Source::Sir).unwrap();
        let b = p.add_voice("B", Source::Mic(a)).unwrap();
        let c = p.add_voice("C", Source::Sir).unwrap();
        p.voice_mut(a).unwrap().feeds.push(Feed::new(Source::Mic(b)));
        let mut e = Engine::new(Shared::new(p));
        voices(&mut e, 0.3, &[]);
        assert_eq!((e.voice(a).unwrap()[900], e.voice(b).unwrap()[900]), (0.0, 0.0));
        assert!(near(e.voice(c).unwrap()[900], 0.3));
    }

    /// The worst anyone can set up: 12 channels, SiR Mic and 8 more, each with 32
    /// bands that all do something.
    #[test]
    fn every_channel_and_mic_with_32_bands_stays_fast() {
        for bands in [0, 10, 32] {
            let mut p = Params::default();
            while p.channels.len() < 12 {
                p.add_channel();
            }
            while p.voices.len() < MAX_MICS {
                p.add_voice("Mic", Source::Sir).unwrap();
            }
            let set = |eq: &mut Eq| {
                eq.choose(bands == 32);
                if bands > 0 {
                    eq.active_mut().iter_mut().enumerate().for_each(|(i, b)| b.gain = if i % 2 == 0 { 5.0 } else { -4.0 });
                }
            };
            p.channels.iter_mut().for_each(|c| set(&mut c.strip.eq));
            p.voices.iter_mut().for_each(|v| set(&mut v.mic.eq));
            set(&mut p.mic.eq);
            let ids: Vec<_> = p.channels.iter().map(|c| c.id).collect();
            let mut e = Engine::new(Shared::new(p));
            let mut n = 0;
            let t = std::time::Instant::now();
            for _ in 0..200 {
                e.begin(480);
                for id in &ids {
                    e.input(*id).iter_mut().for_each(|s| { n += 1; *s = (n as f32 * 0.03).sin() * 0.1 });
                }
                e.mic.fill(0.1);
                e.process();
                assert!(e.monitor.iter().chain(&e.mic_out).all(|v| v.abs() <= 1.0));
            }
            println!("12 channels and 9 mics, {bands} bands each: {:.1}% of one core", t.elapsed().as_secs_f32() / 2.0 * 100.0);
        }
    }
}

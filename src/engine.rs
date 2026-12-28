//! The mixer itself. No devices in here: audio goes in, mixes come out.
use crate::dsp::{db, dynamics::*, eq::EqChain, from_db, noise::*, spatial::Virtualizer};
use crate::params::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const TAP: usize = 4096;
pub const MASTER_METER: usize = MAX_CHANNELS;
pub const STREAM_METER: usize = MAX_CHANNELS + 1;
pub const MIC_METER: usize = MAX_CHANNELS + 2;
/// Longest block, in frames, that fits without asking for more memory.
const BLOCK: usize = 4800;

/// What the window hands to the audio thread and gets back. The window makes and
/// frees everything in here, so the audio thread doesn't have to.
struct Mailbox {
    params: Arc<Params>,
    /// Channels the audio thread has, or is about to pick up.
    known: Vec<ChannelId>,
    fresh: Vec<Box<Node>>,
    retired: Vec<Box<Node>>,
    old: Vec<Arc<Params>>,
}

/// Shared between the audio thread and the window.
pub struct Shared {
    mail: Mutex<Mailbox>,
    version: AtomicU32,
    /// Peak levels: channels in their order, then master, stream, mic.
    meters: [AtomicU32; MAX_CHANNELS + 3],
    /// The same again for the dashboard, as reading a peak clears it.
    remote_meters: [AtomicU32; MAX_CHANNELS + 3],
    /// Which channel (or `MIC`) the spectrum display is looking at.
    pub tap_source: AtomicU32,
    tap: Mutex<Vec<f32>>,
    /// For the thread that reads the mic, where the AI runs. A hiccup there
    /// can't disturb what you hear.
    denoise: Mutex<Denoise>,
    pub gate_open: AtomicBool,
    pub gate_level: AtomicU32,
}

impl Shared {
    pub fn new(p: Params) -> Arc<Self> {
        Arc::new(Self {
            denoise: Mutex::new(p.mic.denoise),
            mail: Mutex::new(Mailbox {
                known: p.channels.iter().map(|c| c.id).collect(),
                params: Arc::new(p),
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
        })
    }

    pub fn set_params(&self, p: &Params) {
        *self.denoise.lock().unwrap() = p.mic.denoise;
        let has = |id: ChannelId| p.channels.iter().any(|c| c.id == id);
        // Built before taking the lock, freed after giving it back.
        let new = Arc::new(p.clone());
        let known = self.mail.lock().unwrap().known.clone();
        let made: Vec<_> = p.channels.iter().filter(|c| !known.contains(&c.id)).map(|c| Box::new(Node::new(c.id))).collect();
        let rubbish = {
            let mut m = self.mail.lock().unwrap();
            m.known.retain(|id| has(*id));
            for node in made {
                if !m.known.contains(&node.id) {
                    m.known.push(node.id);
                    m.fresh.push(node);
                }
            }
            let last = std::mem::replace(&mut m.params, new);
            self.version.fetch_add(1, Relaxed);
            let nodes: Vec<_> = m.retired.drain(..).collect();
            let old: Vec<_> = m.old.drain(..).collect();
            let unused: Vec<_> = m.fresh.extract_if(.., |n| !has(n.id)).collect();
            (nodes, old, unused, last)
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

#[derive(Default)]
struct MicFx {
    eq: EqChain,
    reduction: NoiseReduction,
    gate: NoiseGate,
    comp: Compressor,
    smart: SmartVolume,
    gain: Glide,
    to_monitor: Glide,
    to_stream: Glide,
    to_out: Glide,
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
    params: Arc<Params>,
    version: u32,
    /// In the same order as `params.channels`.
    nodes: Vec<Box<Node>>,
    fx: MicFx,
    master: Glide,
    stream_master: Glide,
    limiters: [Limiter; 3],
    /// Sound for a channel that has just been removed.
    stray: Vec<f32>,
    pub mic: Vec<f32>,
    pub monitor: Vec<f32>,
    pub stream: Vec<f32>,
    pub mic_out: Vec<f32>,
}

impl Engine {
    pub fn new(shared: Arc<Shared>) -> Self {
        let params = shared.mail.lock().unwrap().params.clone();
        let mut nodes = Vec::with_capacity(MAX_CHANNELS * 2);
        nodes.extend(params.channels.iter().map(|c| Box::new(Node::new(c.id))));
        Self {
            params,
            shared,
            version: 0,
            nodes,
            fx: MicFx::default(),
            master: Glide::default(),
            stream_master: Glide::default(),
            limiters: Default::default(),
            stray: buffer(),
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
            self.nodes[i].eq.set(&c.strip.eq);
        }
        while self.nodes.len() > self.params.channels.len() {
            let node = self.nodes.pop();
            if m.retired.len() < m.retired.capacity() {
                m.retired.extend(node);
            }
        }
        self.fx.eq.set(&self.params.mic.eq);
    }

    /// Starts a block of silence.
    pub fn begin(&mut self, frames: usize) {
        self.sync();
        for n in &mut self.nodes {
            clear(&mut n.buf, frames);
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

    pub fn process(&mut self) {
        let p = &*self.params;
        let shared = &*self.shared;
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
        fx.gain.scale(from_db(m.gain_db), mic);
        fx.reduction.process(m.background, m.impact, mic);
        // Right before the gate: this is what the threshold is compared with.
        let raw = mic.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        fx.gate.process(m.gate, mic);
        shared.gate_open.store(fx.gate.open, Relaxed);
        shared.gate_level.store(db(raw).to_bits(), Relaxed);
        fx.eq.process(mic);
        fx.comp.process(m.compressor, mic);
        fx.smart.process(m.smart, mic);
        shared.write_tap(MIC, mic);
        shared.meter(MIC_METER, mic, m.out.gain());
        fx.to_out.add(m.out.gain(), mic, &mut self.mic_out);
        let side = if m.sidetone.on { m.sidetone.amount * m.sidetone.amount } else { 0.0 };
        fx.to_monitor.add(side, mic, &mut self.monitor);
        let stream = if p.streamer_mode { m.stream.gain() } else { 0.0 };
        fx.to_stream.add(stream, mic, &mut self.stream);

        self.master.scale(p.master.gain(), &mut self.monitor);
        self.stream_master.scale(p.stream_master.gain(), &mut self.stream);
        let [l0, l1, l2] = &mut self.limiters;
        l0.process(&mut self.monitor);
        l1.process(&mut self.stream);
        l2.process(&mut self.mic_out);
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
}

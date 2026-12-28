//! The mixer itself. No devices in here: audio goes in, mixes come out.
use crate::dsp::{db, dynamics::*, eq::EqChain, feedback::HowlGuard, from_db, noise::*, spatial::Virtualizer};
use crate::params::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const MIC: usize = CHANNELS;
pub const TAP: usize = 4096;

/// Shared between the audio thread and the window.
pub struct Shared {
    params: Mutex<Arc<Params>>,
    version: AtomicU32,
    /// Peak level: four channels, mic, master, stream.
    meters: [AtomicU32; CHANNELS + 3],
    /// Which source the spectrum display is looking at.
    pub tap_source: AtomicUsize,
    tap: Mutex<Vec<f32>>,
    pub gate_open: AtomicBool,
    pub gate_level: AtomicU32,
    pub dewhine: AtomicBool,
    /// Loudness of the whine being removed from the mic.
    pub whine: AtomicU32,
    /// How far "Hear yourself" is turned down to stop a howl; 1 is not at all.
    pub howl_ceiling: AtomicU32,
}

pub const MASTER_METER: usize = CHANNELS + 1;
pub const STREAM_METER: usize = CHANNELS + 2;

impl Shared {
    pub fn new(p: Params) -> Arc<Self> {
        Arc::new(Self {
            dewhine: AtomicBool::new(p.mic.dewhine),
            whine: AtomicU32::new(0),
            howl_ceiling: AtomicU32::new(1f32.to_bits()),
            params: Mutex::new(Arc::new(p)),
            version: AtomicU32::new(1),
            meters: Default::default(),
            tap_source: AtomicUsize::new(0),
            tap: Mutex::new(vec![0.0; TAP]),
            gate_open: AtomicBool::new(true),
            gate_level: AtomicU32::new((-60f32).to_bits()),
        })
    }

    pub fn set_params(&self, p: &Params) {
        self.dewhine.store(p.mic.dewhine, Relaxed);
        *self.params.lock().unwrap() = Arc::new(p.clone());
        self.version.fetch_add(1, Relaxed);
    }

    /// Highest peak since the last call.
    pub fn take_meter(&self, i: usize) -> f32 {
        f32::from_bits(self.meters[i].swap(0, Relaxed))
    }

    fn meter(&self, i: usize, buf: &[f32], gain: f32) {
        let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs())) * gain;
        if peak > f32::from_bits(self.meters[i].load(Relaxed)) {
            self.meters[i].store(peak.to_bits(), Relaxed);
        }
    }

    pub fn read_tap(&self) -> Vec<f32> {
        self.tap.lock().unwrap().clone()
    }

    fn write_tap(&self, i: usize, buf: &[f32]) {
        if self.tap_source.load(Relaxed) != i {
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

#[derive(Default)]
struct ChannelFx {
    eq: EqChain,
    denoise: AiDenoise,
    gate: NoiseGate,
    comp: Compressor,
    smart: SmartVolume,
    spatial: Virtualizer,
}

#[derive(Default)]
struct MicFx {
    eq: EqChain,
    denoise: AiDenoise,
    reduction: NoiseReduction,
    gate: NoiseGate,
    comp: Compressor,
    smart: SmartVolume,
    guard: HowlGuard,
    side_was: f32,
    side: Vec<f32>,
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

/// One block of audio, interleaved stereo. Inputs are overwritten.
#[derive(Default)]
pub struct Block {
    pub channels: [Vec<f32>; CHANNELS],
    pub mic: Vec<f32>,
    pub monitor: Vec<f32>,
    pub stream: Vec<f32>,
    pub mic_out: Vec<f32>,
}

impl Block {
    pub fn reset(&mut self, frames: usize) {
        let all = self.channels.iter_mut();
        for b in all.chain([&mut self.mic, &mut self.monitor, &mut self.stream, &mut self.mic_out]) {
            b.clear();
            b.resize(frames * 2, 0.0);
        }
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    params: Arc<Params>,
    version: u32,
    fx: [ChannelFx; CHANNELS],
    mic: MicFx,
    boost: [Glide; CHANNELS],
    mic_gain: Glide,
    to_monitor: [Glide; CHANNELS + 1],
    to_stream: [Glide; CHANNELS + 1],
    to_mic_out: Glide,
    master: Glide,
    stream_master: Glide,
    limiters: [Limiter; 3],
}

impl Engine {
    pub fn new(shared: Arc<Shared>) -> Self {
        let params = shared.params.lock().unwrap().clone();
        Self {
            params,
            shared,
            version: 0,
            fx: Default::default(),
            mic: Default::default(),
            boost: Default::default(),
            mic_gain: Glide::default(),
            to_monitor: Default::default(),
            to_stream: Default::default(),
            to_mic_out: Glide::default(),
            master: Glide::default(),
            stream_master: Glide::default(),
            limiters: Default::default(),
        }
    }

    pub fn process(&mut self, b: &mut Block) {
        let version = self.shared.version.load(Relaxed);
        if version != self.version {
            if let Ok(p) = self.shared.params.try_lock() {
                self.params = p.clone();
                self.version = version;
                for (fx, s) in self.fx.iter_mut().zip(&self.params.strips) {
                    fx.eq.set(&s.eq);
                }
                self.mic.eq.set(&self.params.mic.eq);
            }
        }
        let p = &*self.params;

        for i in 0..CHANNELS {
            let (s, fx, buf) = (&p.strips[i], &mut self.fx[i], &mut b.channels[i]);
            if i == CHAT {
                fx.denoise.process(s.denoise, false, buf);
                fx.gate.process(s.gate, buf);
                fx.comp.process(s.compressor, buf);
            }
            fx.eq.process(buf);
            fx.smart.process(s.smart, buf);
            fx.spatial.process(s.spatial, buf);
            self.boost[i].scale(from_db(s.boost_db), buf);
            self.shared.write_tap(i, buf);
            let mon = s.monitor.gain() * chatmix_gain(p.chatmix, i);
            self.shared.meter(i, buf, mon);
            self.to_monitor[i].add(mon, buf, &mut b.monitor);
            let stream = if p.streamer_mode { s.stream.gain() } else { mon };
            self.to_stream[i].add(stream, buf, &mut b.stream);
        }

        let m = &p.mic;
        let fx = &mut self.mic;
        self.mic_gain.scale(from_db(m.gain_db), &mut b.mic);
        // Before the gate, so the meter shows what the threshold is compared with.
        let raw = b.mic.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        fx.denoise.process(m.denoise, true, &mut b.mic);
        fx.reduction.process(m.background, m.impact, &mut b.mic);
        fx.gate.process(m.gate, &mut b.mic);
        self.shared.gate_open.store(fx.gate.open, Relaxed);
        self.shared.gate_level.store(db(raw).to_bits(), Relaxed);
        fx.eq.process(&mut b.mic);
        fx.comp.process(m.compressor, &mut b.mic);
        fx.smart.process(m.smart, &mut b.mic);
        self.shared.write_tap(MIC, &b.mic);
        self.shared.meter(MIC, &b.mic, m.out.gain());
        self.to_mic_out.add(m.out.gain(), &b.mic, &mut b.mic_out);
        let side = if m.sidetone.on { m.sidetone.amount * m.sidetone.amount } else { 0.0 };
        if side < fx.side_was {
            fx.guard.reset();
        }
        fx.side_was = side;
        if side > 0.0 {
            fx.side.clear();
            fx.side.extend_from_slice(&b.mic);
            fx.guard.process(&mut fx.side);
            self.to_monitor[MIC].add(side, &fx.side, &mut b.monitor);
        } else {
            self.to_monitor[MIC].add(0.0, &b.mic, &mut b.monitor);
        }
        self.shared.howl_ceiling.store(fx.guard.ceiling().to_bits(), Relaxed);
        let stream = if p.streamer_mode { m.stream.gain() } else { 0.0 };
        self.to_stream[MIC].add(stream, &b.mic, &mut b.stream);

        self.master.scale(p.master.gain(), &mut b.monitor);
        self.stream_master.scale(p.stream_master.gain(), &mut b.stream);
        let [l0, l1, l2] = &mut self.limiters;
        l0.process(&mut b.monitor);
        l1.process(&mut b.stream);
        l2.process(&mut b.mic_out);
        self.shared.meter(MASTER_METER, &b.monitor, 1.0);
        self.shared.meter(STREAM_METER, &b.stream, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one second with a constant level on every input; returns the final
    /// (monitor, stream, mic) levels.
    fn run(p: Params, inputs: [f32; CHANNELS], mic: f32) -> (f32, f32, f32) {
        let mut e = Engine::new(Shared::new(p));
        let mut b = Block::default();
        for _ in 0..100 {
            b.reset(480);
            for (c, v) in b.channels.iter_mut().zip(inputs) {
                c.fill(v);
            }
            b.mic.fill(mic);
            e.process(&mut b);
        }
        (b.monitor[900], b.stream[900], b.mic_out[900])
    }

    fn quiet_mic() -> Params {
        let mut p = Params::default();
        p.mic.denoise.on = false;
        p
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn channels_sum_and_mic_stays_out_of_your_headphones() {
        let (mon, _, mic) = run(quiet_mic(), [0.1, 0.05, 0.02, 0.01], 0.3);
        assert!(near(mon, 0.18), "{mon}");
        assert!(near(mic, 0.3), "{mic}");
    }

    #[test]
    fn stream_mix_is_independent_of_yours() {
        let mut p = quiet_mic();
        p.streamer_mode = true;
        p.strips[CHAT].stream.mute = true;
        p.strips[GAME].monitor.level = 0.5;
        let (mon, stream, _) = run(p, [0.2, 0.1, 0.0, 0.0], 0.05);
        assert!(near(mon, 0.2 * 0.25 + 0.1), "{mon}");
        assert!(near(stream, 0.2 + 0.05), "{stream}");
    }

    #[test]
    fn chatmix_ends_leave_only_one_side() {
        for (mix, want) in [(-1.0, 0.2), (0.0, 0.3), (1.0, 0.1)] {
            let mut p = quiet_mic();
            p.chatmix = mix;
            let (mon, _, _) = run(p, [0.2, 0.1, 0.0, 0.0], 0.0);
            assert!(near(mon, want), "chatmix {mix}: {mon}");
        }
    }

    #[test]
    fn mute_and_sidetone() {
        let mut p = quiet_mic();
        p.mic.out.mute = true;
        p.mic.sidetone = Toggle { on: true, amount: 1.0 };
        p.strips[GAME].monitor.mute = true;
        let (mon, _, mic) = run(p, [0.4, 0.0, 0.0, 0.0], 0.1);
        assert!(near(mic, 0.0) && near(mon, 0.1), "{mon} {mic}");
    }

    #[test]
    fn everything_on_stays_finite_and_fast() {
        let mut p = Params { streamer_mode: true, ..Default::default() };
        for s in &mut p.strips {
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
        let mut e = Engine::new(Shared::new(p));
        let mut b = Block::default();
        let mut s = 1u32;
        let t = std::time::Instant::now();
        for _ in 0..300 {
            b.reset(480);
            for v in b.channels.iter_mut().flatten().chain(&mut b.mic) {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (s >> 16) as f32 / 32768.0 - 1.0;
            }
            e.process(&mut b);
            assert!(b.monitor.iter().chain(&b.stream).chain(&b.mic_out).all(|v| v.abs() <= 1.0));
        }
        println!("everything on: {:.1}% of one core", t.elapsed().as_secs_f32() / 3.0 * 100.0);
    }
}

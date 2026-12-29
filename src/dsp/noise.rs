use crate::params::{Denoise, Engine, Toggle};
use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::Array2;
use nnnoiseless::DenoiseState;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

const FRAME: usize = DenoiseState::FRAME_SIZE;

/// RNNoise, a small recurrent network trained to keep speech and drop
/// everything else. One frame of delay.
struct Rnn(Box<DenoiseState<'static>>);

impl Rnn {
    fn new() -> Self {
        Self(DenoiseState::new())
    }

    /// Returns how sure it is, from 0 to 1, that someone speaks.
    fn run(&mut self, x: &mut [f32; FRAME]) -> f32 {
        // It expects the range of 16-bit samples.
        let loud = x.map(|v| v * 32768.0);
        let voice = self.0.process_frame(x, &loud);
        x.iter_mut().for_each(|v| *v /= 32768.0);
        voice
    }
}

/// DeepFilterNet 3, a much larger network. Three frames of delay.
struct Strong {
    model: DfTract,
    input: Array2<f32>,
    output: Array2<f32>,
}

impl Strong {
    /// Takes about half a second.
    fn new() -> Option<Self> {
        // By itself it leaves parts of the network out while it is very sure of
        // a voice or of noise. Those parts remember what came before, and what
        // they missed made holes in the voice for a while: up to half of it
        // dropped out when somebody typed. So nothing is ever left out.
        let whole = RuntimeParams::default_with_ch(1).with_thresholds(-100.0, 100.0, 100.0);
        let made = DfTract::new(DfParams::default(), &whole);
        let model = made.map_err(|e| note!("The strong noise cancellation couldn't start: {e}")).ok()?;
        (model.hop_size == FRAME).then(|| Self { model, input: Array2::zeros((1, FRAME)), output: Array2::zeros((1, FRAME)) })
    }

    /// Returns its guess of how far the voice is above the noise, in decibels
    /// from -15 to 35.
    fn run(&mut self, x: &mut [f32; FRAME]) -> f32 {
        self.input.iter_mut().zip(x.iter()).for_each(|(i, x)| *i = *x);
        match self.model.process(self.input.view(), self.output.view_mut()) {
            Ok(voice) => {
                x.iter_mut().zip(&self.output).for_each(|(x, o)| *x = *o);
                voice
            }
            Err(_) => {
                x.fill(0.0);
                -15.0
            }
        }
    }
}

/// A loud key press makes the networks turn a voice down together with it, for
/// a few hundredths of a second: words get holes. This one knows how loud the
/// voice was right before, and fills a hole up to that from the original. What
/// is left of the key press is then never louder than the voice that covers it.
/// Where nobody spoke there is nothing to fill, so the key press stays away.
struct Bridge {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    /// Original and cleaned, the last `BRIDGE` samples of each.
    from: [Vec<f32>; 2],
    spec: [Vec<Complex32>; 2],
    overlap: Vec<f32>,
    edges: Vec<usize>,
    /// How loud the voice was lately, in each band.
    voice: Vec<f32>,
    high: f32,
    left: u32,
}

const BRIDGE: usize = 480;
const HALF: usize = BRIDGE / 2;

impl Bridge {
    fn new() -> Self {
        let mut pl = RealFftPlanner::new();
        let bins = HALF + 1;
        // 100 Hz each; wider further up, as we hear.
        let mut edges = vec![1];
        while *edges.last().unwrap() < bins {
            let e = *edges.last().unwrap();
            edges.push((e + 1).max((e as f32 * 1.25) as usize).min(bins));
        }
        let n = edges.len() - 1;
        Self {
            fwd: pl.plan_fft_forward(BRIDGE),
            inv: pl.plan_fft_inverse(BRIDGE),
            window: (0..BRIDGE).map(|i| (std::f32::consts::PI * i as f32 / BRIDGE as f32).sin()).collect(),
            from: [vec![0.0; BRIDGE], vec![0.0; BRIDGE]],
            spec: [vec![Complex32::default(); bins], vec![Complex32::default(); bins]],
            overlap: vec![0.0; BRIDGE],
            edges,
            voice: vec![0.0; n],
            high: 0.0,
            left: 0,
        }
    }

    /// `dry` and `x` belong to the same moment. What comes back is `HALF` later.
    fn run(&mut self, dry: &[f32; FRAME], x: &mut [f32; FRAME]) {
        for h in 0..FRAME / HALF {
            let part = h * HALF..(h + 1) * HALF;
            for (from, new) in self.from.iter_mut().zip([&dry[part.clone()], &x[part.clone()]]) {
                from.copy_within(HALF.., 0);
                from[HALF..].copy_from_slice(new);
            }
            for (from, spec) in self.from.iter().zip(&mut self.spec) {
                let mut t: [f32; BRIDGE] = std::array::from_fn(|i| from[i] * self.window[i]);
                let _ = self.fwd.process(&mut t, spec);
            }
            self.fill();
            let mut t = [0.0f32; BRIDGE];
            self.spec[1][0].im = 0.0;
            self.spec[1][HALF].im = 0.0;
            let _ = self.inv.process(&mut self.spec[1], &mut t);
            for ((o, t), w) in self.overlap.iter_mut().zip(&t).zip(&self.window) {
                *o += t * w / BRIDGE as f32;
            }
            x[part].copy_from_slice(&self.overlap[..HALF]);
            self.overlap.copy_within(HALF.., 0);
            self.overlap[HALF..].fill(0.0);
        }
    }

    fn fill(&mut self) {
        let [dry, clean] = &mut self.spec;
        let sum = |s: &[Complex32]| s.iter().map(|c| c.norm_sqr()).sum::<f32>();
        // A key press is a jump in the highs, above 2 kHz.
        let high = sum(&dry[20..]);
        if high > self.high * 4.0 + 1e-4 {
            self.left = 8;
        }
        self.high += (high.min(self.high * 4.0 + 1e-3) - self.high) * 0.2;
        let click = self.left > 0;
        self.left = self.left.saturating_sub(1);
        for (b, e) in self.edges.windows(2).enumerate() {
            let (d, c) = (sum(&dry[e[0]..e[1]]), sum(&clean[e[0]..e[1]]));
            let v = &mut self.voice[b];
            if !click {
                *v += (c - *v) * 0.35;
                continue;
            }
            // It may be the end of the word.
            *v = c.min(*v * 2.0).max(*v * 0.88);
            let want = v.min(d);
            if want > c {
                let more = (want / d).sqrt() - (c / d).sqrt();
                clean[e[0]..e[1]].iter_mut().zip(&dry[e[0]..e[1]]).for_each(|(c, d)| *c += d * more);
            }
        }
    }
}

/// AI noise cancellation for your own voice, mono.
#[derive(Default)]
pub struct MicCleaner {
    /// What the rest was made for.
    made: Option<(Engine, bool, bool)>,
    strong: Option<Strong>,
    light: Option<Rnn>,
    second: Option<Rnn>,
    bridge: Option<Bridge>,
    input: Vec<f32>,
    /// The original, waiting for the networks to catch up.
    dry: VecDeque<f32>,
    late: VecDeque<f32>,
    output: VecDeque<f32>,
    /// Time since the last word, and how open the mic is.
    quiet_ms: f32,
    open: f32,
}

impl MicCleaner {
    fn make(&mut self, p: Denoise) {
        // The big one is kept when only something after it changes.
        let strong = self.strong.take();
        *self = Self { made: Some((p.engine, p.cleanup, p.smooth)), open: 1.0, ..Default::default() };
        if p.engine == Engine::Strong {
            self.strong = strong.or_else(Strong::new);
        }
        if self.strong.is_none() {
            self.light = Some(Rnn::new());
        }
        self.second = p.cleanup.then(Rnn::new);
        self.bridge = p.smooth.then(Bridge::new);
        self.late.extend(std::iter::repeat_n(0.0, if self.bridge.is_some() { HALF } else { 0 }));
        let delay = if self.strong.is_some() { 3 } else { 1 } + p.cleanup as usize;
        self.dry.extend(std::iter::repeat_n(0.0, delay * FRAME));
        self.output.extend(std::iter::repeat_n(0.0, FRAME));
        self.input.reserve(FRAME);
    }

    pub fn process(&mut self, p: Denoise, buf: &mut [f32]) {
        if !p.on {
            if self.made.is_some() {
                *self = Self::default();
            }
            return;
        }
        if self.made != Some((p.engine, p.cleanup, p.smooth)) {
            self.make(p);
        }
        for f in buf.chunks_exact_mut(2) {
            self.input.push(f[0]);
            if self.input.len() == FRAME {
                self.frame(p);
            }
            f.fill(self.output.pop_front().unwrap_or(0.0));
        }
    }

    fn frame(&mut self, p: Denoise) {
        let mut x: [f32; FRAME] = std::array::from_fn(|i| self.input[i]);
        self.dry.extend(self.input.drain(..));
        let speaks = match (&mut self.strong, &mut self.light) {
            (Some(s), _) => s.run(&mut x) >= p.voice * 35.0 - 15.0,
            (None, Some(l)) => l.run(&mut x) >= p.voice,
            (None, None) => true,
        };
        if let Some(s) = &mut self.second {
            s.run(&mut x);
        }
        let dry: [f32; FRAME] = std::array::from_fn(|_| self.dry.pop_front().unwrap_or(0.0));
        if let Some(b) = &mut self.bridge {
            b.run(&dry, &mut x);
        }
        self.late.extend(dry);
        self.quiet_ms = if speaks || p.voice <= 0.0 { 0.0 } else { self.quiet_ms + 10.0 };
        // Opens in 5 ms, closes in 30.
        let step = if self.quiet_ms <= p.hold_ms { 1.0 / 240.0 } else { -1.0 / 1440.0 };
        let wet = p.amount.clamp(0.0, 1.0);
        for clean in x {
            self.open = (self.open + step).clamp(0.0, 1.0);
            let dry = self.late.pop_front().unwrap_or(0.0);
            self.output.push_back(dry * (1.0 - wet) + clean * self.open * wet);
        }
    }
}

struct Voice {
    net: Rnn,
    input: Vec<f32>,
    /// Original audio lined up with the network's one-frame delay.
    dry: [f32; FRAME],
    output: VecDeque<f32>,
}

impl Voice {
    fn new() -> Self {
        Self {
            net: Rnn::new(),
            input: Vec::with_capacity(FRAME),
            dry: [0.0; FRAME],
            output: std::iter::repeat_n(0.0, FRAME).collect(),
        }
    }

    fn run(&mut self, x: f32, wet: f32) -> f32 {
        self.input.push(x);
        if self.input.len() == FRAME {
            let new: [f32; FRAME] = std::array::from_fn(|i| self.input[i]);
            let mut clean = new;
            self.net.run(&mut clean);
            for (c, d) in clean.iter().zip(&self.dry) {
                self.output.push_back(d * (1.0 - wet) + c * wet);
            }
            self.dry = new;
            self.input.clear();
        }
        self.output.pop_front().unwrap_or(0.0)
    }
}

/// The light network for a channel, in stereo.
#[derive(Default)]
pub struct AiDenoise {
    voices: Option<[Voice; 2]>,
}

impl AiDenoise {
    pub fn process(&mut self, p: Toggle, buf: &mut [f32]) {
        if !p.on {
            self.voices = None;
            return;
        }
        let voices = self.voices.get_or_insert_with(|| [Voice::new(), Voice::new()]);
        for f in buf.chunks_exact_mut(2) {
            for (v, s) in voices.iter_mut().zip(f) {
                *s = v.run(*s, p.amount);
            }
        }
    }
}

const N: usize = 512;
const HOP: usize = N / 4;
const BINS: usize = N / 2 + 1;

/// Classic mono noise reduction: `background` learns and removes steady noise,
/// `impact` ducks sudden broadband clicks that stand out from the voice.
pub struct NoiseReduction {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    input: VecDeque<f32>,
    overlap: Vec<f32>,
    output: VecDeque<f32>,
    pending: usize,
    time: Vec<f32>,
    spec: Vec<Complex32>,
    noise: Vec<f32>,
    gains: Vec<f32>,
    smooth: Vec<f32>,
    high_avg: f32,
    click: f32,
    primed: bool,
}

impl Default for NoiseReduction {
    fn default() -> Self {
        let mut pl = RealFftPlanner::new();
        Self {
            fwd: pl.plan_fft_forward(N),
            inv: pl.plan_fft_inverse(N),
            window: (0..N)
                .map(|i| (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).sqrt())
                .collect(),
            input: std::iter::repeat_n(0.0, N).collect(),
            overlap: vec![0.0; N],
            output: std::iter::repeat_n(0.0, HOP).collect(),
            pending: 0,
            time: vec![0.0; N],
            spec: vec![Complex32::default(); BINS],
            noise: vec![0.0; BINS],
            gains: vec![1.0; BINS],
            smooth: vec![0.0; BINS],
            high_avg: 0.0,
            click: 1.0,
            primed: false,
        }
    }
}

impl NoiseReduction {
    pub fn process(&mut self, background: Toggle, impact: Toggle, buf: &mut [f32]) {
        if !background.on && !impact.on {
            if self.primed {
                *self = Self::default();
            }
            return;
        }
        self.primed = true;
        for f in buf.chunks_exact_mut(2) {
            self.input.pop_front();
            self.input.push_back(f[0]);
            self.pending += 1;
            if self.pending == HOP {
                self.pending = 0;
                self.block(background, impact);
            }
            let y = self.output.pop_front().unwrap_or(0.0);
            f[0] = y;
            f[1] = y;
        }
    }

    fn block(&mut self, background: Toggle, impact: Toggle) {
        for ((t, x), w) in self.time.iter_mut().zip(&self.input).zip(&self.window) {
            *t = x * w;
        }
        let _ = self.fwd.process(&mut self.time, &mut self.spec);
        let floor = 1.0 - 0.95 * background.amount;
        let over = 1.0 + 2.0 * background.amount;
        for i in 0..BINS {
            let m = self.spec[i].norm();
            self.smooth[i] += (m - self.smooth[i]) * 0.2;
            let (s, n) = (self.smooth[i], &mut self.noise[i]);
            // Follows minimums down at once and rises about 5 dB per second.
            *n = if *n == 0.0 || s < *n { s } else { *n * 1.0015 };
            let want = if background.on {
                (1.0 - over * *n * 1.9 / m.max(1e-9)).clamp(floor, 1.0)
            } else {
                1.0
            };
            self.gains[i] += (want - self.gains[i]) * if want > self.gains[i] { 0.7 } else { 0.25 };
        }
        // A key press is a jump in the highs (above about 3 kHz).
        let split = 32;
        let high = self.spec[split..].iter().map(|c| c.norm()).sum::<f32>();
        let low = self.spec[2..split].iter().map(|c| c.norm()).sum::<f32>();
        let is_click = impact.on && high > self.high_avg * 3.5 + 1e-3 && high > low * 0.8;
        self.high_avg += (high - self.high_avg) * if is_click { 0.01 } else { 0.08 };
        let want = if is_click { 1.0 - 0.95 * impact.amount } else { 1.0 };
        self.click += (want - self.click) * if want < self.click { 1.0 } else { 0.12 };
        for (c, g) in self.spec.iter_mut().zip(&self.gains) {
            *c *= g * self.click;
        }
        self.spec[0].im = 0.0;
        self.spec[BINS - 1].im = 0.0;
        let _ = self.inv.process(&mut self.spec, &mut self.time);
        // sqrt-Hann twice at 75% overlap sums to 2.
        let scale = 1.0 / (N as f32 * 2.0);
        for ((o, t), w) in self.overlap.iter_mut().zip(&self.time).zip(&self.window) {
            *o += t * w * scale;
        }
        self.output.extend(&self.overlap[..HOP]);
        self.overlap.copy_within(HOP.., 0);
        self.overlap[N - HOP..].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (*seed >> 16) as f32 / 32768.0 - 1.0
    }
    fn rms(b: &[f32]) -> f32 {
        (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
    }
    fn noise(secs: usize, level: f32) -> Vec<f32> {
        let mut s = 7;
        (0..48_000 * secs).flat_map(|_| [rng(&mut s) * level; 2]).collect()
    }
    const OFF: Toggle = Toggle { on: false, amount: 0.0 };

    #[test]
    fn ai_removes_noise() {
        let mut b = noise(4, 0.05);
        let before = rms(&b);
        AiDenoise::default().process(Toggle { on: true, amount: 1.0 }, &mut b);
        let left = rms(&b[b.len() / 2..]) / before;
        // White noise is the hard case for a speech network.
        assert!(left < 0.3, "{left} of the noise is left");
    }

    #[test]
    fn ai_at_zero_strength_is_only_a_delay() {
        let x = noise(1, 0.1);
        let mut b = x.clone();
        AiDenoise::default().process(Toggle { on: true, amount: 0.0 }, &mut b);
        let shift = FRAME * 2 * 2;
        for i in 5000..20_000 {
            assert!((b[i + shift] - x[i]).abs() < 1e-4, "{i}");
        }
    }

    /// Short bursts like key presses, and quiet in between.
    fn keys(secs: usize) -> Vec<f32> {
        let mut s = 5;
        (0..48_000 * secs)
            .flat_map(|i| {
                let t = (i % 9_000) as f32 / 48_000.0;
                [rng(&mut s) * 0.3 * (-t * 220.0).exp() + rng(&mut s) * 0.0002; 2]
            })
            .collect()
    }

    /// Something like a voice with key presses in it: what is heard of the voice
    /// may not change from one moment to the next.
    #[test]
    fn key_presses_make_no_holes_in_a_voice() {
        let n = 48_000 * 6;
        // A buzz with the resonances of vowels that change, in syllables.
        let (mut phase, mut ring) = (0.0f32, [[0.0f32; 2]; 3]);
        let voice: Vec<f32> = (0..n).map(|i| {
            let t = i as f32 / 48_000.0;
            phase += (120.0 + 25.0 * (t * 2.3).sin()) / 48_000.0;
            let push = if phase >= 1.0 { phase -= 1.0; 1.0 } else { 0.0 };
            let hz = [500.0 + 220.0 * (t * 7.0).sin(), 1500.0 + 500.0 * (t * 5.0).cos(), 2600.0];
            let y: f32 = ring.iter_mut().zip(hz).map(|(r, f)| {
                let y = push + 1.985 * (std::f32::consts::TAU * f / 48_000.0).cos() * r[0] - 0.985 * r[1];
                *r = [y, r[0]];
                y
            }).sum();
            y * 0.03 * (0.6 + 0.4 * (t * 25.0).sin())
        }).collect();
        let typed = keys(6);
        let run = |p: Denoise, with: f32| {
            let mut b: Vec<f32> = voice.iter().zip(typed.chunks(2)).flat_map(|(v, k)| [v + k[0] * with; 2]).collect();
            let mut c = MicCleaner::default();
            b.chunks_mut(960).for_each(|b| c.process(p, b));
            // The part below 1 kHz, where the voice is and the keys hardly are.
            let mut low = 0.0;
            b.iter().step_by(2).map(|v| { low += (v - low) * 0.12; low }).collect::<Vec<f32>>()
        };
        for (name, p) in Denoise::PRESETS {
            let (plain, typed) = (run(p, 0.0), run(p, 0.5));
            let loud: Vec<(f32, f32)> = plain.chunks(480).zip(typed.chunks(480)).skip(150).map(|(a, b)| (rms(a), rms(b))).collect();
            let top = loud.iter().fold(0.0f32, |m, v| m.max(v.0));
            let spoken: Vec<_> = loud.iter().filter(|v| v.0 > top * 0.1).collect();
            let holes = spoken.iter().filter(|v| v.1 < v.0 * 0.5).count() as f32 / spoken.len() as f32;
            println!("{name}: {:.1}% of {} moments lose half", holes * 100.0, spoken.len());
            assert!(spoken.len() > 200 && holes < 0.03, "{name}: {holes}");
        }
    }

    /// What the owner heard: at 100% the light one lets key presses through.
    #[test]
    fn the_strong_engine_removes_key_presses() {
        let half = |p: Denoise| {
            let mut b = keys(5);
            let before = rms(&b);
            let mut cleaner = MicCleaner::default();
            b.chunks_mut(960).for_each(|part| cleaner.process(p, part));
            rms(&b[b.len() / 2..]) / before
        };
        let [light, natural, balanced, aggressive] = Denoise::PRESETS.map(|p| half(p.1));
        println!("left of key presses: {light} {natural} {balanced} {aggressive}");
        assert!(natural < 0.01 && balanced < 0.01 && aggressive < 0.01);
        assert!(natural < light / 10.0);
    }

    #[test]
    fn at_full_strength_nothing_of_the_original_is_left_in() {
        // Without a voice the mic closes, and then there is only silence.
        let p = Denoise { voice: 1.0, hold_ms: 0.0, ..Default::default() };
        for engine in [Engine::Strong, Engine::Light] {
            let mut b = noise(3, 0.05);
            MicCleaner::default().process(Denoise { engine, ..p }, &mut b);
            assert!(b[b.len() / 2..].iter().all(|v| *v == 0.0), "{engine:?}");
        }
    }

    #[test]
    fn strength_mixes_in_the_original_at_the_right_moment() {
        for (smooth, (engine, cleanup, frames)) in [false, true].into_iter().flat_map(|s| [s; 4]).zip([0, 1].iter().flat_map(|_| [(Engine::Strong, true, 5), (Engine::Strong, false, 4), (Engine::Light, true, 3), (Engine::Light, false, 2)])) {
            let x = noise(1, 0.1);
            let mut b = x.clone();
            MicCleaner::default().process(Denoise { amount: 0.0, engine, cleanup, smooth, ..Default::default() }, &mut b);
            let shift = FRAME * 2 * frames + if smooth { HALF * 2 } else { 0 };
            assert!((5000..20_000).all(|i| (b[i + shift] - x[i]).abs() < 1e-6), "{engine:?} {cleanup}");
        }
    }

    #[test]
    fn background_removes_steady_noise_but_keeps_tone_bursts() {
        let mut b = noise(4, 0.01);
        let quiet = rms(&b);
        for (i, f) in b.chunks_exact_mut(2).enumerate() {
            if (144_000..168_000).contains(&i) {
                let t = (i as f32 * 0.13).sin() * 0.2;
                f[0] += t;
                f[1] += t;
            }
        }
        NoiseReduction::default().process(Toggle { on: true, amount: 1.0 }, OFF, &mut b);
        let left = rms(&b[2 * 96_000..2 * 140_000]) / quiet;
        assert!(left < 0.4, "{left} of the noise is left");
        assert!(rms(&b[2 * 150_000..2 * 165_000]) > 0.12);
    }

    #[test]
    fn impact_softens_clicks_and_not_a_steady_voice() {
        let mk = |clicks: bool| {
            let mut s = 3;
            (0..96_000usize)
                .flat_map(|i| {
                    let voice = (i as f32 * 0.03).sin() * 0.05;
                    let c = if clicks && i % 24_000 > 23_000 && i % 24_000 < 23_200 { rng(&mut s) * 0.5 } else { 0.0 };
                    [voice + c; 2]
                })
                .collect::<Vec<f32>>()
        };
        let peak = |b: &[f32]| b[20_000..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let p = Toggle { on: true, amount: 1.0 };
        let (mut with, mut without) = (mk(true), mk(false));
        NoiseReduction::default().process(OFF, p, &mut with);
        NoiseReduction::default().process(OFF, p, &mut without);
        assert!(peak(&with) < 0.25, "{}", peak(&with));
        assert!((rms(&without[20_000..]) / rms(&mk(false)[20_000..]) - 1.0).abs() < 0.03);
    }
}

use crate::params::Toggle;
use nnnoiseless::DenoiseState;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

const FRAME: usize = DenoiseState::FRAME_SIZE;

struct Voice {
    state: Box<DenoiseState<'static>>,
    input: Vec<f32>,
    /// Original audio lined up with the network's one-frame delay.
    dry: [f32; FRAME],
    output: VecDeque<f32>,
}

impl Voice {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            input: Vec::with_capacity(FRAME),
            dry: [0.0; FRAME],
            output: std::iter::repeat_n(0.0, FRAME).collect(),
        }
    }

    fn run(&mut self, x: f32, wet: f32) -> f32 {
        self.input.push(x * 32768.0);
        if self.input.len() == FRAME {
            let mut clean = [0.0; FRAME];
            self.state.process_frame(&mut clean, &self.input);
            for (c, d) in clean.iter().zip(&self.dry) {
                self.output.push_back((d + (c - d) * wet) / 32768.0);
            }
            self.dry.copy_from_slice(&self.input);
            self.input.clear();
        }
        self.output.pop_front().unwrap_or(0.0)
    }
}

/// AI noise cancellation: a small recurrent network (RNNoise) trained to keep
/// speech and drop everything else.
#[derive(Default)]
pub struct AiDenoise {
    voices: Option<[Voice; 2]>,
}

impl AiDenoise {
    /// `mono` runs one network and copies it to both sides.
    pub fn process(&mut self, p: Toggle, mono: bool, buf: &mut [f32]) {
        if !p.on {
            self.voices = None;
            return;
        }
        let [a, b] = self.voices.get_or_insert_with(|| [Voice::new(), Voice::new()]);
        for f in buf.chunks_exact_mut(2) {
            f[0] = a.run(f[0], p.amount);
            f[1] = if mono { f[0] } else { b.run(f[1], p.amount) };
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
        AiDenoise::default().process(Toggle { on: true, amount: 1.0 }, true, &mut b);
        let left = rms(&b[b.len() / 2..]) / before;
        // White noise is the hard case for a speech network.
        assert!(left < 0.3, "{left} of the noise is left");
    }

    #[test]
    fn ai_at_zero_strength_is_only_a_delay() {
        let x = noise(1, 0.1);
        let mut b = x.clone();
        AiDenoise::default().process(Toggle { on: true, amount: 0.0 }, false, &mut b);
        let shift = FRAME * 2 * 2;
        for i in 5000..20_000 {
            assert!((b[i + shift] - x[i]).abs() < 1e-4, "{i}");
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

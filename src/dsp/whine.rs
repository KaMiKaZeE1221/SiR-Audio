//! Removes the whine many USB microphones pick up from the USB bus itself,
//! which sends data 1000 times a second: a steady 1 kHz tone and its overtones.
//!
//! Each overtone is followed by a very slow canceller that subtracts only a tone
//! of constant pitch and phase. That is a notch about 1 Hz wide, far too narrow
//! to be heard in a voice. It has to see the microphone's samples before they are
//! matched to another device's clock, because that shifts the pitch.
use super::RATE;
use std::f64::consts::TAU;

const BASE: f64 = 1000.0;
const COUNT: usize = 20;
/// Width of each notch in Hz.
const WIDTH: f32 = 1.0;
/// Samples between exact phase updates, and between pitch corrections.
const STEP: u32 = 48;
const TRACK: u32 = 4800;
/// The mic's clock and the PC's never agree exactly; 500 parts per million is
/// the most USB allows.
const MAX_OFFSET: f64 = 500e-6;
/// Below this (-75 dB) there is nothing worth following.
const AUDIBLE: f32 = 1.8e-4;

#[derive(Clone, Copy, Default)]
struct Tone {
    /// Rotating reference, and how far it turns per sample.
    osc: [f32; 2],
    step: [f32; 2],
    weight: [f32; 2],
}

pub struct WhineFilter {
    tones: [Tone; COUNT],
    n: u32,
    /// Phase of the 1 kHz reference, in turns.
    phase: f64,
    offset: f64,
    last_angle: Option<f64>,
}

impl Default for WhineFilter {
    fn default() -> Self {
        let mut f = Self { tones: [Tone::default(); COUNT], n: 0, phase: 0.0, offset: 0.0, last_angle: None };
        f.aim();
        f
    }
}

impl WhineFilter {
    /// Recomputes every reference exactly, so rounding errors never add up.
    fn aim(&mut self) {
        let step = BASE * (1.0 + self.offset) / RATE as f64;
        for (i, t) in self.tones.iter_mut().enumerate() {
            let k = (i + 1) as f64;
            let turn = |turns: f64| {
                let (s, c) = (TAU * turns.fract()).sin_cos();
                [c as f32, s as f32]
            };
            t.osc = turn(k * self.phase);
            t.step = turn(k * step);
        }
    }

    /// If the whine is slightly off pitch, the weights turn slowly. Their speed
    /// tells how far off it is.
    fn track(&mut self) {
        let w = self.tones[0].weight;
        if w[0].hypot(w[1]) < AUDIBLE {
            self.last_angle = None;
            return;
        }
        let angle = (w[1] as f64).atan2(w[0] as f64) / TAU;
        if let Some(last) = self.last_angle {
            let turned = angle - last;
            let turned = turned - turned.round();
            // A big jump is speech passing through, not a drifting clock.
            if turned.abs() < 0.06 {
                let hz = -turned * RATE as f64 / TRACK as f64;
                self.offset = (self.offset + 0.15 * hz / BASE).clamp(-MAX_OFFSET, MAX_OFFSET);
            }
        }
        self.last_angle = Some(angle);
    }

    /// Interleaved stereo carrying one microphone.
    pub fn process(&mut self, buf: &mut [f32]) {
        let rate = WIDTH * std::f32::consts::TAU / RATE;
        for f in buf.chunks_exact_mut(2) {
            let mut whine = 0.0;
            for t in &self.tones {
                whine += t.osc[0] * t.weight[0] + t.osc[1] * t.weight[1];
            }
            let left = (f[0] + f[1]) * 0.5 - whine;
            for t in &mut self.tones {
                let [c, s] = t.osc;
                t.weight[0] += rate * left * c;
                t.weight[1] += rate * left * s;
                t.osc = [c * t.step[0] - s * t.step[1], s * t.step[0] + c * t.step[1]];
            }
            f[0] -= whine;
            f[1] -= whine;
            self.n += 1;
            if self.n % STEP == 0 {
                self.phase = (self.phase + STEP as f64 * BASE * (1.0 + self.offset) / RATE as f64).fract();
                if self.n == TRACK {
                    self.n = 0;
                    self.track();
                }
                self.aim();
            }
        }
        if !self.tones[0].weight[0].is_finite() {
            *self = Self::default();
        }
    }

    /// How loud the removed whine is (peak of its strongest part).
    pub fn level(&self) -> f32 {
        self.tones.iter().map(|t| t.weight[0].hypot(t.weight[1])).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{db, from_db};

    fn rms(b: &[f32]) -> f32 {
        (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
    }

    /// As measured on an AVerMedia AM310: 1 kHz at -43 dB, 2 kHz at -52, 3 kHz at -60.
    fn whine(n: usize, pitch: f64) -> f32 {
        let t = |k: f64, level: f32| from_db(level) * (TAU * (k * pitch * n as f64 / RATE as f64).fract() + k).sin() as f32;
        t(1.0, -43.0) + t(2.0, -52.0) + t(3.0, -60.0)
    }

    fn voice(secs: usize) -> Vec<f32> {
        // Glides between 120 and 240 Hz, so its overtones sweep across 1, 2 and 3 kHz.
        let (mut phase, mut out) = (0.0f64, Vec::new());
        for n in 0..48_000 * secs {
            phase = (phase + (180.0 + 60.0 * (n as f64 / 16_000.0).sin()) / RATE as f64).fract();
            let v = (1..25).map(|k| (TAU * (phase * k as f64).fract()).sin() / k as f64).sum::<f64>() * 0.1;
            out.extend([v as f32; 2]);
        }
        out
    }

    #[test]
    fn usb_whine_goes_away_even_when_the_clocks_disagree() {
        // The AM310's clock is 89 parts per million off.
        for pitch in [1000.0, 1000.05, 999.911, 1000.3] {
            let mut b: Vec<f32> = (0..48_000 * 10).flat_map(|n| [whine(n, pitch); 2]).collect();
            let before = rms(&b);
            WhineFilter::default().process(&mut b);
            let drop = db(rms(&b[b.len() - 96_000..]) / before);
            assert!(drop < -35.0, "{pitch} Hz: only {drop:.1} dB quieter");
        }
    }

    #[test]
    fn voice_is_left_alone() {
        let clean = voice(6);
        let mut out = clean.clone();
        WhineFilter::default().process(&mut out);
        let change: Vec<f32> = out.iter().zip(&clean).map(|(a, b)| a - b).collect();
        let change = db(rms(&change) / rms(&clean));
        assert!(change < -30.0, "voice changed by {change:.1} dB");
    }

    #[test]
    fn whine_under_a_voice_goes_away_too() {
        let clean = voice(12);
        let mut b: Vec<f32> = clean.chunks(2).enumerate().flat_map(|(n, v)| [v[0] + whine(n, 999.911); 2]).collect();
        WhineFilter::default().process(&mut b);
        let from = b.len() - 192_000;
        let rest: Vec<f32> = b[from..].iter().zip(&clean[from..]).map(|(a, c)| a - c).collect();
        let noise = db(rms(&rest));
        assert!(noise < -55.0, "{noise:.1} dB left next to the voice, the whine alone is -46");
    }
}

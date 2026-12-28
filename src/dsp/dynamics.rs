use super::{coef, db, from_db};
use crate::params::{Gate, Smart, Toggle};
use std::collections::VecDeque;

fn frame_peak(f: &[f32]) -> f32 {
    f[0].abs().max(f[1].abs())
}

/// Evens out loud and quiet speech, with make-up gain.
#[derive(Default)]
pub struct Compressor {
    env: f32,
}

impl Compressor {
    pub fn process(&mut self, p: Toggle, buf: &mut [f32]) {
        if !p.on || p.amount <= 0.0 {
            self.env = 0.0;
            return;
        }
        let threshold = -12.0 - 24.0 * p.amount;
        let slope = 1.0 - 1.0 / (1.5 + 4.5 * p.amount);
        let makeup = -threshold * slope * 0.45;
        let (attack, release) = (coef(4.0), coef(140.0));
        for f in buf.chunks_exact_mut(2) {
            let x = frame_peak(f);
            self.env += (x - self.env) * if x > self.env { attack } else { release };
            let over = (db(self.env) - threshold).max(0.0);
            let g = from_db(makeup - over * slope);
            f[0] *= g;
            f[1] *= g;
        }
    }
}

/// Silences the signal between words.
pub struct NoiseGate {
    env: f32,
    gain: f32,
    hold: u32,
    floor_db: f32,
    pub open: bool,
}

impl Default for NoiseGate {
    fn default() -> Self {
        Self { env: 0.0, gain: 1.0, hold: 0, floor_db: -60.0, open: true }
    }
}

impl NoiseGate {
    /// The level that opens the gate right now.
    pub fn threshold_db(&self, p: Gate) -> f32 {
        if p.auto { (self.floor_db + 12.0).clamp(-65.0, -25.0) } else { p.threshold_db }
    }

    pub fn process(&mut self, p: Gate, buf: &mut [f32]) {
        if !p.on {
            *self = Self::default();
            return;
        }
        let (attack, release) = (coef(1.0), coef(60.0));
        let (fade_in, fade_out) = (coef(p.attack_ms.max(0.1)), coef(p.release_ms.max(1.0)));
        // The learned room noise falls quickly and creeps up slowly.
        let (floor_down, floor_up) = (coef(200.0), 3.0 / super::RATE);
        for f in buf.chunks_exact_mut(2) {
            let x = frame_peak(f);
            self.env += (x - self.env) * if x > self.env { attack } else { release };
            let level = db(self.env);
            if level > -90.0 {
                if level < self.floor_db {
                    self.floor_db += (level - self.floor_db) * floor_down;
                } else {
                    self.floor_db += floor_up;
                }
            }
            let threshold = self.threshold_db(p);
            if level > threshold {
                self.open = true;
                self.hold = (p.hold_ms.max(0.0) * 48.0) as u32 + 1;
            } else if level < threshold - 4.0 {
                self.hold = self.hold.saturating_sub(1);
                if self.hold == 0 {
                    self.open = false;
                }
            }
            let target = if self.open { 1.0 } else { 0.0 };
            self.gain += (target - self.gain) * if self.open { fade_in } else { fade_out };
            f[0] *= self.gain;
            f[1] *= self.gain;
        }
    }
}

/// Smart Volume: rides the level so quiet and loud moments sit together.
#[derive(Default)]
pub struct SmartVolume {
    power: f32,
    gain_db: f32,
}

impl SmartVolume {
    pub fn process(&mut self, p: Smart, buf: &mut [f32]) {
        if !p.on {
            *self = Self::default();
            return;
        }
        let target = [-30.0, -23.0, -17.0][p.mode.min(2) as usize];
        let window = coef(300.0);
        let (down, up) = (coef(120.0), coef(900.0));
        for f in buf.chunks_exact_mut(2) {
            self.power += ((f[0] * f[0] + f[1] * f[1]) * 0.5 - self.power) * window;
            let level = db(self.power.sqrt());
            if level > -55.0 {
                let want = (target - level).clamp(-18.0, 15.0);
                self.gain_db += (want - self.gain_db) * if want < self.gain_db { down } else { up };
            }
            let g = from_db(self.gain_db);
            f[0] *= g;
            f[1] *= g;
        }
    }
}

/// Look-ahead limiter: nothing leaves the mixer above the ceiling.
pub struct Limiter {
    delay: VecDeque<[f32; 2]>,
    /// (frame number, required gain), kept increasing: a sliding-window minimum
    window: VecDeque<(u64, f32)>,
    now: u64,
    gain: f32,
}

const LOOKAHEAD: usize = 96;
const CEILING: f32 = 0.98;

impl Default for Limiter {
    fn default() -> Self {
        Self {
            delay: std::iter::repeat_n([0.0; 2], LOOKAHEAD).collect(),
            window: VecDeque::with_capacity(LOOKAHEAD + 2),
            now: 0,
            gain: 1.0,
        }
    }
}

impl Limiter {
    pub fn process(&mut self, buf: &mut [f32]) {
        let release = coef(80.0);
        for f in buf.chunks_exact_mut(2) {
            for s in f.iter_mut() {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
            let need = (CEILING / frame_peak(f).max(CEILING)).min(1.0);
            while self.window.back().is_some_and(|w| w.1 >= need) {
                self.window.pop_back();
            }
            self.window.push_back((self.now, need));
            while self.window.front().is_some_and(|w| w.0 + (LOOKAHEAD as u64) < self.now) {
                self.window.pop_front();
            }
            self.now += 1;
            let target = self.window.front().map_or(1.0, |w| w.1);
            if target < self.gain {
                self.gain += (target - self.gain) * 0.08;
            } else {
                self.gain += (target - self.gain) * release;
            }
            self.delay.push_back([f[0], f[1]]);
            let out = self.delay.pop_front().unwrap_or_default();
            f[0] = (out[0] * self.gain).clamp(-CEILING, CEILING);
            f[1] = (out[1] * self.gain).clamp(-CEILING, CEILING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(level_db: f32, secs: f32) -> Vec<f32> {
        let a = from_db(level_db);
        (0..(secs * 48_000.0) as usize).flat_map(|n| [(n as f32 * 0.0576).sin() * a; 2]).collect()
    }
    fn tail_db(b: &[f32]) -> f32 {
        db(b[b.len() - 9600..].iter().fold(0.0, |m, s| s.abs().max(m)))
    }

    #[test]
    fn compressor_narrows_the_range() {
        let run = |level| {
            let mut b = tone(level, 1.0);
            Compressor::default().process(Toggle { on: true, amount: 0.6 }, &mut b);
            tail_db(&b)
        };
        let spread = run(-6.0) - run(-26.0);
        assert!(spread < 14.0 && spread > 3.0, "20 dB apart became {spread}");
        assert!(run(-6.0) < 0.0);
    }

    #[test]
    fn gate_closes_on_noise_and_opens_on_voice() {
        let p = Gate { on: true, auto: false, threshold_db: -40.0, ..Default::default() };
        let mut g = NoiseGate::default();
        let mut quiet = tone(-55.0, 1.0);
        g.process(p, &mut quiet);
        assert!(tail_db(&quiet) < -90.0);
        let mut voice = tone(-20.0, 0.5);
        g.process(p, &mut voice);
        assert!((tail_db(&voice) + 20.0).abs() < 0.5);
    }

    #[test]
    fn auto_gate_learns_the_room() {
        let p = Gate { on: true, auto: true, threshold_db: 0.0, ..Default::default() };
        let mut g = NoiseGate::default();
        let mut room = tone(-58.0, 6.0);
        g.process(p, &mut room);
        assert!(tail_db(&room) < -90.0);
        let mut voice = tone(-25.0, 0.5);
        g.process(p, &mut voice);
        assert!((tail_db(&voice) + 25.0).abs() < 0.5);
    }

    #[test]
    fn smart_volume_brings_levels_together() {
        let run = |level| {
            let mut b = tone(level, 6.0);
            SmartVolume::default().process(Smart { on: true, mode: 1 }, &mut b);
            tail_db(&b)
        };
        assert!((run(-6.0) - run(-32.0)).abs() < 1.0);
    }

    #[test]
    fn limiter_never_exceeds_the_ceiling_and_leaves_quiet_audio_alone() {
        let mut l = Limiter::default();
        let mut loud = tone(12.0, 0.5);
        l.process(&mut loud);
        assert!(loud.iter().all(|s| s.abs() <= CEILING));
        // It turns the level down instead of clipping it flat.
        let flat = loud[24_000..].iter().filter(|s| s.abs() >= CEILING).count();
        assert!(flat < 200, "{flat} samples clipped");
        let quiet = tone(-20.0, 0.1);
        let mut out = quiet.clone();
        Limiter::default().process(&mut out);
        assert_eq!(&out[LOOKAHEAD * 2..], &quiet[..quiet.len() - LOOKAHEAD * 2]);
    }
}

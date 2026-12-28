//! Stops "Hear yourself" from howling when the mic can hear the speakers.
use super::db;
use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

const N: usize = 1024;
const HOP: usize = 512;
const LOWEST: usize = 6;
/// A howl is nearly all one pitch, holds it, and gets louder.
const PURE: f32 = 0.6;
const LOUD_DB: f32 = -42.0;
const GROWTH_DB: f32 = 5.0;
/// Hops of about 11 ms.
const GROWING: u32 = 5;
const STEADY: u32 = 60;
const SILENT_FOR: u32 = 25;
/// Louder than any speech without a gap this long: also a howl, just a messy one.
const RELENTLESS_DB: f32 = -9.0;
const RELENTLESS: u32 = 35;

pub struct HowlGuard {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    time: Vec<f32>,
    spec: Vec<Complex32>,
    scratch: Vec<Complex32>,
    bin: usize,
    count: u32,
    start_db: f32,
    loud: u32,
    silent: u32,
    /// Halved every time a howl is caught, so it settles below the point of howling.
    ceiling: f32,
    gain: f32,
}

impl Default for HowlGuard {
    fn default() -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(N);
        Self {
            window: (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect(),
            input: Vec::with_capacity(N),
            time: vec![0.0; N],
            spec: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            bin: 0,
            count: 0,
            start_db: 0.0,
            loud: 0,
            silent: 0,
            ceiling: 1.0,
            gain: 1.0,
        }
    }
}

impl HowlGuard {
    /// Forget earlier howls, for when the user turns "Hear yourself" off or down.
    pub fn reset(&mut self) {
        self.input.clear();
        (self.count, self.loud, self.silent) = (0, 0, 0);
        (self.ceiling, self.gain) = (1.0, 1.0);
    }

    /// How far "Hear yourself" is turned down; 1 means not at all.
    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }

    /// Listens to interleaved stereo and turns it down if it is howling.
    pub fn process(&mut self, buf: &mut [f32]) {
        for f in buf.chunks_exact_mut(2) {
            self.input.push(f[0]);
            if self.input.len() == N {
                self.look();
                self.input.copy_within(HOP.., 0);
                self.input.truncate(N - HOP);
            }
            let want = if self.silent > 0 { 0.0 } else { self.ceiling };
            // About 3 ms down, 50 ms back up.
            self.gain += (want - self.gain) * if want < self.gain { 0.007 } else { 0.0004 };
            f[0] *= self.gain;
            f[1] *= self.gain;
        }
    }

    fn look(&mut self) {
        self.silent = self.silent.saturating_sub(1);
        let rms = (self.input.iter().map(|v| v * v).sum::<f32>() / N as f32).sqrt();
        self.loud = if db(rms) > RELENTLESS_DB { self.loud + 1 } else { 0 };
        if self.loud >= RELENTLESS {
            self.turn_down();
            return;
        }
        for ((t, x), w) in self.time.iter_mut().zip(&self.input).zip(&self.window) {
            *t = x * w;
        }
        if self.fft.process_with_scratch(&mut self.time, &mut self.spec, &mut self.scratch).is_err() {
            return;
        }
        let power = |c: &Complex32| c.norm_sqr();
        let total: f32 = self.spec.iter().map(power).sum::<f32>() + 1e-12;
        let bin = (LOWEST..N / 2 - 2).max_by(|a, b| power(&self.spec[*a]).total_cmp(&power(&self.spec[*b]))).unwrap_or(LOWEST);
        let peak: f32 = self.spec[bin - 2..=bin + 2].iter().map(power).sum();
        let level = db((peak * 2.0).sqrt() * 2.0 / (N as f32 * 0.6124));
        if peak / total < PURE || level < LOUD_DB || (self.count > 0 && bin.abs_diff(self.bin) > 1) {
            self.count = 0;
            return;
        }
        if self.count == 0 {
            self.start_db = level;
        }
        self.bin = bin;
        self.count += 1;
        let growing = self.count >= GROWING && level > self.start_db + GROWTH_DB;
        // Already as loud as it gets: over half a second of one pure, loud pitch.
        let stuck = self.count >= STEADY && level > -20.0;
        if growing || stuck {
            self.turn_down();
        }
    }

    fn turn_down(&mut self) {
        if self.silent == 0 {
            self.ceiling *= 0.5;
            self.silent = SILENT_FOR;
        }
        (self.count, self.loud) = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::RATE;
    use crate::dsp::eq::{Biquad, Coefs};
    use crate::params::BandKind;

    struct Room {
        late: Vec<f32>,
        at: usize,
        level: f32,
        seed: u32,
    }

    /// Runs `secs` of a mic hearing its own speakers `coupling` dB down, 50 ms late.
    /// Returns the loudness of the last two seconds and the guard.
    fn howl(coupling: f32, guard: bool) -> (f32, f32, HowlGuard) {
        let mut room = Room { late: vec![0.0; 2400], at: 0, level: super::super::from_db(coupling), seed: 3 };
        let mut g = HowlGuard::default();
        // Rooms and speakers favour some pitch, which is the one that howls.
        let (peak, mut filter) = (Coefs::new(BandKind::Peak, 2600.0, 8.0, 2.0), Biquad::default());
        let (mut out, mut b) = (Vec::new(), vec![0.0; 960]);
        for _ in 0..1000 {
            for (i, f) in b.chunks_exact_mut(2).enumerate() {
                room.seed = room.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let hiss = ((room.seed >> 16) as f32 / 32768.0 - 1.0) * 0.002;
                // 8 dB of compressor and boost on top.
                let heard = filter.run(&peak, 0, room.late[(room.at + i) % 2400] * room.level);
                let v = ((heard + hiss) * 2.5).clamp(-0.98, 0.98);
                f.fill(v);
            }
            if guard {
                g.process(&mut b);
            }
            for f in b.chunks_exact(2) {
                room.late[room.at] = f[0];
                room.at = (room.at + 1) % 2400;
                out.push(f[0]);
            }
        }
        let rms = |x: &[f32]| db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt());
        (rms(&out[out.len() - 96_000..]), rms(&out[96_000..]), g)
    }

    #[test]
    fn a_howl_is_caught_and_stays_away() {
        for coupling in [-12.0, -8.0, -4.0] {
            let (without, ..) = howl(coupling, false);
            let (end, all, g) = howl(coupling, true);
            assert!(without > -8.0, "the test itself doesn't howl: {without:.0} dB");
            assert!(end < -25.0 && all < -10.0, "{coupling}: ends at {end:.0} dB, {all:.0} dB overall");
            assert!(g.ceiling() < 1.0);
        }
    }

    #[test]
    fn speech_and_short_notes_are_not_a_howl() {
        let mut g = HowlGuard::default();
        let mut phase = 0.0f32;
        let mut b: Vec<f32> = (0..48_000 * 8)
            .flat_map(|n| {
                let t = n as f32 / RATE;
                phase = (phase + (150.0 + 40.0 * (t * 4.0).sin()) / RATE).fract();
                let word = (t * 9.0).sin().max(0.0);
                let v: f32 = (1..20).map(|k| (std::f32::consts::TAU * phase * k as f32).sin() / k as f32).sum();
                [v * word * 0.2; 2]
            })
            .collect();
        g.process(&mut b);
        assert_eq!(g.ceiling(), 1.0);
    }
}

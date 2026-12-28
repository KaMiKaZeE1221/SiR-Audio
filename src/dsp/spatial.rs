//! Virtual surround for headphones. Stereo is spread over seven virtual
//! speakers, and each one reaches both ears with the delay and head shadow a
//! real speaker at that angle would have (Woodworth / Brown-Duda head model).
use super::RATE;
use crate::params::Spatial;
use std::f32::consts::{FRAC_PI_2, PI};

const LEN: usize = 8192;
const HEAD_RADIUS: f32 = 0.0875;
const SOUND: f32 = 343.0;
const ANGLES: [f32; 7] = [-30.0, 30.0, 0.0, -100.0, 100.0, -145.0, 145.0];

#[derive(Clone, Copy, Default)]
struct Ear {
    delay: f32,
    b0: f32,
    b1: f32,
    a1: f32,
    x1: f32,
    y1: f32,
}

impl Ear {
    /// `incidence` is the angle between the speaker and the ear axis.
    fn new(incidence: f32) -> Self {
        let travel = if incidence < FRAC_PI_2 {
            HEAD_RADIUS * (1.0 - incidence.cos())
        } else {
            HEAD_RADIUS * (1.0 + incidence - FRAC_PI_2)
        };
        let alpha = 1.05 + 0.95 * (incidence / (150.0 / 180.0 * PI) * PI).cos();
        let beta = 2.0 * SOUND / HEAD_RADIUS;
        let k = 2.0 * RATE;
        let a0 = k + beta;
        Self {
            delay: travel / SOUND * RATE,
            b0: (alpha * k + beta) / a0,
            b1: (beta - alpha * k) / a0,
            a1: (beta - k) / a0,
            x1: 0.0,
            y1: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1 = if y.abs() < 1e-15 { 0.0 } else { y };
        y
    }
}

struct Speaker {
    line: Vec<f32>,
    ears: [Ear; 2],
}

impl Speaker {
    #[inline]
    fn tap(&self, pos: usize, delay: f32) -> f32 {
        let whole = delay as usize;
        let frac = delay - whole as f32;
        let a = self.line[pos.wrapping_sub(whole) & (LEN - 1)];
        let b = self.line[pos.wrapping_sub(whole + 1) & (LEN - 1)];
        a + (b - a) * frac
    }
}

pub struct Virtualizer {
    speakers: Vec<Speaker>,
    pos: usize,
    wet: f32,
    immersion: f32,
    distance: f32,
}

impl Default for Virtualizer {
    fn default() -> Self {
        let speakers = ANGLES
            .iter()
            .map(|deg| {
                let az = deg.to_radians();
                // Left ear axis is at -90 degrees, right ear at +90.
                let to = |axis: f32| (az - axis).sin().atan2((az - axis).cos()).abs();
                Speaker { line: vec![0.0; LEN], ears: [Ear::new(to(-FRAC_PI_2)), Ear::new(to(FRAC_PI_2))] }
            })
            .collect();
        Self { speakers, pos: 0, wet: 0.0, immersion: 0.5, distance: 0.4 }
    }
}

impl Virtualizer {
    pub fn process(&mut self, p: Spatial, buf: &mut [f32]) {
        if !p.on && self.wet < 1e-4 {
            if self.wet != 0.0 {
                self.wet = 0.0;
                self.speakers.iter_mut().for_each(|s| s.line.fill(0.0));
            }
            return;
        }
        let slew = super::coef(30.0);
        let target = if p.on { 1.0 } else { 0.0 };
        for f in buf.chunks_exact_mut(2) {
            self.wet += (target - self.wet) * slew;
            self.immersion += (p.immersion - self.immersion) * slew;
            self.distance += (p.distance - self.distance) * slew;
            let (l, r) = (f[0], f[1]);
            let mid = (l + r) * 0.5;
            let (wide, back) = (0.25 + 0.45 * self.immersion, 0.4 * self.immersion);
            // Sides and rears get mostly what is unique to that side.
            let (sl, sr) = (l - r * 0.5, r - l * 0.5);
            let feeds = [l, r, mid * 0.4, sl * wide, sr * wide, sl * back, sr * back];
            self.pos = (self.pos + 1) & (LEN - 1);
            let mut out = [0.0f32; 2];
            // Two early reflections push the speakers away from the head.
            let far = self.distance;
            let (r1, r2) = (260.0 + 700.0 * far, 610.0 + 1500.0 * far);
            for (i, (s, x)) in self.speakers.iter_mut().zip(feeds).enumerate() {
                s.line[self.pos] = x;
                let spread = 37.0 * i as f32;
                let room = (s.tap(self.pos, r1 + spread) * 0.30 + s.tap(self.pos, r2 + spread * 1.7) * 0.20) * far;
                for e in 0..2 {
                    let direct = s.tap(self.pos, s.ears[e].delay);
                    out[e] += s.ears[e].run(direct * (1.0 - 0.25 * far) + room);
                }
            }
            const LEVEL: f32 = 0.5;
            f[0] = l + (out[0] * LEVEL - l) * self.wet;
            f[1] = r + (out[1] * LEVEL - r) * self.wet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pink-ish noise panned with the given left/right gains.
    fn noise(l: f32, r: f32) -> Vec<f32> {
        let (mut s, mut lp) = (1u32, 0.0f32);
        (0..48_000)
            .flat_map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                lp += ((s >> 16) as f32 / 32768.0 - 1.0 - lp) * 0.25;
                [lp * l * 0.3, lp * r * 0.3]
            })
            .collect()
    }
    fn rms(b: &[f32], ch: usize) -> f32 {
        let v: Vec<f32> = b.chunks_exact(2).skip(12_000).map(|f| f[ch]).collect();
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }
    fn run(l: f32, r: f32) -> Vec<f32> {
        let mut b = noise(l, r);
        Virtualizer::default().process(Spatial { on: true, immersion: 0.5, distance: 0.4 }, &mut b);
        b
    }

    #[test]
    fn left_sound_is_louder_and_earlier_in_the_left_ear() {
        let b = run(1.0, 0.0);
        let ratio = rms(&b, 0) / rms(&b, 1);
        assert!(ratio > 1.4, "{ratio}");
        assert!(rms(&b, 1) > 0.001, "the far ear should still hear it");
        let ears = &Virtualizer::default().speakers[0].ears;
        assert!(ears[1].delay - ears[0].delay > 8.0);
    }

    #[test]
    fn centre_stays_centred_and_mirror_images_match() {
        let c = run(1.0, 1.0);
        assert!((rms(&c, 0) / rms(&c, 1) - 1.0).abs() < 0.1);
        let (a, b) = (run(1.0, 0.0), run(0.0, 1.0));
        assert!((rms(&a, 0) / rms(&b, 1) - 1.0).abs() < 0.1);
    }

    #[test]
    fn loudness_stays_close_to_the_original() {
        for (l, r) in [(1.0, 1.0), (1.0, 0.0), (1.0, -1.0)] {
            let (dry, wet) = (noise(l, r), run(l, r));
            let p = |b: &[f32]| rms(b, 0).hypot(rms(b, 1));
            let change = super::super::db(p(&wet) / p(&dry));
            assert!(change.abs() < 4.0, "{l},{r}: {change} dB");
        }
    }
}

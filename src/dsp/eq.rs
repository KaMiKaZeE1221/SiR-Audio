use super::RATE;
use crate::params::{Band, BandKind, Eq, BANDS};
use std::f32::consts::{SQRT_2, TAU};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coefs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coefs {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// RBJ audio cookbook filters.
    pub fn new(kind: BandKind, freq: f32, gain_db: f32, q: f32) -> Self {
        let w = TAU * freq.clamp(10.0, RATE * 0.49) / RATE;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.clamp(0.1, 20.0));
        let a = 10f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            BandKind::Peak => {
                (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a)
            }
            BandKind::LowShelf | BandKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                let c = if kind == BandKind::LowShelf { cos } else { -cos };
                let sign = if kind == BandKind::LowShelf { 1.0 } else { -1.0 };
                (
                    a * ((a + 1.0) - (a - 1.0) * c + s),
                    sign * 2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - s),
                    (a + 1.0) + (a - 1.0) * c + s,
                    sign * -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - s,
                )
            }
            BandKind::LowCut => {
                let k = (1.0 + cos) / 2.0;
                (k, -2.0 * k, k, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
            }
            BandKind::HighCut => {
                let k = (1.0 - cos) / 2.0;
                (k, 2.0 * k, k, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
            }
            BandKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    pub fn band(b: &Band) -> Self {
        if !b.on || (b.kind.has_gain() && b.gain.abs() < 0.01) {
            return Self::IDENTITY;
        }
        Self::new(b.kind, b.freq, b.gain, b.q)
    }

    /// Response in dB at a frequency.
    pub fn response_db(&self, freq: f32) -> f32 {
        let w = TAU as f64 * freq as f64 / RATE as f64;
        let mag = |c0: f64, c1: f64, c2: f64| {
            let re = c0 + c1 * w.cos() + c2 * (2.0 * w).cos();
            let im = c1 * w.sin() + c2 * (2.0 * w).sin();
            re * re + im * im
        };
        let n = mag(self.b0 as f64, self.b1 as f64, self.b2 as f64);
        let d = mag(1.0, self.a1 as f64, self.a2 as f64);
        (10.0 * (n / d).max(1e-12).log10()) as f32
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    z: [[f32; 2]; 2],
}

impl Biquad {
    #[inline]
    pub fn run(&mut self, c: &Coefs, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let y = c.b0 * x + z[0];
        z[0] = c.b1 * x - c.a1 * y + z[1];
        z[1] = c.b2 * x - c.a2 * y;
        y
    }

    /// Stops decaying tails from becoming slow denormal numbers.
    pub fn settle(&mut self) {
        for v in self.z.iter_mut().flatten() {
            if !v.is_finite() || v.abs() < 1e-15 {
                *v = 0.0;
            }
        }
    }
}

/// Ten bands plus the three quick sliders (bass, voice, treble).
pub fn all_coefs(eq: &Eq) -> [Coefs; BANDS + 3] {
    if !eq.on {
        return [Coefs::IDENTITY; BANDS + 3];
    }
    let shelf = SQRT_2 / 2.0;
    let quick = [
        (BandKind::LowShelf, 110.0, eq.bass, shelf),
        (BandKind::Peak, 2200.0, eq.voice, 0.7),
        (BandKind::HighShelf, 7000.0, eq.treble, shelf),
    ];
    std::array::from_fn(|i| match i.checked_sub(BANDS) {
        None => Coefs::band(&eq.bands[i]),
        Some(q) => {
            let (kind, freq, gain, q) = quick[q];
            Coefs::band(&Band { on: true, kind, freq, gain, q })
        }
    })
}

pub fn response_db(eq: &Eq, freq: f32) -> f32 {
    all_coefs(eq).iter().map(|c| c.response_db(freq)).sum()
}

pub struct EqChain {
    coefs: [Coefs; BANDS + 3],
    filters: [Biquad; BANDS + 3],
}

impl Default for EqChain {
    fn default() -> Self {
        Self { coefs: [Coefs::IDENTITY; BANDS + 3], filters: Default::default() }
    }
}

impl EqChain {
    pub fn set(&mut self, eq: &Eq) {
        self.coefs = all_coefs(eq);
    }

    /// Interleaved stereo, in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        for (c, f) in self.coefs.iter().zip(&mut self.filters) {
            if *c == Coefs::IDENTITY {
                *f = Biquad::default();
                continue;
            }
            for fr in buf.chunks_exact_mut(2) {
                fr[0] = f.run(c, 0, fr[0]);
                fr[1] = f.run(c, 1, fr[1]);
            }
            f.settle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(eq: &Eq, freq: f32) -> f32 {
        let mut chain = EqChain::default();
        chain.set(eq);
        let mut b: Vec<f32> =
            (0..48_000).flat_map(|n| [(TAU * freq * n as f32 / RATE).sin() * 0.1; 2]).collect();
        chain.process(&mut b);
        let tail = &b[48_000..];
        super::super::db((tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt() / (0.1 / SQRT_2))
    }

    #[test]
    fn flat_eq_changes_nothing() {
        let mut b: Vec<f32> = (0..200).map(|i| (i as f32 * 0.3).sin()).collect();
        let before = b.clone();
        let mut c = EqChain::default();
        c.set(&Eq::default());
        c.process(&mut b);
        assert_eq!(b, before);
    }

    #[test]
    fn audio_matches_the_drawn_curve_for_every_band_type() {
        for kind in BandKind::ALL {
            for freq in [60.0, 500.0, 1000.0, 1500.0, 9000.0] {
                let mut eq = Eq::default();
                eq.bands[5] = Band { on: true, kind, freq: 1000.0, gain: 9.0, q: 0.9 };
                let drawn = response_db(&eq, freq);
                if drawn < -60.0 {
                    continue; // exact centre of the notch
                }
                let heard = measure(&eq, freq);
                assert!((drawn - heard).abs() < 0.2, "{kind:?} {freq}: drawn {drawn} heard {heard}");
            }
        }
    }

    #[test]
    fn shelves_and_peak_reach_their_gain() {
        let r = |k, f, at| Coefs::new(k, f, 6.0, 0.7).response_db(at);
        assert!((r(BandKind::LowShelf, 1000.0, 20.0) - 6.0).abs() < 0.1);
        assert!(r(BandKind::LowShelf, 1000.0, 20_000.0).abs() < 0.1);
        assert!((r(BandKind::HighShelf, 1000.0, 20_000.0) - 6.0).abs() < 0.1);
        assert!(r(BandKind::HighShelf, 1000.0, 20.0).abs() < 0.1);
        assert!((r(BandKind::Peak, 1000.0, 1000.0) - 6.0).abs() < 0.01);
    }
}

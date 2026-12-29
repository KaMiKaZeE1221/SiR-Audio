use super::RATE;
use crate::params::*;
use std::f32::consts::{SQRT_2, TAU};
use std::sync::LazyLock;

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
fn basic(eq: &Eq) -> [Coefs; BANDS + 3] {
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

/// One filter in double precision, which the lowest bands need to stay exact
/// and free of noise.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
}

impl From<Coefs> for Section {
    fn from(c: Coefs) -> Self {
        Self { b: [c.b0, c.b1, c.b2].map(f64::from), a: [c.a1, c.a2].map(f64::from) }
    }
}

impl Section {
    const IDENTITY: Self = Self { b: [1.0, 0.0, 0.0], a: [0.0; 2] };

    /// Like `BandKind::Peak`, but just as wide in octaves near the top of the
    /// range, where the usual one gets narrower and would leave holes.
    fn peak(freq: f64, gain_db: f64, q: f64) -> Self {
        if gain_db.abs() < 0.01 {
            return Self::IDENTITY;
        }
        let w = std::f64::consts::TAU * freq.clamp(10.0, RATE as f64 * 0.49) / RATE as f64;
        let (sin, cos) = w.sin_cos();
        let alpha = sin * ((1.0 / (2.0 * q)).asinh() * w / sin).sinh();
        let a = 10f64.powf(gain_db / 40.0);
        let a0 = 1.0 + alpha / a;
        Self { b: [(1.0 + alpha * a) / a0, -2.0 * cos / a0, (1.0 - alpha * a) / a0], a: [-2.0 * cos / a0, (1.0 - alpha / a) / a0] }
    }

    fn high_shelf(freq: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 0.01 {
            return Self::IDENTITY;
        }
        let (sin, cos) = (std::f64::consts::TAU * freq / RATE as f64).sin_cos();
        let a = 10f64.powf(gain_db / 40.0);
        let s = 2.0 * a.sqrt() * sin / (2.0 * TOP_Q);
        let a0 = (a + 1.0) - (a - 1.0) * cos + s;
        Self {
            b: [a * ((a + 1.0) + (a - 1.0) * cos + s) / a0, -2.0 * a * ((a - 1.0) + (a + 1.0) * cos) / a0, a * ((a + 1.0) + (a - 1.0) * cos - s) / a0],
            a: [2.0 * ((a - 1.0) - (a + 1.0) * cos) / a0, ((a + 1.0) - (a - 1.0) * cos - s) / a0],
        }
    }

    /// Does nothing, but on the way to and from this filter nothing jumps. Going
    /// from no filter at all, most of the change would come in the last instant.
    fn neutral(&self) -> Self {
        Self { b: [1.0, self.a[0], self.a[1]], a: self.a }
    }

    fn db(&self, at: &Point) -> f64 {
        if *self == Self::IDENTITY {
            return 0.0;
        }
        let mag = |c0: f64, c1: f64, c2: f64| (c0 + c1 * at.c1 + c2 * at.c2).powi(2) + (c1 * at.s1 + c2 * at.s2).powi(2);
        10.0 * (mag(self.b[0], self.b[1], self.b[2]) / mag(1.0, self.a[0], self.a[1])).max(1e-12).log10()
    }

    fn between(&self, to: &Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self { b: std::array::from_fn(|i| mix(self.b[i], to.b[i])), a: std::array::from_fn(|i| mix(self.a[i], to.a[i])) }
    }
}

/// A frequency to ask filters about.
struct Point {
    c1: f64,
    s1: f64,
    c2: f64,
    s2: f64,
}

impl Point {
    fn new(freq: f32) -> Self {
        let w = std::f64::consts::TAU * freq as f64 / RATE as f64;
        let ((s1, c1), (s2, c2)) = (w.sin_cos(), (2.0 * w).sin_cos());
        Self { c1, s1, c2, s2 }
    }
}

/// Where the filter of the last of the 32 bands turns up, and how sharply.
const TOP: f64 = 17_800.0;
const TOP_Q: f64 = 0.7;

/// Most filters one equalizer can need.
const SECTIONS: usize = WIDE;

/// An equalizer worked out: the filters that make the sound, and the curve that
/// is drawn. Both come from the same numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    sections: [Section; SECTIONS],
    /// How much everything is turned down, in dB, to make room.
    pub room: f32,
    /// The highest point, in dB, before making room. Never below 0.
    pub top: f32,
}

impl Default for Curve {
    fn default() -> Self {
        Self { sections: [Section::IDENTITY; SECTIONS], room: 0.0, top: 0.0 }
    }
}

/// A band of the 32 that is where it belongs, as wide as it should be. Bands
/// that were moved or changed work on their own, as the ten do.
pub fn on_grid(i: usize, b: &Band) -> bool {
    let (kind, q) = if i == WIDE - 1 { (BandKind::HighShelf, 0.7) } else { (BandKind::Peak, WIDE_Q) };
    b.kind == kind && b.freq == WIDE_FREQS[i] && b.q == q
}

impl Curve {
    /// Takes a fifth of a millisecond, so not for the audio thread.
    pub fn new(eq: &Eq) -> Self {
        let mut c = Self::default();
        if !eq.on {
            return c;
        }
        match &eq.wide {
            Some(w) if eq.advanced => c.sections = advanced(w),
            _ => c.sections.iter_mut().zip(basic(eq)).for_each(|(s, b)| *s = if b == Coefs::IDENTITY { Section::IDENTITY } else { b.into() }),
        }
        if c.sections.iter().all(|s| *s == Section::IDENTITY) {
            return c;
        }
        const LOOKS: usize = 160;
        c.top = (0..=LOOKS).map(|i| c.db(20.0 * 1000f32.powf(i as f32 / LOOKS as f32))).fold(0.0, f32::max);
        c.room = if eq.room { -c.top } else { 0.0 };
        c
    }

    /// The combined response at a frequency, without `room`.
    pub fn db(&self, freq: f32) -> f32 {
        let at = Point::new(freq);
        self.sections.iter().map(|s| s.db(&at)).sum::<f64>() as f32
    }
}

/// Neighbouring bands add to each other. Finds how strong each filter has to be
/// for the sum to pass through every band's own setting.
fn advanced(bands: &[Band; WIDE]) -> [Section; WIDE] {
    static POINTS: LazyLock<[Point; WIDE]> = LazyLock::new(|| WIDE_FREQS.map(Point::new));
    let mut all: [Section; WIDE] = std::array::from_fn(|i| if on_grid(i, &bands[i]) { Section::IDENTITY } else { Coefs::band(&bands[i]).into() });
    let used: Vec<usize> = (0..WIDE).filter(|i| bands[*i].on && on_grid(*i, &bands[*i])).collect();
    if used.iter().all(|i| bands[*i].gain.abs() < 0.01) {
        return all;
    }
    let peak = |i: usize, gain: f64| {
        // The last one turns up before 20 kHz, to have arrived there.
        if i == WIDE - 1 { Section::high_shelf(TOP, gain) } else { Section::peak(WIDE_FREQS[i] as f64, gain, WIDE_Q as f64) }
    };
    let n = used.len();
    let mut gains: Vec<f64> = used.iter().map(|i| bands[*i].gain as f64).collect();
    // How much each filter adds at each band, for its strength now. That hardly
    // changes with the strength, so a few rounds are enough.
    for _ in 0..6 {
        let mut m = vec![0.0; n * (n + 1)];
        for (col, i) in used.iter().enumerate() {
            let g = if gains[col].abs() < 1.0 { 1f64.copysign(gains[col]) } else { gains[col] };
            let s = peak(*i, g);
            for (row, at) in used.iter().enumerate() {
                m[row * (n + 1) + col] = s.db(&POINTS[*at]) / g;
            }
        }
        for (row, i) in used.iter().enumerate() {
            m[row * (n + 1) + n] = bands[*i].gain as f64;
        }
        let new = solve(&mut m, n);
        let moved = new.iter().zip(&gains).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        gains = new.into_iter().map(|g| g.clamp(-40.0, 40.0)).collect();
        if moved < 0.005 {
            break;
        }
    }
    for (g, i) in gains.into_iter().zip(used) {
        all[i] = peak(i, g);
    }
    all
}

/// Solves `n` equations, each a row of `n` factors and the result.
fn solve(m: &mut [f64], n: usize) -> Vec<f64> {
    let w = n + 1;
    for c in 0..n {
        let best = (c..n).max_by(|a, b| m[a * w + c].abs().total_cmp(&m[b * w + c].abs())).unwrap_or(c);
        for k in 0..w {
            m.swap(c * w + k, best * w + k);
        }
        let d = m[c * w + c];
        if d.abs() < 1e-9 {
            continue;
        }
        for r in c + 1..n {
            let f = m[r * w + c] / d;
            if f != 0.0 {
                for k in c..w {
                    m[r * w + k] -= f * m[c * w + k];
                }
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let sum: f64 = (r + 1..n).map(|k| m[r * w + k] * x[k]).sum();
        let d = m[r * w + r];
        x[r] = if d.abs() < 1e-9 { 0.0 } else { (m[r * w + n] - sum) / d };
    }
    x
}

/// The 32 bands that sound like the ten. What they can't copy, such as a cut or
/// a very narrow band, is taken over as it is.
pub fn widened(eq: &Eq) -> Box<[Band; WIDE]> {
    let mut wide = wide_flat();
    let ten = basic(eq);
    let mut kept = [Coefs::IDENTITY; WIDE];
    for (b, c) in eq.bands.iter().zip(&ten) {
        if *c == Coefs::IDENTITY || (b.kind.has_gain() && (b.kind != BandKind::Peak || b.q <= 2.0)) {
            continue;
        }
        // In the place of a band that would have the least to do.
        let mut free = (0..WIDE).filter(|i| kept[*i] == Coefs::IDENTITY);
        let work = |i: &usize| {
            let sum = |l: &[Coefs]| l.iter().map(|c| c.response_db(WIDE_FREQS[*i])).sum::<f32>();
            ((sum(&ten) - sum(&kept) - c.response_db(WIDE_FREQS[*i])).abs() * 1e3) as i64
        };
        let at = match b.kind {
            BandKind::LowCut => free.next(),
            BandKind::HighCut => free.next_back(),
            _ => free.min_by_key(work),
        };
        if let Some(i) = at {
            (wide[i], kept[i]) = (*b, *c);
        }
    }
    for i in 0..WIDE {
        if kept[i] == Coefs::IDENTITY {
            let f = WIDE_FREQS[i];
            let sum = |l: &[Coefs]| l.iter().map(|c| c.response_db(f)).sum::<f32>();
            let gain = (sum(&ten) - sum(&kept)).clamp(*range::BAND.start(), *range::BAND.end());
            wide[i].gain = (gain * 10.0).round() / 10.0 + 0.0;
        }
    }
    wide
}

pub fn response_db(eq: &Eq, freq: f32) -> f32 {
    Curve::new(eq).db(freq)
}

/// Frames that a change takes, so that nothing clicks.
const GLIDE: usize = 960;
/// Frames worked on at a time.
const PIECE: usize = 64;

/// Runs a `Curve`.
pub struct EqChain {
    want: [Section; SECTIONS],
    from: [Section; SECTIONS],
    /// Like `want`, but with neutral filters until those that go have faded.
    to: [Section; SECTIONS],
    state: [[[f64; 2]; 2]; SECTIONS],
    gain: (f64, f64),
    /// Frames left until `to` is reached.
    left: usize,
    fresh: bool,
}

impl Default for EqChain {
    fn default() -> Self {
        let flat = [Section::IDENTITY; SECTIONS];
        Self { want: flat, from: flat, to: flat, state: [[[0.0; 2]; 2]; SECTIONS], gain: (1.0, 1.0), left: 0, fresh: true }
    }
}

impl EqChain {
    pub fn set(&mut self, curve: &Curve) {
        let gain = 10f64.powf(curve.room as f64 / 20.0);
        if self.want == curve.sections && self.gain.1 == gain {
            return;
        }
        if self.fresh {
            (self.from, self.gain.0) = (curve.sections, gain);
        } else if self.left > 0 {
            // On its way already: on from where it is.
            let t = 1.0 - self.left as f64 / GLIDE as f64;
            for (f, to) in self.from.iter_mut().zip(&self.to) {
                *f = f.between(to, t);
            }
            self.gain.0 += (self.gain.1 - self.gain.0) * t;
        }
        self.left = if self.fresh { 0 } else { GLIDE };
        (self.want, self.to, self.gain.1) = (curve.sections, curve.sections, gain);
        for (from, to) in self.from.iter_mut().zip(&mut self.to) {
            match (*from == Section::IDENTITY, *to == Section::IDENTITY) {
                (true, false) => *from = to.neutral(),
                (false, true) => *to = from.neutral(),
                _ => {}
            }
        }
    }

    /// Interleaved stereo, in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        self.fresh = false;
        let idle = |c: &Section| *c == Section::IDENTITY;
        if self.left == 0 && self.gain.1 == 1.0 && self.to.iter().all(idle) {
            return;
        }
        let mut work = [[0.0f64; 2]; PIECE];
        for piece in buf.chunks_mut(PIECE * 2) {
            let n = piece.len() / 2;
            for (w, f) in work.iter_mut().zip(piece.chunks_exact(2)) {
                *w = [f[0] as f64, f[1] as f64];
            }
            let work = &mut work[..n];
            let gliding = self.left > 0;
            let step = 1.0 / GLIDE as f64;
            let start = 1.0 - self.left as f64 * step;
            let at = |i: usize| (start + (i + 1) as f64 * step).min(1.0);
            for ((from, to), z) in self.from.iter().zip(&self.to).zip(&mut self.state) {
                let mut c = *to;
                if gliding && from != to {
                    for (i, w) in work.iter_mut().enumerate() {
                        c = from.between(to, at(i));
                        run(&c, z, w);
                    }
                } else if idle(to) {
                    *z = Default::default();
                } else {
                    for w in work.iter_mut() {
                        run(&c, z, w);
                    }
                }
            }
            let (g0, g1) = self.gain;
            if g0 != 1.0 || g1 != 1.0 {
                for (i, w) in work.iter_mut().enumerate() {
                    let g = if gliding { g0 + (g1 - g0) * at(i) } else { g1 };
                    *w = w.map(|v| v * g);
                }
            }
            for (w, f) in work.iter().zip(piece.chunks_exact_mut(2)) {
                (f[0], f[1]) = (w[0] as f32, w[1] as f32);
            }
            self.left = self.left.saturating_sub(n);
            if gliding && self.left == 0 {
                (self.from, self.gain.0) = (self.to, self.gain.1);
            }
        }
        // Stops decaying tails from becoming slow denormal numbers.
        for v in self.state.iter_mut().flatten().flatten() {
            if !v.is_finite() || v.abs() < 1e-30 {
                *v = 0.0;
            }
        }
        if self.left == 0 {
            for i in 0..SECTIONS {
                if idle(&self.want[i]) && !idle(&self.to[i]) && self.state[i].iter().flatten().all(|v| v.abs() < 1e-7) {
                    (self.from[i], self.to[i]) = (Section::IDENTITY, Section::IDENTITY);
                }
            }
        }
    }
}

#[inline(always)]
fn run(c: &Section, z: &mut [[f64; 2]; 2], x: &mut [f64; 2]) {
    for side in 0..2 {
        let y = c.b[0] * x[side] + z[0][side];
        z[0][side] = c.b[1] * x[side] - c.a[0] * y + z[1][side];
        z[1][side] = c.b[2] * x[side] - c.a[1] * y;
        x[side] = y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(eq: &Eq, freq: f32) -> f32 {
        let mut chain = EqChain::default();
        chain.set(&Curve::new(eq));
        // Longer for the lowest ones, which take their time.
        let n = if freq < 100.0 { 192_000 } else { 48_000 };
        let mut b: Vec<f32> = (0..n).flat_map(|n| [(std::f64::consts::TAU * freq as f64 * n as f64 / RATE as f64).sin() as f32 * 0.01; 2]).collect();
        chain.process(&mut b);
        let tail = &b[n..];
        super::super::db((tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt() / (0.01 / SQRT_2))
    }

    fn wide(gains: impl Fn(usize) -> f32) -> Eq {
        let mut w = wide_flat();
        w.iter_mut().enumerate().for_each(|(i, b)| b.gain = gains(i));
        Eq { advanced: true, wide: Some(w), ..Default::default() }
    }

    #[test]
    fn flat_eq_changes_nothing() {
        for eq in [Eq::default(), wide(|_| 0.0)] {
            let mut b: Vec<f32> = (0..200).map(|i| (i as f32 * 0.3).sin()).collect();
            let before = b.clone();
            let mut c = EqChain::default();
            c.set(&Curve::new(&eq));
            c.process(&mut b);
            assert_eq!(b, before);
        }
    }

    #[test]
    fn audio_matches_the_drawn_curve_for_every_band_type() {
        for kind in BandKind::ALL {
            for freq in [60.0, 500.0, 1000.0, 1500.0, 9000.0] {
                let band = Band { on: true, kind, freq: 1000.0, gain: 9.0, q: 0.9 };
                let mut ten = Eq::default();
                ten.bands[5] = band;
                // One that was changed among the 32 works the same way.
                let mut many = wide(|_| 0.0);
                many.wide.as_mut().unwrap()[18] = band;
                for eq in [ten, many] {
                    let drawn = response_db(&eq, freq);
                    if drawn < -60.0 {
                        continue; // exact centre of the notch
                    }
                    let heard = heard(&eq, freq);
                    assert!((drawn - heard).abs() < 0.1, "{kind:?} {freq}: drawn {drawn} heard {heard}");
                }
            }
        }
    }

    /// Curves from footsteps to nonsense.
    fn curves() -> Vec<(&'static str, Eq)> {
        vec![
            ("all up", wide(|_| 6.0)),
            ("all the way up", wide(|_| 18.0)),
            ("slope", wide(|i| i as f32 * 0.6 - 9.0)),
            ("waves", wide(|i| ((i as f32 * 0.7).sin() * 100.0).round() / 10.0)),
            ("one", wide(|i| if i == 12 { 12.0 } else { 0.0 })),
            ("steps", wide(|i| if i % 8 < 4 { 8.0 } else { -8.0 })),
            ("low and high ends", wide(|i| if (2..30).contains(&i) { 0.0 } else { 9.0 })),
        ]
    }

    #[test]
    fn the_32_bands_add_up_to_what_they_are_set_to() {
        for (name, eq) in curves() {
            for b in eq.active() {
                let drawn = response_db(&eq, b.freq);
                assert!((drawn - b.gain).abs() < 0.1, "{name}, {} Hz: {} became {drawn}", b.freq, b.gain);
            }
        }
        // Without wiggles between bands that are all the same.
        let c = Curve::new(&wide(|_| 6.0));
        let between: Vec<f32> = (0..300).map(|i| c.db(20.0 * 1000f32.powf(i as f32 / 300.0))).collect();
        if std::env::var("SHOW").is_ok() {
            println!("{:?}", between.iter().enumerate().skip(260).step_by(4).map(|(i, v)| (20.0 * 1000f32.powf(i as f32 / 300.0), *v)).collect::<Vec<_>>());
        }
        let (low, high) = between.iter().fold((f32::MAX, f32::MIN), |m, v| (m.0.min(*v), m.1.max(*v)));
        println!("all at 6 dB: {low} to {high}");
        assert!(low > 5.6 && high < 6.4, "{low} to {high}");
        // Neighbours against each other can't be had exactly, but nothing runs away.
        let odd = Curve::new(&wide(|i| if i % 2 == 0 { 18.0 } else { -18.0 }));
        assert!((0..400).all(|i| odd.db(20.0 * 1000f32.powf(i as f32 / 400.0)).abs() < 45.0));
    }

    #[test]
    fn sound_follows_the_drawn_curve_of_the_32_bands() {
        let threads: Vec<_> = curves().into_iter().map(|(name, eq)| std::thread::spawn(move || {
            // At the bands, between them, and up to the very top.
            for freq in [16.0, 18.0, 31.5, 57.0, 100.0, 440.0, 1000.0, 1130.0, 5600.0, 12_500.0, 17_800.0, 20_000.0, 22_500.0] {
                let (drawn, heard) = (response_db(&eq, freq), heard(&eq, freq));
                assert!((drawn - heard).abs() < 0.1, "{name} {freq}: drawn {drawn} heard {heard}");
            }
        })).collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
    }

    #[test]
    fn bands_near_the_top_of_the_range_behave() {
        for kind in BandKind::ALL {
            for (freq, gain, q) in [(20_000.0, 18.0, 0.2), (20_000.0, -18.0, 12.0), (23_900.0, 18.0, 12.0), (48_000.0, 12.0, 1.0)] {
                let mut eq = wide(|_| 0.0);
                eq.wide.as_mut().unwrap()[31] = Band { on: true, kind, freq, gain, q };
                let mut chain = EqChain::default();
                chain.set(&Curve::new(&eq));
                let mut seed = 1u32;
                for _ in 0..200 {
                    let mut b: Vec<f32> = (0..960).map(|_| {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        (seed >> 16) as f32 / 32768.0 - 1.0
                    }).collect();
                    chain.process(&mut b);
                    assert!(b.iter().all(|v| v.is_finite() && v.abs() < 60.0), "{kind:?} {freq}");
                }
                assert!(response_db(&eq, 1000.0).is_finite());
            }
        }
    }

    /// What 0.8.0 gave for its presets and for a curve with every kind of band.
    #[test]
    fn the_ten_bands_are_what_they_were() {
        use crate::presets::{built_in, Kind};
        let at = [25.0, 60.0, 150.0, 420.0, 1100.0, 3000.0, 7000.0, 15000.0, 19000.0];
        let old = [
            [0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000],
            [-5.236, -6.268, -3.500, 1.206, 4.576, 7.911, 5.424, 0.775, 0.187],
            [-4.315, -4.958, -2.977, -0.085, 3.799, 6.452, 4.053, 0.913, 1.022],
            [-3.444, -3.807, -2.198, 1.280, 4.034, 5.903, 4.584, 1.051, 1.054],
            [0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000, 0.000],
            [-8.728, -4.164, 2.072, -0.993, 0.616, 3.574, 3.093, 0.819, 0.998],
            [-9.809, -9.712, -4.490, -1.814, 2.047, 4.996, 3.567, 0.865, 1.010],
            [-3.572, 2.750, 4.715, 0.328, -0.505, 1.917, 0.796, -0.288, -0.870],
            [-11.289, 1.891, 1.711, -6.588, -2.442, -4.723, 0.496, 6.728, 6.948],
        ];
        let mut all: Vec<Eq> = [Kind::Game, Kind::Mic].into_iter().flat_map(|k| built_in(k).into_iter().take(4)).map(|p| p.eq).collect();
        all.push(every_kind());
        for (eq, want) in all.iter().zip(old) {
            for (f, w) in at.iter().zip(want) {
                assert!((response_db(eq, *f) - w).abs() < 0.002, "{} at {f}: {} instead of {w}", eq.preset, response_db(eq, *f));
            }
        }
        // The same noise through the same curve.
        let mut c = EqChain::default();
        c.set(&Curve::new(&every_kind()));
        let mut s = 7u32;
        let mut b: Vec<f32> = (0..96_000).map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 16) as f32 / 32768.0 - 1.0) * 0.3
        }).collect();
        c.process(&mut b);
        for (now, then) in [b[20_001], b[50_000], b[95_999]].iter().zip([-0.024748862, -0.09934818, 0.47072202]) {
            assert!((now - then).abs() < 2e-4, "{now} instead of {then}");
        }
    }

    fn every_kind() -> Eq {
        let mut e = Eq { bass: 9.0, voice: -5.0, treble: 7.0, ..Default::default() };
        (e.bands[0].kind, e.bands[0].freq) = (BandKind::LowCut, 80.0);
        e.bands[4] = Band { on: true, kind: BandKind::Notch, freq: 440.0, gain: 0.0, q: 6.0 };
        e.bands[7] = Band { on: true, kind: BandKind::Peak, freq: 5200.0, gain: -11.0, q: 3.3 };
        e.bands[9].on = false;
        e
    }

    #[test]
    fn going_to_32_bands_keeps_the_sound_and_both_curves() {
        use crate::presets::{built_in, Kind};
        let mut worst: (f32, String) = Default::default();
        let mut all: Vec<Eq> = [Kind::Game, Kind::Chat, Kind::Media, Kind::Mic].into_iter().flat_map(built_in).map(|p| p.eq).collect();
        all.push(Eq { bass: 6.0, voice: -4.0, treble: 5.0, ..Default::default() });
        all.push(every_kind());
        for ten in all {
            let mut eq = ten.clone();
            eq.choose(true);
            for i in 0..=200 {
                let f = 20.0 * 900f32.powf(i as f32 / 200.0);
                let (a, b) = (response_db(&ten, f), response_db(&eq, f));
                // Nobody hears the bottom of a hole.
                if a > -20.0 && (a - b).abs() > worst.0 {
                    worst = ((a - b).abs(), format!("{} at {f:.0} Hz: {a:.2} became {b:.2}", ten.preset));
                }
            }
            // Back is exactly what it was, and the 32 wait with their changes.
            eq.active_mut()[20].gain = 7.5;
            eq.preset = "Custom".into();
            let changed = eq.wide.clone();
            eq.choose(false);
            assert_eq!((eq.active(), &eq.preset), (&ten.bands[..], &ten.preset));
            assert_eq!(response_db(&eq, 3000.0), response_db(&ten, 3000.0));
            eq.bass = 1.0;
            eq.choose(true);
            assert_eq!((&eq.wide, eq.preset.as_str()), (&changed, "Custom"));
            eq.widen_again();
            assert_ne!(eq.wide, changed);
        }
        println!("furthest from the ten bands: {} dB, {}", worst.0, worst.1);
        assert!(worst.0 < 0.8, "{} dB: {}", worst.0, worst.1);
    }

    #[test]
    fn making_room_keeps_the_loudest_tone_where_it_was() {
        let mut eq = wide(|i| if i > 20 { 10.0 } else { -3.0 });
        assert!((10.0..11.0).contains(&Curve::new(&eq).top), "{}", Curve::new(&eq).top);
        eq.room = true;
        let c = Curve::new(&eq);
        assert!((c.room + c.top).abs() < 1e-6);
        assert!((heard(&eq, 4000.0) - (response_db(&eq, 4000.0) - c.top)).abs() < 0.1);
        // Nothing raised, nothing to make room for.
        let cut = Eq { room: true, ..wide(|_| -5.0) };
        assert!(Curve::new(&cut).room > -0.5);
    }

    #[test]
    fn bands_back_at_zero_cost_nothing_again() {
        let mut chain = EqChain::default();
        chain.process(&mut [0.1; 960]);
        for eq in [wide(|_| 9.0), wide(|_| 0.0)] {
            chain.set(&Curve::new(&eq));
            for i in 0..500 {
                let mut b: Vec<f32> = (0..960).map(|n| ((n / 2 + i * 480) as f32 * 0.02).sin() * 0.2).collect();
                chain.process(&mut b);
            }
        }
        assert!(chain.to.iter().all(|s| *s == Section::IDENTITY));
    }

    /// A pure tone while everything is dragged about: what isn't tone would be
    /// heard as clicks.
    #[test]
    fn moving_bands_never_click() {
        for (name, hz, plan) in [
            ("dragging", 200.0, (0..60).map(|i| wide(move |b| if (18..26).contains(&b) { i as f32 * 0.3 } else { 0.0 })).collect::<Vec<_>>()),
            ("presets", 200.0, (0..12).map(|i| wide(move |b| if (b + i) % 5 < 2 { 12.0 } else { -12.0 })).collect()),
            ("modes", 200.0, (0..12).map(|i| if i % 2 == 0 { wide(|b| b as f32 * 0.5 - 8.0) } else { every_kind() }).collect()),
            ("on and off", 200.0, (0..12).map(|i| Eq { on: i % 2 == 0, room: true, ..wide(|_| 12.0) }).collect()),
        ] {
            let mut chain = EqChain::default();
            chain.process(&mut [0.0; 960]);
            let (mut n, mut out) = (0u64, Vec::new());
            for block in 0..240 {
                if block % 4 == 0 {
                    if let Some(eq) = plan.get(block / 4) {
                        chain.set(&Curve::new(eq));
                    }
                }
                let mut b: Vec<f32> = (0..480).flat_map(|_| {
                    n += 1;
                    [(std::f64::consts::TAU * hz * n as f64 / 48_000.0).sin() as f32 * 0.1; 2]
                }).collect();
                chain.process(&mut b);
                out.extend(b.chunks_exact(2).map(|f| f[0]));
            }
            // A click is a corner: a jump in how fast the sound moves. The tone
            // itself has little of that. The bands raise it up to four times, and
            // a change of 24 dB within 20 ms bends it too. Without gliding this is
            // in the hundreds.
            let bend = out.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0f32, f32::max);
            let own = 0.1 * (std::f32::consts::TAU * hz as f32 / 48_000.0).powi(2);
            println!("{name}: bends {:.1} times as much as the tone alone", bend / own);
            assert!(bend < own * 20.0, "{name}: {bend} against {own}");
        }
    }

    #[test]
    fn working_out_and_running_32_bands_is_quick() {
        let eq = wide(|i| ((i as f32 * 0.7).sin() * 10.0).round());
        let start = std::time::Instant::now();
        (0..200).for_each(|_| assert!(Curve::new(&eq).top > 0.0));
        println!("one curve: {:.0} µs", start.elapsed().as_secs_f64() * 1e6 / 200.0);
        for (name, eq) in [("32 bands", eq), ("ten bands and three sliders", Eq { bass: 1.0, voice: 1.0, treble: 1.0, bands: Eq::default().bands.map(|b| Band { gain: 3.0, ..b }), ..Default::default() }), ("flat", wide(|_| 0.0))] {
            let mut chain = EqChain::default();
            chain.set(&Curve::new(&eq));
            let mut b = vec![0.01f32; 960];
            let start = std::time::Instant::now();
            for _ in 0..500 {
                chain.process(&mut b);
                b.iter_mut().enumerate().for_each(|(i, v)| *v = (i % 7) as f32 * 0.01);
            }
            if name == "flat" {
                assert!(chain.to.iter().all(|s| *s == Section::IDENTITY));
            }
            println!("{name}: {:.3}% of a core", start.elapsed().as_secs_f64() / 5.0 * 100.0);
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

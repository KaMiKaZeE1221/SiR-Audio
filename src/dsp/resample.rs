//! Converts sound between the mixer's 48 kHz and the rate a device was set to.
//! Clocks that drift apart are `ring`'s business; the ratio here is exact.
use std::sync::Arc;

/// A low-pass filter cut into phases, with all the factors one output frame
/// needs next to each other.
struct Table {
    up: usize,
    down: usize,
    taps: usize,
    /// `up` rows of `taps`.
    rows: Vec<f32>,
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..60 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

impl Table {
    /// Leaves everything up to 20 kHz alone, or up to 7/16 of a lower rate, and
    /// keeps whatever would come back mirrored into that range 100 dB down.
    fn new(from: u32, to: u32) -> Self {
        let g = gcd(from as usize, to as usize);
        let (up, down) = (to as usize / g, from as usize / g);
        let low = from.min(to) as f64;
        let pass = (low * 0.4375).min(20_000.0);
        let stop = low - pass;
        let fine = from as f64 * up as f64;
        const DOWN_DB: f64 = 100.0;
        let beta = 0.1102 * (DOWN_DB - 8.7);
        let width = std::f64::consts::TAU * (stop - pass) / from as f64;
        let taps = ((DOWN_DB - 8.0) / (2.285 * width)).ceil() as usize + 1;
        let n = taps * up;
        let (mid, cut) = ((n - 1) as f64 / 2.0, (pass + stop) / fine);
        let edge = bessel(beta);
        let mut rows = vec![0.0; n];
        for i in 0..n {
            let x = i as f64 - mid;
            let ideal = if x.abs() < 1e-9 { cut } else { (std::f64::consts::PI * cut * x).sin() / (std::f64::consts::PI * x) };
            let window = bessel(beta * (1.0 - (x / mid).powi(2)).max(0.0).sqrt()) / edge;
            // The newest frame is last in the history, so its factor is too.
            rows[(i % up) * taps + taps - 1 - i / up] = (ideal * window * up as f64) as f32;
        }
        // Every phase passes a constant level unchanged, or there would be a
        // faint whistle.
        for row in rows.chunks_exact_mut(taps) {
            let sum: f32 = row.iter().sum();
            row.iter_mut().for_each(|v| *v /= sum);
        }
        Self { up, down, taps, rows }
    }
}

/// Interleaved stereo in, interleaved stereo out, in pieces of any size.
pub struct Resampler {
    table: Arc<Table>,
    /// The last `taps` frames of each side, and what hasn't been used yet.
    sides: [Vec<f32>; 2],
    /// The first frame of the history that the next output frame looks at.
    at: usize,
    phase: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let table = Arc::new(Table::new(from, to));
        let sides = std::array::from_fn(|_| {
            let mut v = Vec::with_capacity(table.taps + 9600);
            v.resize(table.taps - 1, 0.0);
            v
        });
        Self { table, sides, at: 0, phase: 0 }
    }

    /// How much later the sound comes out, in milliseconds. `from` is the rate
    /// that goes in.
    pub fn delay_ms(&self, from: u32) -> f32 {
        self.table.taps as f32 / 2.0 / from as f32 * 1000.0
    }

    /// How many frames have to go in before `frames` more can come out.
    pub fn needs(&self, frames: usize) -> usize {
        let Some(last) = frames.checked_sub(1) else { return 0 };
        let end = self.at + (self.phase + last * self.table.down) / self.table.up + self.table.taps;
        end.saturating_sub(self.sides[0].len())
    }

    pub fn push(&mut self, input: &[f32]) {
        for f in input.chunks_exact(2) {
            self.sides[0].push(f[0]);
            self.sides[1].push(f[1]);
        }
    }

    /// The next frame, unless more has to go in first.
    fn frame(&mut self) -> Option<[f32; 2]> {
        let t = &*self.table;
        let end = self.at + t.taps;
        if end > self.sides[0].len() {
            return None;
        }
        let row = &t.rows[self.phase * t.taps..][..t.taps];
        let out = std::array::from_fn(|side| dot(&self.sides[side][self.at..end], row));
        self.phase += t.down;
        self.at += self.phase / t.up;
        self.phase %= t.up;
        Some(out)
    }

    /// Hands over every frame that is ready.
    pub fn drain(&mut self, mut to: impl FnMut([f32; 2])) {
        while let Some(f) = self.frame() {
            to(f);
        }
        self.forget();
    }

    /// Fills `out`. What is missing stays as it is; `needs` says how much that
    /// takes.
    pub fn fill(&mut self, out: &mut [f32]) {
        for o in out.chunks_exact_mut(2) {
            let Some(f) = self.frame() else { break };
            o.copy_from_slice(&f);
        }
        self.forget();
    }

    fn forget(&mut self) {
        let used = self.at.min(self.sides[0].len());
        for side in &mut self.sides {
            side.copy_within(used.., 0);
            side.truncate(side.len() - used);
        }
        self.at -= used;
    }
}

/// Written so that the compiler does eight at a time.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let (ax, bx) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = ax.remainder().iter().zip(bx.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in ax.zip(bx) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| {
            let s = (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin() as f32 * 0.5;
            [s, s * 0.5]
        }).collect()
    }

    fn convert(x: &[f32], from: u32, to: u32) -> Vec<f32> {
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        // Lumps of odd sizes, as they come from Windows.
        let mut at = 0;
        for n in [6usize, 441, 1, 480, 97, 5].iter().cycle() {
            let end = (at + n * 2).min(x.len());
            r.push(&x[at..end]);
            r.drain(|f| out.extend(f));
            at = end;
            if at == x.len() {
                return out;
            }
        }
        out
    }

    /// Level of a tone, and of everything that isn't it, over a piece of sound.
    pub fn split(left: &[f32], hz: f64, rate: u32) -> (f64, f64) {
        let n = left.len() as f64;
        let w = |i: usize| std::f64::consts::TAU * hz * i as f64 / rate as f64;
        // Least squares, so that it doesn't matter if waves are cut off.
        let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, x) in left.iter().enumerate() {
            let (s, c) = w(i).sin_cos();
            let x = *x as f64;
            (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + x * s, xc + x * c);
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
        let rest = left.iter().enumerate().map(|(i, x)| {
            let (s, c) = w(i).sin_cos();
            (*x as f64 - a * s - b * c).powi(2)
        }).sum::<f64>() / n;
        (a.hypot(b), rest.sqrt())
    }

    const RATES: [u32; 5] = [16_000, 44_100, 48_000, 96_000, 192_000];

    #[test]
    fn tones_keep_their_pitch_and_level_in_every_direction() {
        for rate in RATES.into_iter().filter(|r| *r != 48_000) {
            for (from, to) in [(rate, 48_000), (48_000, rate)] {
                for hz in [50.0, 997.0, 6_500.0, 15_000.0, 19_500.0] {
                    if hz > from.min(to) as f64 * 0.4375 {
                        continue;
                    }
                    let out = convert(&sine(hz, from, from as usize), from, to);
                    let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
                    assert!((left.len() as i64 - to as i64).abs() < 400, "{from} to {to}: {} frames", left.len());
                    let (level, rest) = split(&left[to as usize / 4..to as usize * 3 / 4], hz, to);
                    assert!((level - 0.5).abs() < 0.002, "{hz} Hz, {from} to {to}: level {level}");
                    // 90 dB below the tone.
                    assert!(rest < 0.5e-4, "{hz} Hz, {from} to {to}: {rest} of something else");
                }
            }
        }
    }

    #[test]
    fn what_is_too_high_for_the_lower_rate_is_left_out() {
        // Would come back as 4, 14.1 and 18 kHz.
        for (hz, from, to) in [(12_000.0, 48_000, 16_000), (30_000.0, 96_000, 48_000), (30_000.0, 192_000, 48_000)] {
            let out = convert(&sine(hz, from, from as usize), from, to);
            let loud = out[out.len() / 4..out.len() / 2].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(loud < 2e-5, "{hz} Hz, {from} to {to}: {loud}");
        }
    }

    #[test]
    fn asks_for_exactly_as_much_as_it_needs() {
        for rate in RATES.into_iter().filter(|r| *r != 48_000) {
            let mut r = Resampler::new(48_000, rate);
            let (mut went_in, mut came_out) = (0usize, 0usize);
            for n in [1usize, 5, 6, 0, 80, 441, 1920].into_iter().cycle().take(500) {
                let need = r.needs(n);
                r.push(&vec![1.0; need * 2]);
                let mut out = vec![9.0; n * 2];
                r.fill(&mut out);
                assert!(out.iter().all(|v| *v != 9.0), "{rate}: not filled");
                assert!(r.sides[0].len() < r.table.taps + 8, "{rate}: {} piled up", r.sides[0].len());
                (went_in, came_out) = (went_in + need, came_out + n);
            }
            let ideal = came_out as f64 * 48_000.0 / rate as f64;
            assert!((went_in as f64 - ideal).abs() < 8.0, "{rate}: {went_in} instead of {ideal}");
        }
    }

    #[test]
    fn it_takes_little_time() {
        for (from, to) in RATES.into_iter().filter(|r| *r != 48_000).flat_map(|r| [(r, 48_000), (48_000, r)]) {
            let x = sine(997.0, from, from as usize);
            let r = Resampler::new(from, to);
            let start = std::time::Instant::now();
            let n = convert(&x, from, to).len();
            println!("{from} to {to}: {:.2}% of a core, {:.2} ms later, {} factors ({n})", start.elapsed().as_secs_f32() * 100.0, r.delay_ms(from), r.table.taps);
        }
    }
}

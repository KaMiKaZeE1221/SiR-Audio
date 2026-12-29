//! A sound in memory. It can be played while it is still being read.
use super::decode::{self, Trouble, MOST_SECONDS, RATE};
use crate::dsp::eq::{Biquad, Coefs};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::*};
use std::sync::OnceLock;

/// Frames in one piece: a second.
const CHUNK: usize = RATE;
/// Points of the drawn wave per second.
pub const POINTS: usize = 100;

struct Chunk {
    /// Files may be louder than full scale; this brings it back.
    scale: f32,
    frames: Box<[[i16; 2]]>,
    points: [u8; POINTS],
}

pub struct Pcm {
    chunks: Box<[OnceLock<Chunk>]>,
    /// How long it is. A guess until all of it has been read.
    frames: AtomicUsize,
    /// 0 while being read, 1 when done, 2 if that failed.
    state: AtomicU8,
}

pub enum Spot {
    At([f32; 2]),
    /// Not read yet.
    Wait,
    End,
}

impl Pcm {
    pub fn new(frames: usize) -> Self {
        let frames = frames.min(MOST_SECONDS * RATE);
        // One more, in case the guess was short.
        Self { chunks: (0..frames / CHUNK + 2).map(|_| OnceLock::new()).collect(), frames: AtomicUsize::new(frames), state: AtomicU8::new(0) }
    }

    pub fn frames(&self) -> usize {
        self.frames.load(Acquire)
    }

    pub fn failed(&self) -> bool {
        self.state.load(Acquire) == 2
    }

    pub fn ready(&self) -> bool {
        self.state.load(Acquire) == 1
    }

    pub fn bytes(&self) -> usize {
        self.frames() * 4
    }

    #[inline]
    pub fn at(&self, i: usize) -> Spot {
        if i >= self.frames() {
            return Spot::End;
        }
        match self.chunks.get(i / CHUNK).and_then(|c| c.get()) {
            Some(c) => match c.frames.get(i % CHUNK) {
                Some(f) => Spot::At([f[0] as f32 * c.scale, f[1] as f32 * c.scale]),
                None => Spot::End,
            },
            None if self.state.load(Acquire) == 0 => Spot::Wait,
            None => Spot::End,
        }
    }

    /// The wave as it has been read so far, 0 to 1.
    pub fn wave(&self) -> Vec<f32> {
        let n = (self.frames() * POINTS).div_ceil(RATE);
        (0..n).map(|i| self.chunks.get(i / POINTS).and_then(|c| c.get()).map_or(0.0, |c| c.points[i % POINTS] as f32 / 255.0)).collect()
    }

    fn put(&self, i: usize, part: &[[f32; 2]]) {
        let Some(c) = self.chunks.get(i) else { return };
        let peak = part.iter().flatten().fold(1.0f32, |m, v| m.max(v.abs()));
        let (up, scale) = (32767.0 / peak, peak / 32767.0);
        let mut points = [0; POINTS];
        for (p, w) in points.iter_mut().zip(part.chunks(CHUNK / POINTS)) {
            *p = (w.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs())).min(1.0) * 255.0) as u8;
        }
        let _ = c.set(Chunk { scale, frames: part.iter().map(|f| f.map(|v| (v * up).round() as i16)).collect(), points });
    }

    /// Reads the file into it. Whatever happens, it ends up ready or failed.
    pub fn read(&self, path: &Path) -> Result<(), Trouble> {
        let r = guarded(|| {
            let mut r = decode::open(path)?;
            let (mut part, mut i) = (Vec::with_capacity(CHUNK * 2), 0);
            while r.next(&mut part)? {
                while part.len() >= CHUNK {
                    self.put(i, &part[..CHUNK]);
                    part.drain(..CHUNK);
                    i += 1;
                }
                if i >= self.chunks.len() {
                    break;
                }
            }
            self.put(i, &part);
            Ok((i * CHUNK + part.len()).min(self.chunks.len() * CHUNK))
        });
        match r {
            Ok(n) => {
                self.frames.store(n, Release);
                self.state.store(1, Release);
                Ok(())
            }
            Err(e) => {
                self.state.store(2, Release);
                Err(e)
            }
        }
    }

    /// One that is all there already.
    pub fn of(sound: &[[f32; 2]]) -> Self {
        let p = Self::new(sound.len());
        sound.chunks(CHUNK).enumerate().for_each(|(i, c)| p.put(i, c));
        p.state.store(1, Release);
        p
    }
}

/// A broken file may trip the reader up in ways nobody thought of. That ends
/// the reading, not the app.
fn guarded<T>(f: impl FnOnce() -> Result<T, Trouble>) -> Result<T, Trouble> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        note!("Soundboard: a file confused its reader");
        Err(Trouble::Damaged)
    })
}

/// What has to be known about a new sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub ms: u32,
    /// In LUFS.
    pub loudness: f32,
}

/// Loudness much as broadcasters measure it (ITU-R BS.1770), over a whole
/// sound. The filters are our own and differ from theirs by a few tenths of a
/// decibel.
struct Loudness {
    filters: [(Coefs, Biquad); 2],
    /// Energy of each tenth of a second.
    tenths: Vec<f64>,
    sum: f64,
    n: usize,
}

impl Loudness {
    fn new() -> Self {
        use crate::params::BandKind::*;
        // A head's worth of treble, and less bass.
        let filters = [Coefs::new(HighShelf, 1681.97, 4.0, 0.7072), Coefs::new(LowCut, 38.135, 0.0, 0.5003)].map(|c| (c, Biquad::default()));
        Self { filters, tenths: Vec::new(), sum: 0.0, n: 0 }
    }

    fn add(&mut self, sound: &[[f32; 2]]) {
        for f in sound {
            for (ch, v) in f.iter().enumerate() {
                let v = self.filters.iter_mut().fold(*v, |v, (c, b)| b.run(c, ch, v)) as f64;
                self.sum += v * v;
            }
            self.n += 1;
            if self.n == RATE / 10 {
                self.tenths.push(self.sum / self.n as f64);
                (self.sum, self.n) = (0.0, 0);
            }
        }
    }

    fn result(mut self) -> f32 {
        if self.tenths.len() < 4 {
            // Shorter than one window: all of it counts.
            let whole = self.sum + self.tenths.iter().sum::<f64>() * (RATE / 10) as f64;
            self.tenths = vec![whole / (self.n + self.tenths.len() * RATE / 10).max(1) as f64; 4];
        }
        let level = |e: f64| -0.691 + 10.0 * e.max(1e-12).log10();
        let windows: Vec<f64> = self.tenths.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
        let mean = |over: f64| {
            let w: Vec<f64> = windows.iter().copied().filter(|e| level(*e) > over).collect();
            w.iter().sum::<f64>() / w.len().max(1) as f64
        };
        let first = mean(-70.0);
        level(mean(level(first) - 10.0)) as f32
    }
}

/// Reads all of a file without keeping it.
pub fn examine(path: &Path) -> Result<Facts, Trouble> {
    guarded(|| {
        let mut r = decode::open(path)?;
        let (mut part, mut n, mut peak, mut loud) = (Vec::new(), 0, 0.0f32, Loudness::new());
        while r.next(&mut part)? {
            n += part.len();
            peak = part.iter().flatten().fold(peak, |m, v| m.max(v.abs()));
            loud.add(&part);
            part.clear();
        }
        if n < RATE / 200 || peak < 1e-4 {
            return Err(Trouble::Silent);
        }
        Ok(Facts { ms: (n * 1000).div_ceil(RATE) as u32, loudness: loud.result() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_is_that_of_the_standard() {
        // A 997 Hz tone at full scale on one side measures -3.01 LUFS.
        let tone: Vec<[f32; 2]> = (0..RATE * 3).map(|i| [(i as f32 * 997.0 / RATE as f32 * std::f32::consts::TAU).sin(), 0.0]).collect();
        let mut l = Loudness::new();
        l.add(&tone);
        let v = l.result();
        assert!((v + 3.01).abs() < 0.4, "{v}");
    }

    #[test]
    fn sound_comes_back_as_it_went_in() {
        let x: Vec<[f32; 2]> = (0..RATE + 700).map(|i| [(i as f32 * 0.01).sin() * 1.7, 0.25]).collect();
        let p = Pcm::of(&x);
        for (i, want) in x.iter().enumerate() {
            let Spot::At(got) = p.at(i) else { panic!() };
            assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4);
        }
        assert!(matches!(p.at(x.len()), Spot::End));
        assert!(matches!(Pcm::new(100_000).at(5), Spot::Wait));
    }
}

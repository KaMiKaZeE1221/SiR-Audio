//! The voice changer: makes a voice higher, lower, larger, smaller or stranger.
//! Works on one voice, in one piece of its waveform per vibration of the vocal
//! cords. Moving those pieces closer together raises the pitch; playing each of
//! them faster makes the mouth and throat they came from smaller. That is why
//! the two can be set apart from each other.
use super::eq::{Biquad, Coefs};
use super::{coef, from_db, RATE};
use crate::disguises::{Carrier, Fx};
use crate::params::BandKind;
use std::f32::consts::TAU;

const RING: usize = 1 << 14;
/// Settings follow the sliders in steps of this many frames.
const STEP: usize = 32;
/// The most the voice may come out later, in frames.
const LATEST: f32 = 1800.0;

/// The last bit of sound, by the number of the frame.
struct History {
    buf: Box<[f32; RING]>,
    end: i64,
}

impl History {
    fn new() -> Self {
        Self { buf: vec![0.0; RING].into_boxed_slice().try_into().unwrap(), end: 0 }
    }

    fn push(&mut self, v: f32) {
        self.buf[self.end as usize & (RING - 1)] = v;
        self.end += 1;
    }

    #[inline]
    fn get(&self, i: i64) -> f32 {
        self.buf[i as usize & (RING - 1)]
    }

    /// Between two frames, on a curve through four.
    #[inline]
    fn between(&self, at: f64) -> f32 {
        let i = at.floor();
        let t = (at - i) as f32;
        let i = i as i64;
        let (a, b, c, d) = (self.get(i - 1), self.get(i), self.get(i + 1), self.get(i + 2));
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        ((c3 * t + c2) * t + c1) * t + b
    }
}

/// Finds out how high a voice is, 200 times a second.
struct Tracker {
    low: [Biquad; 2],
    coefs: Coefs,
    /// A quarter of the rate is plenty for this.
    small: [f32; Self::KEEP],
    skip: usize,
    fresh: usize,
    /// Frames between two pulses, and whether there are any.
    period: f32,
    voiced: bool,
    misses: u32,
}

impl Tracker {
    const DOWN: usize = 4;
    /// 60 to 500 Hz.
    const LAGS: std::ops::Range<usize> = 24..200;
    const WINDOW: usize = 240;
    const KEEP: usize = 200 + Self::WINDOW + 2;
    const EVERY: usize = 60;

    fn new() -> Self {
        Self { low: Default::default(), coefs: Coefs::new(BandKind::HighCut, 1000.0, 0.0, 0.707), small: [0.0; Self::KEEP], skip: 0, fresh: 0, period: 400.0, voiced: false, misses: 0 }
    }

    fn push(&mut self, v: f32) {
        let v = self.low[0].run(&self.coefs, 0, v);
        let v = self.low[1].run(&self.coefs, 0, v);
        self.skip += 1;
        if self.skip < Self::DOWN {
            return;
        }
        self.skip = 0;
        // Written from the back in lumps, so that it isn't moved every time.
        self.small.copy_within(1.., 0);
        self.small[Self::KEEP - 1] = v;
        self.fresh += 1;
        if self.fresh == Self::EVERY {
            self.fresh = 0;
            self.look();
        }
    }

    fn look(&mut self) {
        let x = &self.small[..];
        let now = &x[Self::KEEP - Self::WINDOW..];
        let power = now.iter().map(|v| v * v).sum::<f32>() / Self::WINDOW as f32;
        if power < 1e-7 {
            self.miss();
            return;
        }
        // How different the sound is from itself a little earlier.
        let mut d = [1.0f32; 202];
        let mut sum = 0.0;
        for lag in 1..=Self::LAGS.end {
            let before = &x[Self::KEEP - Self::WINDOW - lag..][..Self::WINDOW];
            let e = differ(now, before);
            sum += e;
            d[lag] = if sum > 0.0 { e * lag as f32 / sum } else { 1.0 };
        }
        let dip = |i: usize| d[i] <= d[i - 1] && d[i] <= d[i + 1];
        let (mut best, mut low) = (0, 0.4f32);
        for i in Self::LAGS {
            if dip(i) && d[i] < low - 0.08 {
                (best, low) = (i, d[i]);
                if low < 0.08 {
                    break;
                }
            }
        }
        if best == 0 {
            self.miss();
            return;
        }
        // Half and double the pitch look much alike. What fits what was just
        // heard wins.
        if self.voiced {
            let old = self.period / Self::DOWN as f32;
            let near = ((old * 0.85) as usize).max(Self::LAGS.start)..((old * 1.18) as usize + 1).min(Self::LAGS.end);
            if !near.contains(&best) {
                if let Some(i) = near.filter(|i| dip(*i)).min_by(|a, b| d[*a].total_cmp(&d[*b])).filter(|i| d[*i] < low + 0.12) {
                    best = i;
                }
            }
        }
        let (a, b, c) = (d[best - 1], d[best], d[best + 1]);
        let bend = a - 2.0 * b + c;
        let exact = best as f32 + if bend > 1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        let new = exact * Self::DOWN as f32;
        let close = (new / self.period - 1.0).abs() < 0.2;
        self.period = if self.voiced && close { self.period + (new - self.period) * 0.6 } else { new };
        self.voiced = true;
        self.misses = 0;
    }

    fn miss(&mut self) {
        // One bad look isn't the end of a vowel.
        self.misses += 1;
        if self.misses > 1 {
            self.voiced = false;
        }
    }
}

/// Sum of squared differences, eight at a time.
fn differ(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0.0f32; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            let d = a[i] - b[i];
            s[i] += d * d;
        }
    }
    s.iter().sum()
}

/// One piece of the voice on its way out.
#[derive(Clone, Copy, Default)]
struct Grain {
    /// Middle of it, in the history and in what comes out.
    from: f64,
    to: f64,
    /// Half its length in what comes out. 0 means there is none.
    half: f32,
    gain: f32,
}

const GRAINS: usize = 16;

struct Shifter {
    past: History,
    tracker: Tracker,
    grains: [Grain; GRAINS],
    /// Where the next piece goes, in frames that have come out.
    next: f64,
    last: Grain,
    last_voiced: bool,
    delay: f32,
    out: i64,
    wobble: f32,
}

struct Shift {
    /// As factors.
    pitch: f32,
    body: f32,
    melody: f32,
    note: f32,
    wobble: f32,
    wobble_hz: f32,
}

impl Shifter {
    fn new() -> Self {
        let mut past = History::new();
        // So that nothing ever looks before the beginning.
        past.end = RING as i64;
        Self { past, tracker: Tracker::new(), grains: [Grain::default(); GRAINS], next: RING as f64, last: Grain { from: RING as f64 - 1000.0, ..Default::default() }, last_voiced: false, delay: 500.0, out: RING as i64, wobble: 0.0 }
    }

    /// How high the voice comes out, in Hz.
    fn hz(&self, s: &Shift) -> f32 {
        let own = RATE / self.tracker.period;
        let kept = (s.note.ln() + (own.ln() - s.note.ln()) * s.melody).exp();
        let bend = if s.wobble > 0.0 { 2f32.powf(s.wobble * (TAU * self.wobble).sin() / 12.0) } else { 1.0 };
        (kept * s.pitch * bend).clamp(30.0, 1500.0)
    }

    /// Prepares the piece that is due now.
    fn plan(&mut self, s: &Shift) {
        let t = self.tracker.period;
        let voiced = self.tracker.voiced;
        let (gap, half) = if voiced { (RATE / self.hz(s), t / s.body) } else { (240.0, 240.0) };
        // How much later things have to come out, so that all of the voice that
        // is needed is there already.
        let need = if voiced { half + 0.75 * t + 24.0 } else { 240.0 * s.body.max(1.0) + 280.0 };
        let need = need.min(LATEST);
        self.delay = if need > self.delay { need } else { self.delay - (self.delay - need).min(gap * 0.01) };
        let half = if voiced { half.min(self.delay - 0.75 * t - 24.0).max(t * 0.4) } else { half };
        let to = self.next;
        let want = to - self.delay as f64;
        let from = if !voiced {
            want
        } else if !self.last_voiced {
            // The strongest point of a vibration is the best middle for a piece.
            let (mut at, mut most) = (want, 0.0);
            let r = (t * 0.5) as i64;
            for i in (-r..=r).step_by(2) {
                let i = want as i64 + i;
                let v = (self.past.get(i - 2) + self.past.get(i) + self.past.get(i + 2)).abs();
                if v > most {
                    (at, most) = (i as f64, v);
                }
            }
            at
        } else {
            let k = ((want - self.last.from) / t as f64).round().max(0.0);
            self.align(self.last.from + k * t as f64, t)
        };
        // Pieces closer together add up to more.
        let gain = if voiced { (gap / half).sqrt().clamp(0.3, 1.4) } else { 1.0 };
        let g = Grain { from, to, half, gain };
        self.last = Grain { from, ..g };
        self.last_voiced = voiced;
        if let Some(free) = self.grains.iter_mut().find(|g| g.half == 0.0) {
            *free = g;
        }
        self.next += gap as f64;
    }

    /// Moves a guess to where the voice looks most like it did around the last
    /// piece, so that all pieces are cut at the same point of a vibration.
    fn align(&self, guess: f64, t: f32) -> f64 {
        let old = self.last.from;
        if guess == old {
            return old;
        }
        let (guess, old) = (guess as i64, old as i64);
        let (r, back, ahead) = ((t * 0.12) as i64, (t * 0.75) as i64, (t * 0.25) as i64);
        let score = |at: i64| {
            let (mut ab, mut bb) = (0.0f32, 1e-9f32);
            for k in (-back..ahead).step_by(5) {
                let (a, b) = (self.past.get(old + k), self.past.get(at + k));
                ab += a * b;
                bb += b * b;
            }
            ab / bb.sqrt()
        };
        let mut best = (guess, score(guess) * 1.02);
        for i in (-r..=r).step_by(3) {
            let v = score(guess + i);
            if v > best.1 {
                best = (guess + i, v);
            }
        }
        for i in [-1, 1] {
            let v = score(best.0 + i);
            if v > best.1 {
                best = (best.0 + i, v);
            }
        }
        best.0 as f64
    }

    fn process(&mut self, s: &Shift, buf: &mut [f32]) {
        for v in buf.iter() {
            self.past.push(*v);
            self.tracker.push(*v);
        }
        self.wobble = (self.wobble + s.wobble_hz * buf.len() as f32 / RATE).fract();
        for v in buf.iter_mut() {
            let now = self.out as f64;
            // A piece begins half its length before its middle.
            while now >= self.next - (self.tracker.period / s.body).max(240.0) as f64 {
                self.plan(s);
            }
            *v = 0.0;
            for g in self.grains.iter_mut().filter(|g| g.half > 0.0) {
                let d = (now - g.to) as f32;
                if d >= g.half {
                    g.half = 0.0;
                } else if d > -g.half {
                    let w = 0.5 + 0.5 * (d / g.half * std::f32::consts::PI).cos();
                    *v += self.past.between(g.from + (d * s.body) as f64) * w * g.gain;
                }
            }
            self.out += 1;
        }
    }
}

const BANDS: usize = 24;

/// Gives a sound of our own the shape of the voice: a hum makes a robot, noise
/// makes a whisper.
struct Vocoder {
    coefs: [[f32; BANDS]; 3],
    /// Two filters in a row, for the voice and for our own sound.
    voice: [[[f32; BANDS]; 2]; 2],
    own: [[[f32; BANDS]; 2]; 2],
    env: [f32; BANDS],
}

impl Vocoder {
    fn new() -> Self {
        let mut coefs = [[0.0; BANDS]; 3];
        for i in 0..BANDS {
            // From 110 Hz to 9 kHz.
            let hz = 110.0 * (9000.0f32 / 110.0).powf(i as f32 / (BANDS - 1) as f32);
            let w = TAU * hz / RATE;
            let alpha = w.sin() / (2.0 * 4.2);
            let a0 = 1.0 + alpha;
            (coefs[0][i], coefs[1][i], coefs[2][i]) = (alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
        }
        Self { coefs, voice: Default::default(), own: Default::default(), env: [0.0; BANDS] }
    }

    /// Band-passes, all at once.
    #[inline]
    fn filter(c: &[[f32; BANDS]; 3], z: &mut [[f32; BANDS]; 2], x: &[f32; BANDS]) -> [f32; BANDS] {
        let mut y = [0.0; BANDS];
        for i in 0..BANDS {
            y[i] = c[0][i] * x[i] + z[0][i];
            z[0][i] = z[1][i] - c[1][i] * y[i];
            z[1][i] = -c[0][i] * x[i] - c[2][i] * y[i];
        }
        y
    }

    #[inline]
    fn run(&mut self, voice: f32, own: f32) -> f32 {
        let c = &self.coefs;
        let v = Self::filter(c, &mut self.voice[0], &[voice; BANDS]);
        let v = Self::filter(c, &mut self.voice[1], &v);
        let o = Self::filter(c, &mut self.own[0], &[own; BANDS]);
        let o = Self::filter(c, &mut self.own[1], &o);
        let mut sum = 0.0;
        for i in 0..BANDS {
            let a = v[i].abs();
            // 2 ms to rise and 10 to fall.
            let k = if a > self.env[i] { 0.0104 } else { 0.0021 };
            self.env[i] += (a - self.env[i]) * k;
            sum += o[i] * self.env[i];
        }
        sum
    }
}

/// Keeps a stage as loud as what went into it.
#[derive(Default)]
struct Matcher {
    before: f32,
    after: f32,
}

impl Matcher {
    #[inline]
    fn run(&mut self, before: f32, after: f32) -> f32 {
        self.before += (before * before - self.before) * 0.0008;
        self.after += (after * after - self.after) * 0.0008;
        after * (self.before / (self.after + 1e-9)).sqrt().min(30.0)
    }
}

struct Delay {
    buf: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(frames: usize) -> Self {
        Self { buf: vec![0.0; frames], at: 0 }
    }

    #[inline]
    fn push(&mut self, v: f32) {
        self.at = if self.at + 1 >= self.buf.len() { 0 } else { self.at + 1 };
        self.buf[self.at] = v;
    }

    /// `ago` frames back, at least one.
    #[inline]
    fn get(&self, ago: f32) -> f32 {
        let n = self.buf.len();
        let ago = ago.clamp(0.0, (n - 2) as f32);
        let i = ago as usize;
        let at = |i: usize| self.buf[(self.at + n - i) % n];
        at(i) + (at(i + 1) - at(i)) * (ago - i as f32)
    }
}

/// A room: many echoes that blur into each other (after Schroeder and Moorer).
struct Room {
    /// Keeps the bass out: it would pile up into a rumble.
    bass: [f32; 2],
    combs: [(Delay, f32); 6],
    passes: [Delay; 3],
}

impl Room {
    fn new() -> Self {
        Self { bass: [0.0; 2], combs: [1687, 1789, 1931, 2053, 2203, 2371].map(|n| (Delay::new(n), 0.0)), passes: [601, 467, 241].map(Delay::new) }
    }

    #[inline]
    fn run(&mut self, x: f32, size: f32) -> f32 {
        let back = 0.70 + 0.26 * size;
        let x = self.bass.iter_mut().fold(x, |x, b| {
            *b += (x - *b) * 0.024;
            x - *b
        });
        let mut sum = 0.0;
        for (d, soft) in &mut self.combs {
            let y = d.buf[(d.at + 1) % d.buf.len()];
            *soft += (y - *soft) * 0.6;
            d.push(x + *soft * back);
            sum += y;
        }
        let mut v = sum * 0.16;
        for d in &mut self.passes {
            let y = d.buf[(d.at + 1) % d.buf.len()];
            let w = v + y * 0.5;
            d.push(w);
            v = y - w * 0.5;
        }
        v
    }
}

/// A saw without the whistling that a plain one has at this rate.
#[inline]
fn saw(phase: f32, step: f32) -> f32 {
    let edge = |t: f32| {
        if t < step {
            let t = t / step;
            t + t - t * t - 1.0
        } else if t > 1.0 - step {
            let t = (t - 1.0) / step;
            t * t + t + t + 1.0
        } else {
            0.0
        }
    };
    2.0 * phase - 1.0 - edge(phase)
}

/// One voice, ready to be worn.
struct Disguiser {
    now: Fx,
    fresh: bool,
    shifter: Shifter,
    vocoder: Vocoder,
    same: Matcher,
    phases: [f32; 4],
    noise: u32,
    ring: f32,
    held: (f32, f32),
    filters: [Biquad; 4],
    cuts: (f32, f32),
    coefs: [Coefs; 2],
    shake: f32,
    chorus: Delay,
    sway: f32,
    echo: Delay,
    room: Room,
}

impl Disguiser {
    fn new() -> Self {
        Self {
            now: Fx::default(), fresh: true, shifter: Shifter::new(), vocoder: Vocoder::new(), same: Matcher::default(), phases: [0.0; 4], noise: 1,
            ring: 0.0, held: (0.0, 1.0), filters: Default::default(), cuts: (0.0, 0.0), coefs: [Coefs::IDENTITY; 2], shake: 0.0,
            chorus: Delay::new(2400), sway: 0.0, echo: Delay::new(RATE as usize + 2), room: Room::new(),
        }
    }

    fn process(&mut self, fx: &Fx, buf: &mut [f32]) {
        for part in buf.chunks_mut(STEP) {
            if self.fresh {
                (self.now, self.fresh) = (fx.clone(), false);
            } else if self.now != *fx {
                self.now.approach(fx, coef(12.0) * STEP as f32);
            }
            self.step(part);
        }
    }

    fn step(&mut self, buf: &mut [f32]) {
        let f = &self.now;
        let s = Shift { pitch: 2f32.powf(f.pitch / 12.0), body: 2f32.powf(f.body / 12.0), melody: f.melody, note: f.note, wobble: f.wobble, wobble_hz: f.wobble_hz };
        if f.shifts() {
            self.shifter.process(&s, buf);
        }
        if f.robot > 0.001 || f.whisper > 0.001 {
            let hz = if f.follow { if f.shifts() { self.shifter.hz(&s) } else { f.note } } else { f.note };
            let chord: &[(f32, f32)] = match f.carrier {
                Carrier::Hum => &[(1.0, 1.0), (1.004, 0.6)],
                Carrier::Chord => &[(1.0, 1.0), (1.1892, 0.8), (1.4983, 0.8), (0.5, 0.7)],
            };
            let hum = f.robot / (f.robot + f.whisper);
            let wet = (f.robot + f.whisper).min(1.0);
            for v in buf.iter_mut() {
                let x = *v;
                let mut own = 0.0;
                for (p, (up, gain)) in self.phases.iter_mut().zip(chord) {
                    let step = hz * up / RATE;
                    *p = (*p + step).fract();
                    own += saw(*p, step) * gain;
                }
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let noise = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
                // A little noise in the hum too, for the s and the t.
                let own = own * 0.4 * hum + noise * (1.0 - hum + 0.12 * hum) * 1.5;
                let y = self.vocoder.run(x, own);
                *v = x * (1.0 - wet) + self.same.run(x, y) * wet;
            }
        }
        if f.ring > 0.001 {
            for v in buf.iter_mut() {
                self.ring = (self.ring + f.ring_hz / RATE).fract();
                *v *= 1.0 - f.ring + f.ring * 1.4 * (TAU * self.ring).sin();
            }
        }
        if f.crush > 0.001 {
            let step = 1.0 / (1.0 + f.crush * f.crush * 15.0);
            let levels = 2f32.powf(12.0 - 8.0 * f.crush);
            for v in buf.iter_mut() {
                self.held.1 += step;
                if self.held.1 >= 1.0 {
                    self.held = ((*v * levels).round() / levels, self.held.1 - 1.0);
                }
                *v = self.held.0;
            }
        }
        if f.drive > 0.001 {
            let up = from_db(f.drive * 36.0);
            let down = 1.0 / up.powf(0.72);
            for v in buf.iter_mut() {
                // Uneven, as anything that really distorts is.
                *v = ((*v * up + 0.15 * f.drive).tanh() - (0.15 * f.drive).tanh()) * down;
            }
        }
        if f.low_cut > 25.0 || f.high_cut < 19_000.0 {
            if self.cuts != (f.low_cut, f.high_cut) {
                self.cuts = (f.low_cut, f.high_cut);
                self.coefs = [Coefs::new(BandKind::LowCut, f.low_cut, 0.0, 0.8), Coefs::new(BandKind::HighCut, f.high_cut, 0.0, 0.8)];
            }
            for v in buf.iter_mut() {
                *v = self.filters.iter_mut().enumerate().fold(*v, |v, (i, b)| b.run(&self.coefs[i / 2], 0, v));
            }
        }
        if f.shake > 0.001 {
            for v in buf.iter_mut() {
                self.shake = (self.shake + f.shake_hz / RATE).fract();
                *v *= 1.0 - f.shake * (0.5 + 0.5 * (TAU * self.shake).sin());
            }
        }
        if f.chorus > 0.001 {
            for v in buf.iter_mut() {
                self.chorus.push(*v);
                self.sway = (self.sway + 0.7 / RATE).fract();
                let more: f32 = (0..3).map(|i| {
                    let p = (self.sway * (1.0 + i as f32 * 0.37) + i as f32 / 3.0) * TAU;
                    self.chorus.get(560.0 + 330.0 * i as f32 + 110.0 * p.sin())
                }).sum();
                *v = (*v + more * 0.75 * f.chorus) / (1.0 + 0.55 * f.chorus);
            }
        }
        if f.echo > 0.001 {
            let ago = f.echo_ms * RATE / 1000.0;
            for v in buf.iter_mut() {
                let old = self.echo.get(ago);
                self.echo.push(*v + old * f.echo_back);
                *v += old * f.echo;
            }
        }
        if f.room > 0.001 {
            for v in buf.iter_mut() {
                let wet = self.room.run(*v, f.room_size);
                *v = *v * (1.0 - 0.5 * f.room) + wet * f.room;
            }
        }
        let level = from_db(f.level_db);
        for v in buf.iter_mut() {
            *v *= level;
            if !v.is_finite() || v.abs() < 1e-20 {
                *v = 0.0;
            }
        }
    }

    fn delay_ms(&self) -> f32 {
        if self.now.shifts() { self.shifter.delay / RATE * 1000.0 } else { 0.0 }
    }
}

/// How long a voice listens before it is heard, and how long it takes to come in
/// and go, in frames.
const LISTEN: usize = 2880;
const BLEND: usize = 1440;

/// Puts voices on and takes them off without a click. Made outside the audio
/// thread, which only ever uses it.
pub struct Wardrobe {
    /// With what each was made for: its number, and whether it takes the voice
    /// apart, which changes how late it comes out.
    slots: [((u32, bool), Disguiser); 2],
    /// Which slot is worn, or none for the voice as it is.
    worn: Option<usize>,
    /// Where it is going, and how far that is.
    change: Option<(Option<usize>, usize)>,
    mono: Vec<f32>,
    other: Vec<f32>,
}

impl Wardrobe {
    pub fn new(block: usize) -> Self {
        Self { slots: std::array::from_fn(|_| ((0, false), Disguiser::new())), worn: None, change: None, mono: Vec::with_capacity(block), other: Vec::with_capacity(block) }
    }

    pub fn idle(&self) -> bool {
        self.worn.is_none() && self.change.is_none()
    }

    /// How much later the voice comes out because of this.
    pub fn delay_ms(&self) -> f32 {
        self.worn.map_or(0.0, |i| self.slots[i].1.delay_ms())
    }

    /// `want` is the voice to wear: its number and what it does.
    pub fn process(&mut self, want: Option<(u32, &Fx)>, buf: &mut [f32]) {
        if self.change.is_none() {
            let (now, next) = (self.worn.map(|i| self.slots[i].0), want.map(|w| (w.0, w.1.shifts())));
            if now != next {
                let to = next.map(|id| {
                    let i = if self.worn == Some(0) { 1 } else { 0 };
                    self.slots[i].0 = id;
                    self.slots[i].1.reset();
                    i
                });
                // The plain voice is there at once.
                self.change = Some((to, if to.is_some() { 0 } else { LISTEN }));
            }
        }
        if self.idle() {
            return;
        }
        let to = self.change.map(|c| c.0);
        self.mono.clear();
        self.mono.extend(buf.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        self.other.clear();
        self.other.extend(&self.mono);
        // A voice that is on its way out goes on as it was.
        let run = |slot: &mut ((u32, bool), Disguiser), buf: &mut [f32]| {
            let now = slot.1.now.clone();
            let fx = want.filter(|w| (w.0, w.1.shifts()) == slot.0).map_or(&now, |w| w.1);
            slot.1.process(fx, buf);
        };
        if let Some(i) = self.worn {
            run(&mut self.slots[i], &mut self.mono);
        }
        if let Some(Some(i)) = to {
            run(&mut self.slots[i], &mut self.other);
        }
        let (old, new) = (self.worn.is_some(), to.flatten().is_some());
        let mut at = self.change.map_or(0, |c| c.1);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let k = if to.is_some() { (at.saturating_sub(LISTEN) as f32 / BLEND as f32).min(1.0) } else { 0.0 };
            at += 1;
            for v in f {
                let a = if old { self.mono[i] } else { *v };
                let b = if new { self.other[i] } else { *v };
                *v = if k <= 0.0 { a } else { a + (b - a) * k };
            }
        }
        if let Some((to, _)) = self.change {
            self.change = Some((to, at));
            if at >= LISTEN + BLEND {
                (self.worn, self.change) = (to, None);
            }
        }
    }
}

impl Disguiser {
    /// As new, without asking for memory.
    fn reset(&mut self) {
        self.fresh = true;
        let s = &mut self.shifter;
        s.past.buf.fill(0.0);
        s.past.end = RING as i64;
        s.tracker = Tracker::new();
        s.grains = [Grain::default(); GRAINS];
        (s.next, s.out, s.last_voiced, s.delay, s.last.from) = (RING as f64, RING as i64, false, 500.0, RING as f64 - 1000.0);
        self.vocoder = Vocoder::new();
        self.same = Matcher::default();
        self.held = (0.0, 1.0);
        self.room.bass = [0.0; 2];
        self.filters = Default::default();
        for d in [&mut self.chorus, &mut self.echo].into_iter().chain(self.room.combs.iter_mut().map(|c| { c.1 = 0.0; &mut c.0 })).chain(&mut self.room.passes) {
            d.buf.fill(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disguises::READY;

    /// A made-up vowel: pulses through three resonances, as in a throat.
    fn vowel(hz: impl Fn(f32) -> f32, secs: f32, formants: [f32; 3]) -> Vec<f32> {
        let c = formants.map(|f| Coefs::new(BandKind::Peak, f, 24.0, 6.0));
        let mut z = [Biquad::default(); 3];
        let mut low = 0.0;
        let mut phase = 0.0;
        (0..(secs * RATE) as usize).map(|i| {
            let step = hz(i as f32 / RATE) / RATE;
            phase = (phase + step) % 1.0;
            low += (saw(phase, step) - low) * 0.08;
            z.iter_mut().zip(&c).fold(low, |v, (b, c)| b.run(c, 0, v)) * 0.05
        }).collect()
    }

    fn wear(fx: &Fx, x: &[f32], block: usize) -> Vec<f32> {
        let mut d = Disguiser::new();
        let mut x = x.to_vec();
        x.chunks_mut(block).for_each(|b| d.process(fx, b));
        x
    }

    fn pitch(x: &[f32]) -> f32 {
        let mut t = Tracker::new();
        x.iter().for_each(|v| t.push(*v));
        assert!(t.voiced, "no pitch, last {}", RATE / t.period);
        // The tracker is only as good as it has to be. Over a tenth of a second
        // the distance between pulses can be told exactly.
        let n = 4800;
        let end = x.len();
        let like = |lag: usize| x[end - n..].iter().zip(&x[end - n - lag..]).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        let near = (t.period * 0.94) as usize..(t.period * 1.06) as usize + 1;
        let i = near.min_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
        let (a, b, c) = (like(i - 1), like(i), like(i + 1));
        RATE / (i as f32 + 0.5 * (a - c) / (a - 2.0 * b + c).max(1e-12))
    }

    fn semitones(a: f32, b: f32) -> f32 {
        12.0 * (a / b).log2()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Where the lowest resonance is, from how loud it is around there.
    fn formant(x: &[f32]) -> f32 {
        // Every harmonic's loudness; the middle of the strongest three.
        let own = pitch(x);
        let loud: Vec<f32> = (3..30).map(|n| {
            let w = TAU * own * n as f32 / RATE;
            let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(r, i), (k, v)| (r + v * (w * k as f32).cos(), i + v * (w * k as f32).sin()));
            re * re + im * im
        }).collect();
        let top = (1..loud.len() - 1).max_by(|a, b| loud[*a].total_cmp(&loud[*b])).unwrap();
        let near = top - 1..top + 2;
        own * near.clone().map(|i| (i + 3) as f32 * loud[i]).sum::<f32>() / near.map(|i| loud[i]).sum::<f32>()
    }

    #[test]
    fn pitch_goes_where_it_is_told_and_the_body_stays() {
        for own in [85.0, 120.0, 210.0, 320.0] {
            let x = vowel(|_| own, 1.5, [700.0, 1400.0, 2600.0]);
            assert!(semitones(pitch(&x), own).abs() < 0.05);
            for up in [-12.0f32, -7.0, -3.0, 4.0, 7.0, 12.0] {
                let want = own * 2f32.powf(up / 12.0);
                if !(63.0..490.0).contains(&want) {
                    continue;
                }
                let y = wear(&Fx { pitch: up, ..Fx::default() }, &x, 480);
                let off = semitones(pitch(&y), want);
                assert!(off.abs() < 0.12, "{own} Hz {up:+}: off by {off:.2} semitones");
                let loud = 20.0 * (rms(&y[24_000..]) / rms(&x[24_000..])).log10();
                assert!(loud.abs() < 4.0, "{own} Hz {up:+}: {loud:.1} dB");
            }
        }
    }

    #[test]
    fn the_body_changes_by_itself() {
        let x = vowel(|_| 75.0, 1.5, [1000.0, 2600.0, 3900.0]);
        let plain = formant(&x[24_000..]);
        for up in [-5.0f32, 4.0] {
            let y = wear(&Fx { body: up, ..Fx::default() }, &x, 480);
            assert!(semitones(pitch(&y), 75.0).abs() < 0.12, "the pitch stays");
            let moved = semitones(formant(&y[24_000..]), plain);
            assert!((moved - up).abs() < 1.2, "asked for {up}, moved by {moved:.1}");
        }
    }

    #[test]
    fn one_note_stays_one_note() {
        let x = vowel(|t| 120.0 + 40.0 * (t * 5.0).sin(), 2.0, [600.0, 1300.0, 2500.0]);
        let y = wear(&Fx { melody: 0.0, note: 110.0, ..Fx::default() }, &x, 480);
        for i in 1..8 {
            let at = i * 11_000;
            assert!(semitones(pitch(&y[at..at + 9_000]), 110.0).abs() < 0.35, "at {i}");
        }
    }

    /// How long after a word starts it comes out, for low and high voices.
    #[test]
    fn it_is_never_late() {
        for own in [70.0, 90.0, 130.0, 220.0] {
            let word = vowel(|_| own, 0.5, [700.0, 1400.0, 2600.0]);
            let mut x = vec![0.0; 24_000];
            x.extend(&word);
            x.extend(vec![0.0; 12_000]);
            for d in READY.iter().filter(|d| d.fx.shifts()) {
                let mut m = Disguiser::new();
                let mut worst = 0.0f32;
                let mut y = x.clone();
                for b in y.chunks_mut(480) {
                    m.process(&Fx { echo: 0.0, room: 0.0, ..d.fx.clone() }, b);
                    worst = worst.max(m.delay_ms());
                }
                assert!(worst <= 38.0, "{}: {worst:.1} ms", d.name);
                // Measured at the end of the word, where nothing can be guessed.
                let end = |x: &[f32]| x.iter().rposition(|v| v.abs() > 0.02).unwrap() as f32 / 48.0;
                let late = end(&y) - end(&x);
                assert!(late < 55.0, "{} at {own} Hz: {late:.1} ms", d.name);
            }
        }
    }

    #[test]
    fn nothing_comes_from_nothing() {
        for d in READY.iter() {
            let y = wear(&d.fx, &vec![0.0; 48_000], 480);
            assert!(rms(&y) < 1e-4, "{} hums by itself: {}", d.name, rms(&y));
        }
    }

    #[test]
    fn all_of_them_are_about_as_loud_as_the_voice() {
        let x = vowel(|t| 120.0 + 15.0 * (t * 4.0).sin(), 2.0, [600.0, 1300.0, 2500.0]);
        for d in READY.iter() {
            let y = wear(&d.fx, &x, 480);
            let loud = 20.0 * (rms(&y[48_000..]) / rms(&x[48_000..])).log10();
            println!("{:<16} {loud:+.1} dB", d.name);
            assert!(y.iter().all(|v| v.is_finite()));
            assert!(loud.abs() < 7.0, "{}: {loud:+.1} dB", d.name);
        }
    }

    #[test]
    fn blocks_of_any_size_sound_the_same() {
        let x = vowel(|t| 130.0 + 20.0 * t, 1.0, [600.0, 1300.0, 2500.0]);
        let fx = &READY[0].fx;
        let (a, b) = (wear(fx, &x, 480), wear(fx, &x, 4800));
        assert!(semitones(pitch(&a), pitch(&b)).abs() < 0.05);
    }

    /// Largest jump between two frames that isn't there in the voice itself.
    fn jump(x: &[f32]) -> f32 {
        x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn changing_voices_never_clicks() {
        let x: Vec<f32> = (0..RATE as usize * 6).map(|i| (i as f32 * 150.0 / RATE * TAU).sin() * 0.4).collect();
        let (deep, high) = (&READY[0], &READY[2]);
        let mut w = Wardrobe::new(4800);
        let mut out = Vec::new();
        for (i, b) in x.chunks(480).enumerate() {
            // On, to another, off, and all of it too quickly.
            let want = match i {
                0..60 => None,
                60..160 => Some(deep),
                160..260 => Some(high),
                260..360 => None,
                _ => [None, Some(deep), Some(high)][i / 3 % 3],
            };
            let mut b: Vec<f32> = b.iter().flat_map(|v| [*v; 2]).collect();
            w.process(want.map(|d| (d.id, &d.fx)), &mut b);
            out.extend(b.chunks_exact(2).map(|f| f[0]));
        }
        assert!(jump(&x) < 0.001);
        assert!(jump(&out) < 0.01, "{}", jump(&out));
        assert!(semitones(pitch(&out[140 * 480..160 * 480]), 150.0 * 2f32.powf(-5.0 / 12.0)).abs() < 0.2);
        assert_eq!(&out[340 * 480..350 * 480], &x[340 * 480..350 * 480], "off means untouched");
    }

    #[test]
    fn a_voice_that_is_edited_does_not_click() {
        let x = vowel(|_| 140.0, 2.0, [600.0, 1300.0, 2500.0]);
        let mut d = Disguiser::new();
        let mut out = Vec::new();
        for (i, b) in x.chunks(480).enumerate() {
            let k = i as f32 / 200.0;
            let mut b = b.to_vec();
            d.process(&Fx { pitch: 1.0 + 6.0 * k, drive: k * 0.3, ring: 0.3 * k, level_db: -6.0 * k, high_cut: 20_000.0 - 15_000.0 * k, ..Fx::default() }, &mut b);
            out.extend(b);
        }
        assert!(jump(&out[4800..]) < jump(&x) * 6.0, "{} of {}", jump(&out[4800..]), jump(&x));
    }
}

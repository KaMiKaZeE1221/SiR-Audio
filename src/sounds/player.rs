//! Plays sounds in the audio thread. It never waits, and never makes or frees
//! memory: sounds arrive ready-made and go back the way they came.
use super::pcm::{Pcm, Spot};
use super::{Play, SoundId};
use crate::params::{ChannelId, MAX_MICS, MIC};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex};

/// Sounds at the same time. With more, the oldest gives way.
pub const MOST_PLAYING: usize = 32;
/// Including those that are on their way out.
const SLOTS: usize = 48;
const ORDERS: usize = 128;
/// Even without a fade, this much takes the click off a cut, in frames.
const EDGE: usize = 144;
/// How quickly everything stops at once.
const QUICK: usize = 1440;
/// Where a loop's end and start overlap.
const SEAM: usize = 480;

/// Where a sound goes, and how loud it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sends {
    pub mic: f32,
    pub me: f32,
    pub stream: f32,
    pub mics: [(ChannelId, f32); MAX_MICS],
}

impl Sends {
    pub const NONE: Self = Self { mic: 0.0, me: 0.0, stream: 0.0, mics: [(MIC, 0.0); MAX_MICS] };
}

pub struct Cue {
    pub id: SoundId,
    pub pcm: Arc<Pcm>,
    /// In frames.
    pub start: usize,
    pub end: usize,
    pub fade_in: usize,
    pub fade_out: usize,
    pub repeat: bool,
    pub how: Play,
    pub to: Sends,
}

pub enum Order {
    Press(Cue),
    Release(SoundId),
    Stop(SoundId),
    StopAll,
    Adjust(SoundId, Sends),
}

struct Mail {
    orders: Vec<Order>,
    /// To be freed by someone who has the time.
    spent: Vec<Arc<Pcm>>,
}

/// Shared between the player and everyone who presses buttons.
pub struct Deck {
    mail: Mutex<Mail>,
    posted: AtomicBool,
    /// What plays: id + 1 in the upper half, how far it is in the lower.
    now: [AtomicU64; SLOTS],
}

impl Default for Deck {
    fn default() -> Self {
        Self {
            mail: Mutex::new(Mail { orders: Vec::with_capacity(ORDERS), spent: Vec::with_capacity(ORDERS) }),
            posted: AtomicBool::new(false),
            now: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

impl Deck {
    pub fn post(&self, order: Order) -> bool {
        let old;
        let sent = {
            let mut m = self.mail.lock().unwrap();
            old = std::mem::replace(&mut m.spent, Vec::with_capacity(ORDERS));
            let room = m.orders.len() < ORDERS;
            if room {
                m.orders.push(order);
            }
            room
        };
        drop(old);
        self.posted.store(true, Release);
        sent
    }

    /// Lets go of what has been played.
    pub fn tidy(&self) {
        let old = std::mem::replace(&mut self.mail.lock().unwrap().spent, Vec::with_capacity(ORDERS));
        drop(old);
    }

    /// Each sound that plays, with how far it is from 0 to 1. The one that is
    /// furthest from its end, if a sound plays more than once.
    pub fn playing(&self) -> Vec<(SoundId, f32)> {
        let mut all: Vec<(SoundId, f32)> = Vec::new();
        for n in &self.now {
            let v = n.load(Relaxed);
            let Some(id) = ((v >> 32) as u32).checked_sub(1) else { continue };
            let at = (v as u32) as f32 / u32::MAX as f32;
            match all.iter_mut().find(|a| a.0 == id) {
                Some(a) => a.1 = a.1.min(at),
                None => all.push((id, at)),
            }
        }
        all
    }

    pub fn busy(&self) -> bool {
        self.now.iter().any(|n| n.load(Relaxed) != 0)
    }
}

struct Playing {
    cue: Cue,
    at: usize,
    /// Frames played, for the fade at the start.
    age: usize,
    /// On its way out: how many frames are left of how many.
    out: Option<(usize, usize)>,
    /// Waits for the file.
    waiting: bool,
    done: bool,
    /// Gains as they are right now.
    now: Sends,
}

impl Playing {
    fn stop(&mut self, frames: usize) {
        let left = self.out.map_or(usize::MAX, |o| o.0);
        if frames < left {
            self.out = Some((frames, frames));
        }
    }

    /// The next frame, or none if there is nothing to hear yet or any more.
    #[inline]
    fn frame(&mut self) -> Option<[f32; 2]> {
        let c = &self.cue;
        let end = c.end.min(c.pcm.frames());
        if self.at >= end && c.repeat && end > c.start {
            self.at = c.start;
        }
        if self.at >= end {
            self.done = true;
            return None;
        }
        let mut f = match c.pcm.at(self.at) {
            Spot::At(f) => f,
            Spot::Wait => {
                self.waiting = true;
                return None;
            }
            Spot::End => {
                self.done = true;
                return None;
            }
        };
        self.waiting = false;
        let left = end - self.at;
        let mut g = 1.0;
        let fade = c.fade_in.max(EDGE);
        if self.age < fade {
            g *= (self.age + 1) as f32 / fade as f32;
        }
        if c.repeat {
            // Slides from the end into what comes before the start, so that the
            // jump back can't be heard. A file that loops by itself is left alone.
            if left <= SEAM && c.start >= SEAM {
                let k = 1.0 - left as f32 / SEAM as f32;
                if let Spot::At(b) = c.pcm.at(c.start - left) {
                    f = [f[0] + (b[0] - f[0]) * k, f[1] + (b[1] - f[1]) * k];
                }
            }
        } else {
            let fade = c.fade_out.max(EDGE);
            if left < fade {
                g *= left as f32 / fade as f32;
            }
        }
        if let Some((left, of)) = &mut self.out {
            if *left == 0 {
                self.done = true;
                return None;
            }
            *left -= 1;
            g *= *left as f32 / *of as f32;
        }
        self.at += 1;
        self.age = self.age.saturating_add(1);
        Some([f[0] * g, f[1] * g])
    }
}

/// Keeps the sum of a voice and sounds below the ceiling, without any delay.
#[derive(Clone, Copy)]
struct Guard(f32);

impl Guard {
    fn process(&mut self, buf: &mut [f32]) {
        const TOP: f32 = 0.98;
        let back = crate::dsp::coef(120.0);
        for f in buf.chunks_exact_mut(2) {
            let peak = f[0].abs().max(f[1].abs());
            self.0 += (1.0 - self.0) * back;
            if peak * self.0 > TOP {
                self.0 = TOP / peak;
            }
            f[0] *= self.0;
            f[1] *= self.0;
        }
        if self.0 > 0.9995 {
            self.0 = 1.0;
        }
    }
}

/// One mic, as far as sounds go.
struct Lane {
    id: ChannelId,
    /// How far its voice is turned down for a sound.
    duck: f32,
    guard: Guard,
    sum: Vec<f32>,
    used: bool,
}

pub struct Player {
    deck: Arc<Deck>,
    playing: Vec<Playing>,
    /// Waits for its turn to be freed elsewhere.
    spent: Vec<Arc<Pcm>>,
    work: Vec<f32>,
    /// SiR Mic and the added ones.
    lanes: Vec<Lane>,
}

impl Drop for Player {
    fn drop(&mut self) {
        // Nothing plays without us.
        self.deck.now.iter().for_each(|n| n.store(0, Relaxed));
    }
}

fn add(now: &mut f32, target: f32, from: &[f32], to: &mut [f32]) {
    let step = (target - *now) / (from.len() / 2).max(1) as f32;
    for (s, d) in from.chunks_exact(2).zip(to.chunks_exact_mut(2)) {
        *now += step;
        d[0] += s[0] * *now;
        d[1] += s[1] * *now;
    }
    *now = target;
}

impl Player {
    pub fn new(deck: Arc<Deck>, block: usize) -> Self {
        // Presses from before there was anything to play them are old news.
        let old: Vec<_> = deck.mail.lock().unwrap().orders.drain(..).collect();
        drop(old);
        let lane = || Lane { id: MIC, duck: 1.0, guard: Guard(1.0), sum: Vec::with_capacity(block * 2), used: false };
        Self { deck, playing: Vec::with_capacity(SLOTS), spent: Vec::with_capacity(SLOTS * 2), work: Vec::with_capacity(block * 2), lanes: (0..MAX_MICS + 1).map(|_| lane()).collect() }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Press(cue) => {
                let mut start = true;
                for p in self.playing.iter_mut().filter(|p| p.cue.id == cue.id && p.out.is_none() && !p.done) {
                    match cue.how {
                        Play::Once | Play::Hold => start = false,
                        Play::Restart => p.stop(EDGE * 2),
                        Play::Toggle => {
                            p.stop(p.cue.fade_out.max(EDGE * 4));
                            start = false;
                        }
                        Play::Overlap => {}
                    }
                }
                if !start || cue.end <= cue.start {
                    self.spent.push(cue.pcm);
                    return;
                }
                if self.playing.iter().filter(|p| p.out.is_none()).count() >= MOST_PLAYING {
                    if let Some(p) = self.playing.iter_mut().find(|p| p.out.is_none()) {
                        p.stop(EDGE * 2);
                    }
                }
                if self.playing.len() >= SLOTS {
                    self.spent.push(cue.pcm);
                    return;
                }
                self.playing.push(Playing { at: cue.start, age: 0, out: None, waiting: true, done: false, now: cue.to, cue });
            }
            Order::Release(id) => self.each(id, |p| if p.cue.how == Play::Hold { p.stop(p.cue.fade_out.max(EDGE * 4)) }),
            Order::Stop(id) => self.each(id, |p| p.stop(QUICK)),
            Order::StopAll => self.playing.iter_mut().for_each(|p| p.stop(QUICK)),
            Order::Adjust(id, to) => self.each(id, |p| p.cue.to = to),
        }
    }

    fn each(&mut self, id: SoundId, f: impl Fn(&mut Playing)) {
        self.playing.iter_mut().filter(|p| p.cue.id == id).for_each(f);
    }

    fn collect(&mut self) {
        if !self.deck.posted.load(Acquire) && self.spent.is_empty() {
            return;
        }
        let deck = self.deck.clone();
        let Ok(mut m) = deck.mail.try_lock() else { return };
        deck.posted.store(false, Release);
        while self.spent.len() + 1 < self.spent.capacity() && !m.orders.is_empty() {
            let o = m.orders.remove(0);
            self.take(o);
        }
        while m.spent.len() < m.spent.capacity() {
            let Some(p) = self.spent.pop() else { break };
            m.spent.push(p);
        }
    }

    /// How far SiR Mic's voice is turned down, for the stream mix.
    pub fn duck(&self) -> f32 {
        self.lanes[0].duck
    }

    /// Whether there is anything to do at all.
    pub fn idle(&mut self) -> bool {
        self.collect();
        self.playing.is_empty() && self.lanes.iter().all(|l| l.duck == 1.0 && l.guard.0 == 1.0)
    }

    /// Plays one block. `mics` are what apps hear from SiR Mic and the added
    /// ones. `duck` is what a voice is turned down to
    /// while a sound plays into the same mic.
    pub fn process<'a>(&mut self, duck: f32, monitor: &mut [f32], stream: &mut [f32], mics: impl Iterator<Item = (ChannelId, &'a mut [f32])>) {
        let frames = monitor.len() / 2;
        let lanes = &mut self.lanes;
        for l in lanes.iter_mut() {
            l.used = false;
        }
        for p in &mut self.playing {
            self.work.clear();
            while self.work.len() < frames * 2 {
                match p.frame() {
                    Some(f) => self.work.extend(f),
                    None => break,
                }
            }
            if self.work.is_empty() {
                continue;
            }
            self.work.resize(frames * 2, 0.0);
            let to = p.cue.to;
            add(&mut p.now.me, to.me, &self.work, monitor);
            add(&mut p.now.stream, to.stream, &self.work, stream);
            let sides = std::iter::once((MIC, to.mic, &mut p.now.mic)).chain(to.mics.iter().zip(&mut p.now.mics).filter(|m| m.0 .0 != MIC).map(|(t, n)| (t.0, t.1, &mut n.1)));
            for (i, (id, gain, now)) in sides.enumerate() {
                if gain == 0.0 && *now == 0.0 {
                    continue;
                }
                let free = if i == 0 { Some(0) } else { lanes.iter().skip(1).position(|l| l.id == id).or_else(|| lanes.iter().skip(1).position(|l| !l.used && l.duck == 1.0)).map(|i| i + 1) };
                let Some(l) = free.map(|i| &mut lanes[i]) else { continue };
                if !l.used {
                    (l.id, l.used) = (id, true);
                    l.sum.clear();
                    l.sum.resize(frames * 2, 0.0);
                }
                add(now, gain, &self.work, &mut l.sum);
            }
        }
        // Worked out anew from what plays, every time: however a sound ends, the
        // voice comes back.
        let (down, up) = (crate::dsp::coef(25.0), crate::dsp::coef(160.0));
        for (id, buf) in mics {
            let Some(l) = lanes.iter_mut().find(|l| l.id == id) else { continue };
            let want = if l.used { duck } else { 1.0 };
            if want != 1.0 || l.duck != 1.0 {
                for f in buf.chunks_exact_mut(2) {
                    l.duck += (want - l.duck) * if want < l.duck { down } else { up };
                    f[0] *= l.duck;
                    f[1] *= l.duck;
                }
                if want == 1.0 && l.duck > 0.999 {
                    l.duck = 1.0;
                }
            }
            if l.used {
                buf.iter_mut().zip(&l.sum).for_each(|(d, s)| *d += s);
            }
            if l.used || l.guard.0 != 1.0 {
                l.guard.process(buf);
            }
        }
        // A mic that was removed meanwhile.
        lanes.iter_mut().skip(1).filter(|l| !l.used).for_each(|l| if l.duck == 1.0 && l.guard.0 == 1.0 { l.id = MIC - 1 });
        let mut i = 0;
        while i < self.playing.len() {
            let p = &mut self.playing[i];
            if p.done || (p.waiting && (p.out.is_some() || p.cue.pcm.failed())) {
                let p = self.playing.remove(i);
                self.spent.push(p.cue.pcm);
            } else {
                i += 1;
            }
        }
        for (i, slot) in self.deck.now.iter().enumerate() {
            let v = self.playing.get(i).filter(|p| p.out.is_none()).map_or(0, |p| {
                let (c, end) = (&p.cue, p.cue.end.min(p.cue.pcm.frames()));
                let part = (p.at - c.start) as f64 / end.saturating_sub(c.start).max(1) as f64;
                (c.id as u64 + 1) << 32 | (part.min(1.0) * u32::MAX as f64) as u64
            });
            if slot.load(Relaxed) != v {
                slot.store(v, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 480;

    fn sound(frames: usize) -> Arc<Pcm> {
        Arc::new(Pcm::of(&vec![[0.5; 2]; frames]))
    }

    fn cue(id: SoundId, pcm: &Arc<Pcm>, how: Play) -> Cue {
        let to = Sends { mic: 1.0, me: 0.5, ..Sends::NONE };
        Cue { id, pcm: pcm.clone(), start: 0, end: pcm.frames(), fade_in: 0, fade_out: 0, repeat: false, how, to }
    }

    struct Rig {
        deck: Arc<Deck>,
        p: Player,
        mic: Vec<f32>,
        me: Vec<f32>,
    }

    impl Rig {
        fn new() -> Self {
            let deck = Arc::new(Deck::default());
            Self { p: Player::new(deck.clone(), N), deck, mic: Vec::new(), me: Vec::new() }
        }

        /// Runs with a constant voice. Returns the last level of (mic, me).
        fn run(&mut self, blocks: usize, voice: f32, duck: f32) -> (f32, f32) {
            let mut last = (voice, 0.0);
            for _ in 0..blocks {
                let (mut mic, mut me, mut stream) = (vec![voice; N * 2], vec![0.0; N * 2], vec![0.0; N * 2]);
                if !self.p.idle() {
                    self.p.process(duck, &mut me, &mut stream, [(MIC, &mut mic[..])].into_iter());
                }
                last = (mic[N * 2 - 1], me[N * 2 - 1]);
                self.mic.extend(&mic);
                self.me.extend(&me);
            }
            last
        }

        fn press(&mut self, id: SoundId, pcm: &Arc<Pcm>, how: Play) {
            assert!(self.deck.post(Order::Press(cue(id, pcm, how))));
        }

        fn count(&self) -> usize {
            self.p.playing.iter().filter(|p| p.out.is_none()).count()
        }

        /// Largest step from one frame to the next.
        fn jump(&self) -> f32 {
            self.mic.windows(2).step_by(2).zip(self.mic.windows(2).step_by(2).skip(1)).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max)
        }
    }

    #[test]
    fn each_mode_does_what_it_says() {
        let s = sound(48_000);
        for (how, second) in [(Play::Once, 1), (Play::Restart, 1), (Play::Toggle, 0), (Play::Hold, 1), (Play::Overlap, 2)] {
            let mut r = Rig::new();
            r.press(7, &s, how);
            let (mic, me) = r.run(20, 0.0, 1.0);
            assert!((mic - 0.5).abs() < 1e-3 && (me - 0.25).abs() < 1e-3, "{how:?}: {mic} {me}");
            assert_eq!(r.deck.playing().len(), 1);
            let at = r.deck.playing()[0].1;
            r.press(7, &s, how);
            r.run(10, 0.0, 1.0);
            assert_eq!(r.count(), second, "{how:?}");
            if how == Play::Restart {
                assert!(r.deck.playing()[0].1 < at);
            }
            // Letting go only matters for a sound that is held.
            assert!(r.deck.post(Order::Release(7)));
            r.run(10, 0.0, 1.0);
            assert_eq!(r.count(), if how == Play::Hold { 0 } else { second }, "{how:?}");
            r.run(120, 0.0, 1.0);
            assert_eq!(r.count(), 0);
            assert!(!r.deck.busy());
            assert!(r.jump() < 0.02, "{how:?} clicks: {}", r.jump());
            assert_eq!(r.run(1, 0.0, 1.0), (0.0, 0.0));
        }
    }

    #[test]
    fn the_voice_comes_back_whatever_ends_a_sound() {
        let s = sound(24_000);
        for end in 0..5 {
            let mut r = Rig::new();
            r.press(1, &s, Play::Once);
            let (mic, _) = r.run(30, 0.1, 0.25);
            assert!((mic - 0.525).abs() < 0.002, "turned down: {mic}");
            match end {
                0 => {}
                1 => assert!(r.deck.post(Order::StopAll)),
                2 => assert!(r.deck.post(Order::Stop(1))),
                // Taken out of the mic while it plays.
                3 => assert!(r.deck.post(Order::Adjust(1, Sends::NONE))),
                _ => {
                    let broken = Arc::new(Pcm::new(48_000));
                    assert!(broken.read(std::path::Path::new("no such file")).is_err());
                    r.press(2, &broken, Play::Once);
                }
            }
            assert_eq!(r.run(300, 0.1, 0.25).0, 0.1, "ending {end}");
            assert!(r.p.idle());
        }
    }

    #[test]
    fn many_sounds_stay_below_the_ceiling() {
        let s = sound(96_000);
        let mut r = Rig::new();
        for i in 0..100 {
            r.press(i, &s, Play::Overlap);
            r.run(1, 0.5, 1.0);
        }
        assert_eq!(r.count(), MOST_PLAYING);
        assert!(r.mic.iter().all(|v| v.abs() <= 0.981));
        assert!(r.deck.post(Order::StopAll));
        r.run(200, 0.5, 1.0);
        assert!(r.p.idle());
        // All of them were handed back.
        r.deck.tidy();
        assert_eq!(Arc::strong_count(&s), 1);
    }

    #[test]
    fn a_loop_goes_on_without_a_click_until_it_is_stopped() {
        let wave: Vec<[f32; 2]> = (0..48_000).map(|i| [(i as f32 * 0.02).sin() * 0.5; 2]).collect();
        let pcm = Arc::new(Pcm::of(&wave));
        let mut r = Rig::new();
        let c = Cue { start: 5_000, end: 9_111, repeat: true, ..cue(1, &pcm, Play::Toggle) };
        assert!(r.deck.post(Order::Press(c)));
        r.run(300, 0.0, 1.0);
        assert_eq!(r.count(), 1);
        assert!(r.jump() < 0.02, "{}", r.jump());
    }

    #[test]
    fn a_sound_waits_for_its_file() {
        let slow = Arc::new(Pcm::new(48_000));
        let mut r = Rig::new();
        r.press(1, &slow, Play::Once);
        assert_eq!(r.run(50, 0.2, 0.5).0, 0.2, "nothing is turned down for a sound that isn't there");
        assert_eq!(r.count(), 1);
        assert!(r.deck.post(Order::StopAll));
        r.run(5, 0.2, 0.5);
        assert_eq!(r.count(), 0);
    }
}

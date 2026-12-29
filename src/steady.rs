//! The decisions that must not waver: which channel an app belongs to, what
//! Windows' default devices should be, and when to try something again. No
//! Windows calls in here, so all of it can be tested.
use crate::config::{Config, DefaultDevices};
use crate::cards::{Key, Wanted};
use crate::params::{ChannelId, CHAT};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

const SECOND: Duration = Duration::from_secs(1);

// ---- which channel an app belongs to ----

/// The one device of ours that all of an app's sound goes into right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub channel: ChannelId,
    /// It may be there because Windows or the mixer sent it, not by choice.
    pub sent: bool,
}

struct Home {
    channel: Option<ChannelId>,
    /// What the settings alone say, to notice when they change.
    usual: Option<ChannelId>,
    /// Heard on another channel, and since when.
    away: Option<(ChannelId, Instant)>,
    seen: Instant,
}

/// Gives every app one channel and keeps it there.
#[derive(Default)]
pub struct Homes(HashMap<String, Home>);

impl Homes {
    /// Sound that is only open but not playing says nothing about where an app
    /// belongs: Steam, for one, keeps a silent session on every device.
    pub fn settle(&mut self, c: &Config, exe: &str, heard: Option<Heard>, now: Instant) -> Option<ChannelId> {
        let exe = exe.to_lowercase();
        let usual = c.channel_for(&exe);
        let ruled = c.rules.get(&exe).is_some_and(|r| r.is_none() || *r == usual);
        let first = !self.0.contains_key(&exe);
        let home = self.0.entry(exe).or_insert(Home { channel: usual, usual, away: None, seen: now });
        home.seen = now;
        if home.usual != usual || ruled {
            (home.channel, home.usual, home.away) = (usual, usual, None);
            return usual;
        }
        let Some(h) = heard.filter(|h| Some(h.channel) != home.channel && c.params.channel(h.channel).is_some()) else {
            home.away = None;
            return home.channel;
        };
        if first && !h.sent {
            home.channel = Some(h.channel);
            return home.channel;
        }
        // Chosen in the app or in Windows. If it could be our own doing, only
        // once it is clear that the app can't be moved.
        let since = match home.away {
            Some((id, t)) if id == h.channel => t,
            _ => home.away.insert((h.channel, now)).1,
        };
        if now - since >= if h.sent { 10 * SECOND } else { 2 * SECOND } {
            (home.channel, home.away) = (Some(h.channel), None);
        }
        home.channel
    }

    /// Forgets apps that have been closed for a while.
    pub fn tidy(&mut self, now: Instant) {
        self.0.retain(|_, h| now - h.seen < 60 * SECOND);
    }
}

// ---- moving apps ----

struct Move {
    target: String,
    /// Windows accepted it.
    done: bool,
    tries: u32,
    last: Option<Instant>,
    wrong_since: Option<Instant>,
    right_since: Option<Instant>,
    /// Everywhere this process was sent before.
    earlier: BTreeSet<String>,
}

/// When to send a process to another device. Waits longer after every try.
#[derive(Default)]
pub struct Moves(HashMap<u32, Move>);

impl Moves {
    /// `wrong` if it is heard somewhere it shouldn't be. True: send it now.
    pub fn due(&mut self, pid: u32, target: &str, wrong: bool, now: Instant) -> bool {
        let m = self.0.entry(pid).or_insert_with(|| Move {
            target: target.into(), done: false, tries: 0, last: None, wrong_since: None, right_since: None, earlier: BTreeSet::new(),
        });
        if m.target != target {
            let old = std::mem::replace(&mut m.target, target.into());
            m.earlier.insert(old);
            (m.done, m.tries, m.last, m.wrong_since) = (false, 0, None, None);
        }
        if wrong {
            m.right_since = None;
            m.wrong_since.get_or_insert(now);
        } else {
            m.wrong_since = None;
            if now - *m.right_since.get_or_insert(now) > 30 * SECOND && m.done {
                m.tries = 0;
            }
        }
        if m.done && !wrong {
            return false;
        }
        let wait = if m.tries == 0 {
            Duration::ZERO
        } else if !m.done && m.tries < 5 {
            // Windows says no for a moment to a device that is only just there.
            Duration::from_millis(150 << m.tries)
        } else { SECOND * (1 << m.tries.min(6)).min(60) };
        if m.last.is_some_and(|t| now - t < wait) {
            return false;
        }
        (m.last, m.tries) = (Some(now), m.tries + 1);
        true
    }

    pub fn result(&mut self, pid: u32, accepted: bool) {
        if let Some(m) = self.0.get_mut(&pid) {
            m.done = accepted;
        }
    }

    /// We sent it there ourselves at some point.
    pub fn sent_to(&self, pid: u32, device: &str) -> bool {
        self.0.get(&pid).is_some_and(|m| (m.target == device && m.tries > 0) || m.earlier.contains(device))
    }

    pub fn knows(&self, pid: u32) -> bool {
        self.0.contains_key(&pid)
    }

    /// Won't go where it should.
    pub fn stuck(&self, pid: u32, now: Instant) -> bool {
        self.0.get(&pid).and_then(|m| m.wrong_since).is_some_and(|t| now - t > 4 * SECOND)
    }

    pub fn keep(&mut self, alive: impl Fn(u32) -> bool) {
        self.0.retain(|pid, _| alive(*pid));
    }
}

// ---- Windows' default devices ----

/// Holds Windows' default devices on ours while the mixer runs. A default that
/// the user changes in Windows is left alone from then on.
#[derive(Default)]
pub struct DefaultKeeper {
    want: DefaultDevices,
    held: [bool; 4],
    left: [bool; 4],
    tries: [(u32, Option<Instant>); 4],
    /// When it was last waited for.
    waited: [Option<Instant>; 4],
}

pub struct Devices<'a> {
    pub now: &'a DefaultDevices,
    /// Which of `now` are ours.
    pub ours: [bool; 4],
    /// The one wanted here is on its way. Until then nothing is touched, and
    /// what Windows falls back to is nobody's choice.
    pub coming: [bool; 4],
    /// Devices came or went a moment ago, so a change may be Windows' doing.
    pub settling: bool,
    /// Ours that the user made the default with a button in the app.
    pub chosen: &'a BTreeSet<String>,
    /// What to go back to instead of the spare output, which nobody hears.
    pub spare: Option<&'a str>,
    pub output: Option<&'a str>,
}

impl DefaultKeeper {
    /// Updates `before`, the defaults to go back to, and returns what to set.
    pub fn step(&mut self, before: &mut DefaultDevices, want: &DefaultDevices, d: &Devices, time: Instant) -> Vec<(usize, String)> {
        let mut set = Vec::new();
        for i in 0..4 {
            if d.coming[i] {
                self.waited[i] = Some(time);
                continue;
            }
            // If it never came, what Windows did meanwhile is put right.
            let settling = d.settling || self.waited[i].is_some_and(|t| time - t < 10 * SECOND);
            let now = &d.now[i];
            if self.want[i] != want[i] {
                self.want[i] = want[i].clone();
                (self.held[i], self.left[i], self.tries[i]) = (self.held[i] && want[i].is_some(), false, (0, None));
            }
            let real = if now.is_some() && now.as_deref() == d.spare && i < 2 && d.output.is_some() { d.output.map(String::from) } else { now.clone() };
            let Some(target) = &want[i] else {
                if !d.ours[i] {
                    before[i] = now.clone();
                } else if let (true, Some(b), Some(n)) = (settling, &before[i], now) {
                    // Windows likes to switch to what was just plugged in.
                    if !d.chosen.contains(n) && self.may_try(i, time) {
                        set.push((i, b.clone()));
                    }
                }
                continue;
            };
            if now.as_ref() == Some(target) {
                self.held[i] = true;
                self.left[i] = false;
                continue;
            }
            if self.left[i] {
                if !d.ours[i] {
                    before[i] = real;
                }
                continue;
            }
            if self.held[i] && !settling && now.is_some() && (self.tries[i].0 == 0 || self.tries[i].0 > 3) {
                self.left[i] = true;
                if !d.ours[i] {
                    before[i] = real;
                }
                continue;
            }
            // Windows falling back while ours is away is no choice of the user's.
            if !self.held[i] && !d.ours[i] && now.is_some() {
                before[i] = real;
            }
            if self.may_try(i, time) {
                set.push((i, target.clone()));
            }
        }
        if !d.settling {
            for i in 0..4 {
                if self.held[i] && d.now[i] == self.want[i] {
                    self.tries[i] = (0, None);
                }
            }
        }
        set
    }

    /// At most a few tries in a row, further and further apart.
    fn may_try(&mut self, i: usize, time: Instant) -> bool {
        let (n, last) = &mut self.tries[i];
        if last.is_some_and(|t| time - t < SECOND * (1 << (*n).min(6))) {
            return false;
        }
        (*n, *last) = (*n + 1, Some(time));
        true
    }

    /// Something else was made the default in Windows.
    pub fn given_up(&self) -> bool {
        self.left[0] || self.left[2]
    }

    pub fn retake(&mut self) {
        (self.left, self.held, self.tries) = Default::default();
    }

    /// A device came or went. Windows likes to jump to a new one, and that is
    /// put right at once, however many came just before it.
    pub fn news(&mut self) {
        self.tries = Default::default();
    }
}

/// Which of ours should be the default for sound, calls, recording and recording
/// calls, and which of those are still on their way. `main` is where new apps go;
/// `there` are those Windows has ready. Each is taken as soon as it is there,
/// without waiting for the others.
pub fn roles(main: Option<ChannelId>, mic: bool, there: &BTreeMap<Key, String>, on_its_way: impl Fn(Key) -> bool) -> (DefaultDevices, [bool; 4]) {
    let (mut want, mut coming) = (DefaultDevices::default(), [false; 4]);
    let mut take = |i: usize, key: Key| {
        (want[i], coming[i]) = (there.get(&key).cloned(), on_its_way(key));
        want[i].is_some() || coming[i]
    };
    if let Some(main) = main {
        take(0, Key::Channel(main));
        if !take(1, Key::Channel(CHAT)) {
            take(1, Key::Channel(main));
        }
    }
    if mic {
        take(2, Key::Mic);
        take(3, Key::Mic);
    }
    (want, coming)
}

/// Those that Windows' defaults wait for go first.
pub fn in_order(mut cards: Vec<Wanted>, main: Option<ChannelId>) -> Vec<Wanted> {
    let first = [main.map(Key::Channel), Some(Key::Channel(CHAT)), Some(Key::Mic)];
    cards.sort_by_key(|w| first.iter().position(|k| *k == Some(w.0)).unwrap_or(first.len()));
    cards
}

/// What the defaults should be once ours are gone: what they were, or else the
/// output and mic the mixer used, or else anything real that is there.
/// `outputs` and `inputs` are the real devices connected now.
pub fn give_back(before: &DefaultDevices, now: &DefaultDevices, ours: [bool; 4], output: Option<&str>, mic: Option<&str>, outputs: &[String], inputs: &[String]) -> Vec<(usize, String)> {
    (0..4).filter(|i| ours[*i] && now[*i].is_some()).filter_map(|i| {
        let (used, there) = if i < 2 { (output, outputs) } else { (mic, inputs) };
        let here = |id: &&str| there.iter().any(|t| t == id);
        let id = before[i].as_deref().filter(here).or(used.filter(here)).or(there.first().map(String::as_str))?;
        Some((i, id.to_string()))
    }).collect()
}

// ---- trying again ----

/// Keeps the mixer from switching itself on and off.
#[derive(Default)]
pub struct Backoff {
    started: Option<Instant>,
    fails: u32,
    not_before: Option<Instant>,
}

impl Backoff {
    pub fn may_start(&self, now: Instant) -> bool {
        self.not_before.is_none_or(|t| now >= t)
    }

    pub fn started(&mut self, now: Instant) {
        self.started = Some(now);
    }

    /// It couldn't start, or had to stop by itself. Returns how long to wait.
    pub fn failed(&mut self, now: Instant) -> Duration {
        if self.started.take().is_some_and(|t| now - t > 60 * SECOND) {
            self.fails = 0;
        }
        self.fails += 1;
        let wait = SECOND * (1 << self.fails.min(6)).min(60);
        self.not_before = Some(now + wait);
        wait
    }

    /// The user changed something: no reason to wait.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Whether a device is there, believed only once it has lasted.
#[derive(Default)]
pub struct Presence {
    id: Option<String>,
    here: bool,
    changing: Option<Instant>,
    /// It was there before.
    seen: bool,
}

impl Presence {
    pub fn update(&mut self, id: Option<&str>, here: bool, now: Instant) -> bool {
        if self.id.as_deref() != id {
            // A device that was just chosen: take the first answer.
            *self = Self { id: id.map(Into::into), here, changing: None, seen: here };
        } else if here == self.here {
            self.changing = None;
        } else if here && !self.seen {
            // Right after signing in, devices are still turning up.
            (self.here, self.seen, self.changing) = (true, true, None);
        } else if now - *self.changing.get_or_insert(now) >= 3 * SECOND {
            (self.here, self.changing) = (here, None);
        }
        self.here
    }
}

/// Channels by the device that stands for them.
pub type CardIds = BTreeMap<ChannelId, String>;

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that only look random, so that a failure can be repeated.
    struct Dice(u32);

    impl Dice {
        fn roll(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.0 >> 8) as f32 / 16_777_216.0
        }
    }

    /// Hundreds of starts against a made-up Windows: devices turn up in any
    /// order, late or never, Windows jumps to new ones by itself, and the app
    /// may be closed at any moment.
    #[test]
    fn every_start_takes_the_defaults_and_every_end_gives_them_back() {
        let keys = [Key::Channel(GAME), Key::Channel(CHAT), Key::Channel(MEDIA), Key::Channel(AUX), Key::Mic];
        let id = |k: Key| format!("sir {k:?}");
        let (outputs, inputs) = (["phones".to_string(), "spare".into()], ["mic".to_string()]);
        let (none, t) = (BTreeSet::new(), Instant::now());
        for seed in 0..2000 {
            let mut dice = Dice(seed * 7919 + 1);
            let slowest = [0.5, 5.0, 25.0][seed as usize % 3];
            // When each is there, if ever, and whether the driver refused it.
            let when: BTreeMap<Key, (f32, bool)> = keys.iter().map(|k| {
                let r = dice.roll();
                (*k, (if r > 0.93 { f32::MAX } else { 0.5 + dice.roll() * slowest }, r > 0.96))
            }).collect();
            let end = if dice.roll() < 0.3 { dice.roll() * 8.0 } else { 60.0 };
            let real = ids(["phones", "phones", "mic", "mic"]);
            let (mut now, mut before, mut k) = (real.clone(), real.clone(), DefaultKeeper::default());
            let (mut there, mut changed, mut jumped) = (BTreeMap::new(), 0.0, 0.0);
            let mut s = 0.0;
            while s < end {
                for (key, _) in when.iter().filter(|w| w.1 .0 <= s) {
                    if there.insert(*key, id(*key)).is_none() {
                        changed = s;
                        k.news();
                        for i in if *key == Key::Mic { 2..4 } else { 0..2 } {
                            if dice.roll() < 0.4 {
                                now[i] = Some(id(*key));
                                jumped = s;
                            }
                        }
                    }
                }
                let on_its_way = |key: Key| s < 20.0 && keys.contains(&key) && !there.contains_key(&key) && !when[&key].1;
                let (want, coming) = roles(Some(GAME), true, &there, on_its_way);
                let d = Devices { coming, ..look(&now, s - changed < 15.0, &none) };
                for (i, to) in k.step(&mut before, &want, &d, at(t, s)) {
                    assert!(to == "phones" || to == "mic" || there.values().any(|x| *x == to), "start {seed}: {to} isn't there");
                    // Now and then Windows says no; after two of those it takes 6 s.
                    if dice.roll() > 0.1 {
                        now[i] = Some(to);
                    }
                }
                assert_eq!(before, real, "start {seed}: a device of ours, or a passing one, was noted as the old default");
                // Taken within a moment of being there, whatever the others do.
                if s > 2.0 {
                    if let Some(w) = when.get(&Key::Channel(GAME)).filter(|w| s - w.0 > 7.0 && s - jumped > 7.0) {
                        assert_eq!(now[0], Some(id(Key::Channel(GAME))), "start {seed}: at {s} s, there since {} s", w.0);
                    }
                }
                s += 0.06;
            }
            if end > 59.0 {
                let is = |k: Key| there.contains_key(&k);
                let sound = if is(keys[0]) { id(keys[0]) } else { "phones".into() };
                let calls = if is(keys[1]) { id(keys[1]) } else { sound.clone() };
                let mic = if is(Key::Mic) { id(Key::Mic) } else { "mic".into() };
                assert_eq!(now, ids([&sound, &calls, &mic, &mic]), "start {seed}");
            }
            let ours = now.each_ref().map(|d| d.as_ref().is_some_and(|d| d.starts_with("sir")));
            for (i, to) in give_back(&before, &now, ours, Some("phones"), Some("mic"), &outputs, &inputs) {
                now[i] = Some(to);
            }
            assert_eq!(now, real, "start {seed}: not given back after {end} s");
        }
    }

    #[test]
    fn a_default_waits_only_for_its_own_device() {
        let there = BTreeMap::from([(Key::Channel(GAME), "game".to_string())]);
        let (want, coming) = roles(Some(GAME), true, &there, |k| k != Key::Channel(GAME));
        assert_eq!((want[0].as_deref(), coming), (Some("game"), [false, true, true, true]));
        // Without a Chat channel, calls go where everything goes.
        let (want, coming) = roles(Some(GAME), false, &there, |_| false);
        assert_eq!((want[1].as_deref(), want[2].clone(), coming), (Some("game"), None, [false; 4]));
        assert_eq!(roles(None, false, &there, |_| true), Default::default());
        let cards = Config::default().wanted_cards();
        let order: Vec<Key> = in_order(cards.clone(), Some(MEDIA)).iter().map(|w| w.0).collect();
        assert_eq!(order[..3], [Key::Channel(MEDIA), Key::Channel(CHAT), Key::Mic]);
        assert_eq!(order.len(), cards.len());
    }

    #[test]
    fn a_refusal_right_after_the_start_is_soon_tried_again() {
        let (t, mut m) = (Instant::now(), Moves::default());
        let tries: Vec<i32> = (0..100).filter(|i| m.due(7, "chat", false, at(t, *i as f32 * 0.06)) && { m.result(7, false); true }).collect();
        assert!(tries.len() >= 4 && tries[1] <= 6, "{tries:?}");
        assert!((0..20_000).filter(|i| m.due(7, "chat", false, at(t, 6.0 + *i as f32 * 0.06))).count() < 30);
    }

    #[test]
    fn a_device_that_turns_up_after_signing_in_is_used_at_once() {
        let (t, mut p) = (Instant::now(), Presence::default());
        assert!(!p.update(Some("out"), false, t) && !p.update(Some("out"), false, at(t, 9.0)));
        assert!(p.update(Some("out"), true, at(t, 9.1)));
        assert!(p.update(Some("out"), false, at(t, 9.2)), "gone for a moment");
        assert!(!p.update(Some("out"), false, at(t, 12.5)) && !p.update(Some("out"), true, at(t, 12.6)));
    }

    use crate::params::{AUX, GAME, MEDIA};

    fn at(t: Instant, s: f32) -> Instant {
        t + Duration::from_secs_f32(s)
    }

    fn on(channel: ChannelId) -> Option<Heard> {
        Some(Heard { channel, sent: false })
    }

    fn ids(d: [&str; 4]) -> DefaultDevices {
        d.map(|d| Some(d.to_string()))
    }

    #[test]
    fn steam_stays_put_however_its_sessions_come_and_go() {
        let (c, t, mut h) = (Config::default(), Instant::now(), Homes::default());
        for i in 0..3000 {
            // Silent sessions everywhere are not even reported. Now and then a
            // blip on some other channel, as when it opens a video.
            let heard = if i % 25 == 0 { on([GAME, CHAT, MEDIA, AUX][(i / 25) % 4]) } else { None };
            let first = i == 0;
            let home = h.settle(&c, "steam.exe", if first { None } else { heard }, at(t, i as f32 * 0.2));
            assert_eq!(home, Some(GAME), "after {i} looks");
        }
    }

    #[test]
    fn a_saved_choice_always_wins() {
        let (mut c, t, mut h) = (Config::default(), Instant::now(), Homes::default());
        c.rules.insert("steam.exe".into(), Some(AUX));
        for i in 0..200 {
            assert_eq!(h.settle(&c, "Steam.exe", on(CHAT), at(t, i as f32)), Some(AUX));
        }
        c.rules.insert("steam.exe".into(), None);
        assert_eq!(h.settle(&c, "steam.exe", on(CHAT), at(t, 300.0)), None);
        // Dropping it on a channel works at once.
        c.rules.insert("steam.exe".into(), Some(MEDIA));
        assert_eq!(h.settle(&c, "steam.exe", on(CHAT), at(t, 300.2)), Some(MEDIA));
    }

    #[test]
    fn an_output_chosen_in_the_app_or_in_windows_is_followed() {
        let (c, t, mut h) = (Config::default(), Instant::now(), Homes::default());
        assert_eq!(h.settle(&c, "vlc.exe", on(AUX), t), Some(AUX), "it was already there");
        let mut h = Homes::default();
        assert_eq!(h.settle(&c, "vlc.exe", None, t), Some(MEDIA));
        assert_eq!(h.settle(&c, "vlc.exe", on(AUX), at(t, 1.0)), Some(MEDIA));
        assert_eq!(h.settle(&c, "vlc.exe", on(AUX), at(t, 3.1)), Some(AUX));
        assert_eq!(h.settle(&c, "vlc.exe", None, at(t, 9.0)), Some(AUX), "and stays when it goes quiet");
        // On the default device before we could move it: not a choice.
        let sent = Some(Heard { channel: GAME, sent: true });
        assert_eq!(h.settle(&c, "discord.exe", sent, t), Some(CHAT));
        assert_eq!(h.settle(&c, "discord.exe", sent, at(t, 5.0)), Some(CHAT));
        // Won't budge, so show where it really is.
        assert_eq!(h.settle(&c, "discord.exe", sent, at(t, 10.5)), Some(GAME));
    }

    #[test]
    fn a_removed_channel_or_a_new_catch_all_moves_its_apps() {
        let (mut c, t, mut h) = (Config::default(), Instant::now(), Homes::default());
        assert_eq!(h.settle(&c, "a.exe", None, t), Some(GAME));
        c.catch_all = Some(AUX);
        assert_eq!(h.settle(&c, "a.exe", on(GAME), at(t, 0.2)), Some(AUX));
        c.remove_channel(AUX);
        assert_eq!(h.settle(&c, "a.exe", None, at(t, 0.4)), Some(GAME));
    }

    #[test]
    fn moving_an_app_is_retried_less_and_less() {
        let (t, mut m) = (Instant::now(), Moves::default());
        let mut tries = Vec::new();
        for i in 0..1000 {
            if m.due(7, "chat", true, at(t, i as f32 * 0.2)) {
                tries.push(i / 5);
                m.result(7, true);
            }
        }
        assert_eq!(tries, [0, 2, 6, 14, 30, 62, 122, 182]);
        assert!(m.stuck(7, at(t, 200.0)));
        assert!(!m.due(7, "chat", false, at(t, 201.0)));
        assert!(!m.stuck(7, at(t, 201.0)));
        assert!(m.sent_to(7, "chat") && !m.sent_to(7, "game"));
        assert!(m.due(7, "game", false, at(t, 202.0)), "a new place is tried at once");
        assert!(m.sent_to(7, "chat"));
    }

    fn look<'a>(now: &'a DefaultDevices, settling: bool, chosen: &'a BTreeSet<String>) -> Devices<'a> {
        let ours = now.each_ref().map(|d| d.as_ref().is_some_and(|d| d.starts_with("sir")));
        Devices { now, ours, coming: [false; 4], settling, chosen, spare: Some("spare"), output: Some("phones") }
    }

    #[test]
    fn the_defaults_are_taken_once_and_the_user_can_take_them_back() {
        let (t, none) = (Instant::now(), BTreeSet::new());
        let want = ids(["sir game", "sir chat", "sir mic", "sir mic"]);
        let mut k = DefaultKeeper::default();
        let mut before: DefaultDevices = Default::default();
        let real = ids(["spare", "phones", "mic", "mic"]);
        let set = k.step(&mut before, &want, &look(&real, true, &none), t);
        assert_eq!(set.len(), 4);
        assert_eq!(before, ids(["phones", "phones", "mic", "mic"]), "never back to the unheard spare output");
        assert!(k.step(&mut before, &want, &look(&want, false, &none), at(t, 1.0)).is_empty());
        // New headphones: Windows switches to them, we switch back.
        let jumped = ids(["new", "sir chat", "sir mic", "sir mic"]);
        assert_eq!(k.step(&mut before, &want, &look(&jumped, true, &none), at(t, 60.0)), [(0, "sir game".into())]);
        assert_eq!(before[0].as_deref(), Some("phones"));
        assert!(k.step(&mut before, &want, &look(&want, true, &none), at(t, 61.0)).is_empty());
        assert!(k.step(&mut before, &want, &look(&want, false, &none), at(t, 90.0)).is_empty());
        // Nothing was plugged in: the user did it, and that stands.
        for s in 0..200 {
            assert!(k.step(&mut before, &want, &look(&jumped, s == 150, &none), at(t, 100.0 + s as f32)).is_empty());
        }
        assert!(k.given_up());
        assert_eq!(before[0].as_deref(), Some("new"));
        k.retake();
        assert_eq!(k.step(&mut before, &want, &look(&jumped, false, &none), at(t, 400.0)).len(), 1);
    }

    #[test]
    fn a_fight_over_the_default_dies_down() {
        let (t, none) = (Instant::now(), BTreeSet::new());
        let want = [Some("sir game".to_string()), None, None, None];
        let (mut k, mut before) = (DefaultKeeper::default(), DefaultDevices::default());
        let now = [Some("other".to_string()), None, None, None];
        let n: usize = (0..1500).map(|i| k.step(&mut before, &want, &look(&now, true, &none), at(t, i as f32 * 0.2)).len()).sum();
        assert!(n <= 10, "{n} tries in five minutes");
    }

    #[test]
    fn with_the_switch_off_windows_keeps_its_own_defaults() {
        let (t, chosen) = (Instant::now(), BTreeSet::from(["sir game".to_string()]));
        let (mut k, want) = (DefaultKeeper::default(), DefaultDevices::default());
        let real = ids(["phones", "phones", "mic", "mic"]);
        let mut before = DefaultDevices::default();
        assert!(k.step(&mut before, &want, &look(&real, true, &chosen), t).is_empty());
        // Windows took a new card by itself for calls; the user took one for sound.
        let now = ids(["sir game", "sir chat", "mic", "mic"]);
        assert_eq!(k.step(&mut before, &want, &look(&now, true, &chosen), at(t, 1.0)), [(1, "phones".into())]);
        assert_eq!(before, real);
        assert!(k.step(&mut before, &want, &look(&now, false, &chosen), at(t, 60.0)).is_empty());
    }

    #[test]
    fn after_the_mixer_no_default_is_ever_ours() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let now = ids(["sir game", "sir chat", "sir mic", "mic"]);
        let ours = [true, true, true, false];
        let before = ids(["phones", "gone", "mic", "mic"]);
        let back = give_back(&before, &now, ours, Some("speakers"), Some("mic"), &list(&["x", "phones", "speakers"]), &list(&["mic"]));
        assert_eq!(back, [(0, "phones".into()), (1, "speakers".into()), (2, "mic".into())]);
        // After a crash even the mixer's own output may be missing.
        let back = give_back(&before, &now, ours, Some("speakers"), None, &list(&["x"]), &[]);
        assert_eq!(back, [(0, "x".into()), (1, "x".into())]);
        // A second start after a crash must not note ours as what to go back to.
        let (mut k, mut kept, none) = (DefaultKeeper::default(), before.clone(), BTreeSet::new());
        k.step(&mut kept, &now, &look(&now, true, &none), Instant::now());
        assert_eq!(kept[..3], before[..3]);
    }

    #[test]
    fn a_missing_output_never_makes_the_mixer_flap() {
        let t = Instant::now();
        let (mut b, mut p) = (Backoff::default(), Presence::default());
        let (mut live, mut starts) = (false, 0);
        // 0.3.1 started, noticed that the output was gone, stopped and started
        // again. Here it is switched off for ten minutes, flickering at first.
        for i in 0..3000 {
            let (now, s) = (at(t, i as f32 * 0.2), i as f32 * 0.2);
            let here = p.update(Some("out"), !(5.0..600.0).contains(&s) || (s < 20.0 && i % 7 == 0), now);
            if live && !here {
                live = false;
                b.failed(now);
            }
            if !live && here && b.may_start(now) {
                live = true;
                starts += 1;
                b.started(now);
            }
        }
        assert!(starts <= 2, "{starts} starts");
        // One that breaks right after every start.
        let (mut b, mut starts) = (Backoff::default(), 0);
        for i in 0..3000 {
            let now = at(t, i as f32 * 0.2);
            if b.may_start(now) {
                starts += 1;
                b.started(now);
                b.failed(now);
            }
        }
        assert!(starts <= 15, "{starts} starts in ten minutes");
        b.reset();
        assert!(b.may_start(t));
    }
}

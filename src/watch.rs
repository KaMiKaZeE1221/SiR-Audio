//! Notices when one of our sound devices is gone from Windows although it
//! should be there, and says when to plug it in again. No Windows calls in
//! here, so all of it can be tested.
use crate::cards::{Key, Wanted};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How Windows sees one of our devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    There,
    /// Turned off in Windows' own sound settings. That was somebody's choice.
    TurnedOff,
    Gone,
    /// Not plugged in by us yet, or just being plugged in.
    Busy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// Plug it in again. With how often that was tried before.
    Lost(Key, u32),
    TurnedOff(Key),
    /// And how long it was away.
    Back(Key, Duration),
}

struct Guard {
    card: Wanted,
    /// Windows had it, as it is now.
    met: bool,
    since: Instant,
    gone: Option<Instant>,
    off: bool,
    tries: u32,
    last_try: Option<Instant>,
}

/// A device that was there is missed soon. A new one gets the time that Windows
/// takes for it, and more after every try: whatever makes a device disappear over
/// and over isn't helped by plugging it in all the time.
fn patience(met: bool, tries: u32) -> Duration {
    Duration::from_secs(match (met, tries) {
        (true, 0) => 3,
        (_, 0 | 1) => 30,
        (_, 2) => 60,
        (_, 3) => 300,
        _ => 900,
    })
}

/// After this long without trouble, earlier trouble is forgotten.
const CALM: Duration = Duration::from_secs(600);

/// With when one last came for the first time: they are all plugged in together,
/// but Windows sets them up one after another.
#[derive(Default)]
pub struct Watch(BTreeMap<Key, Guard>, Option<Instant>);

impl Watch {
    pub fn round(&mut self, wanted: &[Wanted], look: impl Fn(Key) -> Seen, now: Instant) -> Vec<News> {
        self.0.retain(|key, _| wanted.iter().any(|w| w.0 == *key));
        let mut news = Vec::new();
        for card in wanted {
            let key = card.0;
            let new = |tries| Guard { card: card.clone(), met: false, since: now, gone: None, off: false, tries, last_try: None };
            let g = self.0.entry(key).or_insert_with(|| new(0));
            // Under another name or with another quality Windows gets a new one.
            if g.card != *card {
                *g = new(g.tries);
            }
            match look(key) {
                Seen::Busy => {}
                Seen::There => {
                    if let Some(t) = g.gone.take().filter(|_| g.last_try.is_some()) {
                        news.push(News::Back(key, now - t));
                    }
                    if !g.met {
                        (g.met, g.since) = (true, now);
                        self.1 = Some(now);
                    }
                    g.off = false;
                    g.last_try = None;
                    if now - g.since > CALM {
                        g.tries = 0;
                    }
                }
                Seen::TurnedOff => {
                    (g.gone, g.last_try) = (None, None);
                    if !std::mem::replace(&mut g.off, true) {
                        news.push(News::TurnedOff(key));
                    }
                }
                Seen::Gone => {
                    g.off = false;
                    let gone = *g.gone.get_or_insert(now);
                    let since = match g.last_try {
                        Some(t) => t,
                        None if g.met => gone,
                        None => self.1.map_or(gone, |t| t.max(gone)),
                    };
                    if now - since >= patience(g.met, g.tries) {
                        news.push(News::Lost(key, g.tries));
                        (g.tries, g.last_try, g.met) = (g.tries + 1, Some(now), false);
                    }
                }
            }
        }
        news
    }

    /// It is missing, and on its way back.
    pub fn lost(&self, key: Key) -> bool {
        self.0.get(&key).is_some_and(|g| g.last_try.is_some())
    }

    /// Like `lost`, or about to be, as long as there is hope that it's quick.
    pub fn soon_back(&self, key: Key) -> bool {
        self.0.get(&key).is_some_and(|g| g.gone.is_some() && (g.met || g.last_try.is_some()) && g.tries < 3)
    }

    pub fn off(&self, key: Key) -> bool {
        self.0.get(&key).is_some_and(|g| g.off)
    }
}

/// While our devices are coming, Windows' sound service is left alone. It sets
/// them up one after another, and when it was asked things meanwhile, both often
/// stood still for 4 seconds, again and again. So everything about new devices is
/// done in one go, once all are there or no more seem to come.
#[derive(Default)]
pub struct Hush {
    seen: (usize, usize, usize),
    /// When that last changed, and when this wait began.
    news: Option<(Instant, Instant)>,
}

impl Hush {
    /// The last one may still be being set up.
    const SETTLED: Duration = Duration::from_millis(300);
    const NO_MORE: Duration = Duration::from_millis(1500);
    const MOST: Duration = Duration::from_secs(10);

    /// How many are plugged in, how many Windows has, and how many there should
    /// be. True as long as it is better to be quiet.
    pub fn keep(&mut self, on: usize, there: usize, wanted: usize, now: Instant) -> bool {
        let quiet = |news: Option<(Instant, Instant)>, there, wanted| news.is_some_and(|(last, first)| now - last < if there >= wanted { Self::SETTLED } else { Self::NO_MORE } && now - first < Self::MOST);
        if self.seen != (on, there, wanted) {
            let first = self.news.filter(|_| quiet(self.news, self.seen.1, self.seen.2)).map_or(now, |n| n.1);
            (self.seen, self.news) = ((on, there, wanted), Some((now, first)));
        }
        quiet(self.news, there, wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::Format;

    const MIC: Key = Key::Mic;
    const SECOND: Duration = Duration::from_secs(1);

    fn card(name: &str) -> Vec<Wanted> {
        vec![(MIC, name.into(), Format::default()), (Key::Stream, "SiR Stream".into(), Format::default())]
    }

    /// Looks ten times a second, as the app does. `seen` says how the mic is at
    /// that second; the other one is always there.
    fn play(w: &mut Watch, cards: &[Wanted], from: Instant, seconds: std::ops::Range<u32>, seen: impl Fn(f32) -> Seen) -> Vec<(u32, News)> {
        (seconds.start * 10..seconds.end * 10).flat_map(|i| {
            let news = w.round(cards, |k| if k == MIC { seen(i as f32 / 10.0) } else { Seen::There }, from + Duration::from_millis(100) * i);
            news.into_iter().map(move |n| (i / 10, n)).collect::<Vec<_>>()
        }).collect()
    }

    #[test]
    fn a_device_that_vanishes_comes_back_once() {
        let (mut w, c, t) = (Watch::default(), card("SiR Mic"), Instant::now());
        assert!(play(&mut w, &c, t, 0..20, |s| if s < 9.0 { Seen::Gone } else { Seen::There }).is_empty(), "Windows takes its time with a new one");
        let news = play(&mut w, &c, t, 20..60, |s| if s < 30.0 || s > 35.0 { Seen::There } else { Seen::Gone });
        assert_eq!(news.len(), 2, "{news:?}");
        assert_eq!(news[0], (33, News::Lost(MIC, 0)));
        assert!(matches!(news[1], (35, News::Back(MIC, d)) if d.as_secs() == 5), "{news:?}");
        assert!(!w.lost(MIC) && !w.soon_back(MIC));
    }

    /// Many new ones at once: the last has to wait for its turn in Windows.
    #[test]
    fn a_long_queue_is_no_loss() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let cards: Vec<Wanted> = (0..12).map(|i| (Key::Channel(i), format!("SiR {i}"), Format::default())).collect();
        // One every 10 s, except for the last, which never comes.
        let at = |k: Key, s: u32| if (0..11).any(|i| k == Key::Channel(i) && s >= 10 * (i as u32 + 1)) { Seen::There } else { Seen::Gone };
        let news: Vec<(u32, News)> = (0..200).flat_map(|s| w.round(&cards, |k| at(k, s), t + SECOND * s).into_iter().map(move |n| (s, n)).collect::<Vec<_>>()).collect();
        assert_eq!(news, [(140, News::Lost(Key::Channel(11), 0)), (170, News::Lost(Key::Channel(11), 1))]);
    }

    /// When it is quiet, in ms, if `there` says how many of 8 are there by then.
    fn hush(until: u64, there: impl Fn(u64) -> usize) -> Vec<(u64, bool)> {
        let (mut h, t) = (Hush::default(), Instant::now());
        let all: Vec<(u64, bool)> = (0..until / 10).map(|i| (i * 10, h.keep(8, there(i * 10), 8, t + Duration::from_millis(i * 10)))).collect();
        all.iter().enumerate().filter(|(i, a)| *i == 0 || all[i - 1].1 != a.1).map(|(_, a)| *a).collect()
    }

    #[test]
    fn windows_is_left_alone_until_all_are_there() {
        // As in a quick start: the first after 1 s, then one every 80 ms.
        assert_eq!(hush(20_000, |ms| (ms.saturating_sub(920) / 80).min(8) as usize), [(0, true), (1560 + 300, false)]);
        // Two never come.
        assert_eq!(hush(20_000, |ms| (ms / 100).min(6) as usize), [(0, true), (600 + 1500, false)]);
        // None does.
        assert_eq!(hush(20_000, |_| 0), [(0, true), (1500, false)]);
        // Slowly, but steadily: not for ever.
        assert_eq!(hush(11_000, |ms| (ms / 1400) as usize)[..2], [(0, true), (10_000, false)]);
        // One is added later, and it is quiet again for that.
        assert_eq!(hush(20_000, |ms| if ms < 9000 { 7 } else { 8 }), [(0, true), (1500, false), (9000, true), (9300, false)]);
    }

    #[test]
    fn a_blink_is_nothing() {
        let (mut w, c, t) = (Watch::default(), card("SiR Mic"), Instant::now());
        assert!(play(&mut w, &c, t, 0..300, |s| if s % 10.0 < 2.0 { Seen::Gone } else { Seen::There }).is_empty());
    }

    #[test]
    fn what_never_comes_back_is_tried_less_and_less() {
        let (mut w, c, t) = (Watch::default(), card("SiR Mic"), Instant::now());
        let news = play(&mut w, &c, t, 0..3600, |s| if s < 10.0 { Seen::There } else { Seen::Gone });
        let times: Vec<u32> = news.iter().map(|n| n.0).collect();
        assert_eq!(times, [13, 43, 103, 403, 1303, 2203, 3103]);
        assert!(w.lost(MIC) && !w.soon_back(MIC));
        // Also if each try helps for a little while.
        let mut w = Watch::default();
        let news = play(&mut w, &c, t, 0..3600, |s| if s % 20.0 < 10.0 { Seen::There } else { Seen::Gone });
        let lost = news.iter().filter(|n| matches!(n.1, News::Lost(..))).count();
        assert!(lost < 150, "{lost}");
    }

    #[test]
    fn a_choice_in_windows_is_respected() {
        let (mut w, c, t) = (Watch::default(), card("SiR Mic"), Instant::now());
        let news = play(&mut w, &c, t, 0..600, |s| if s < 10.0 { Seen::There } else { Seen::TurnedOff });
        assert_eq!(news, [(10, News::TurnedOff(MIC))]);
        assert!(w.off(MIC) && !w.soon_back(MIC));
        assert!(play(&mut w, &c, t, 600..700, |_| Seen::There).is_empty());
        assert!(!w.off(MIC));
    }

    #[test]
    fn a_new_name_or_a_switch_is_no_loss() {
        let (mut w, c, t) = (Watch::default(), card("SiR Mic"), Instant::now());
        play(&mut w, &c, t, 0..10, |_| Seen::There);
        assert!(play(&mut w, &card("SiR Voice"), t, 10..40, |s| if s < 12.0 { Seen::Busy } else if s < 25.0 { Seen::Gone } else { Seen::There }).is_empty());
        // Not wanted any more, then wanted again.
        assert!(play(&mut w, &c[1..], t, 40..60, |_| Seen::Gone).is_empty());
        assert!(play(&mut w, &c, t, 60..100, |s| if s < 75.0 { Seen::Gone } else { Seen::There }).is_empty());
    }
}

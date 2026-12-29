//! Every setting a paired device can see and change, besides faders and the
//! equalizer's bands. One table does it all: it draws the page, and nothing that
//! isn't in it, or is out of its range, gets through.
use crate::config::Config;
use crate::log::Level;
use crate::looks::*;
use crate::params::*;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Percent,
    Decibels,
    /// Whole decibels.
    Loudness,
    Milliseconds,
    Seconds,
}

pub enum Kind {
    Switch,
    Slide(f32, f32, Unit),
    /// Value, name and what it means.
    Pick(Vec<(Value, &'static str, &'static str)>),
}

pub struct Item<T: 'static> {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// Only of use while that switch is on, or off with a `!` in front.
    pub when: &'static str,
    pub kind: Kind,
    get: fn(&T) -> Value,
    set: fn(&mut T, &Value) -> Option<()>,
}

impl<T> Item<T> {
    /// False if that isn't one of the possible values. Numbers are brought into
    /// their range.
    pub fn put(&self, to: &mut T, v: &Value) -> bool {
        let ok = match &self.kind {
            Kind::Switch => v.is_boolean(),
            Kind::Slide(..) => v.as_f64().is_some_and(f64::is_finite),
            Kind::Pick(list) => list.iter().any(|o| o.0 == *v),
        };
        ok && (self.set)(to, v).is_some()
    }
}

/// What belongs together, as on the pages of the app. A `key` that ends in `.on`
/// and comes first is the switch in the card's heading.
pub struct Card<T: 'static> {
    pub id: &'static str,
    pub glyph: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub items: Vec<Item<T>>,
}

macro_rules! switch {
    ($key:literal, $label:literal, $hint:literal, $when:literal, $($p:ident).+) => {
        Item { key: $key, label: $label, hint: $hint, when: $when, kind: Kind::Switch, get: |s| s.$($p).+.into(), set: |s, v| { s.$($p).+ = v.as_bool()?; Some(()) } }
    };
}

macro_rules! slide {
    ($key:literal, $label:literal, $hint:literal, $when:literal, $range:expr, $unit:ident, $($p:ident).+) => {
        Item {
            key: $key, label: $label, hint: $hint, when: $when, kind: Kind::Slide(*$range.start(), *$range.end(), Unit::$unit),
            get: |s| super::protocol::round(s.$($p).+).into(),
            set: |s, v| { s.$($p).+ = (v.as_f64()? as f32).clamp(*$range.start(), *$range.end()); Some(()) },
        }
    };
}

macro_rules! pick {
    ($key:literal, $label:literal, $list:expr, $($p:ident).+) => {
        Item { key: $key, label: $label, hint: "", when: "", kind: Kind::Pick($list), get: |s| json!(s.$($p).+), set: |s, v| { s.$($p).+ = serde_json::from_value(v.clone()).ok()?; Some(()) } }
    };
}

fn card<T>(id: &'static str, glyph: &'static str, title: &'static str, hint: &'static str, items: Vec<Item<T>>) -> Card<T> {
    Card { id, glyph, title, hint, items }
}

/// The same for channels and the mic, which keep them in the same places.
macro_rules! shared {
    (eq) => {
        card("eq", "eq", "Equalizer", "Drag the dots. Tap one to set it precisely.", vec![
            switch!("eq.on", "Equalizer", "", "", eq.on),
            switch!("eq.room", "Make room", "", "", eq.room),
            slide!("eq.bass", "Bass", "", "", range::QUICK, Decibels, eq.bass),
            slide!("eq.voice", "Voice", "", "", range::QUICK, Decibels, eq.voice),
            slide!("eq.treble", "Treble", "", "", range::QUICK, Decibels, eq.treble),
        ])
    };
    (smart) => {
        card("smart", "smart", "Smart volume", "Brings quiet and loud moments closer together.", vec![
            switch!("smart.on", "Smart volume", "", "", smart.on),
            pick!("smart.mode", "", vec![(json!(0), "Quiet", ""), (json!(1), "Balanced", ""), (json!(2), "Loud", "")], smart.mode),
        ])
    };
    (compressor) => {
        card("compressor", "compressor", "Compressor", "Evens out shouting and whispering.", vec![
            switch!("compressor.on", "Compressor", "", "", compressor.on),
            slide!("compressor.amount", "Strength", "", "", range::PART, Percent, compressor.amount),
        ])
    };
    (gate) => {
        card("gate", "gate", "Noise gate", "Goes silent below a certain loudness. Also shuts out quieter voices in the room, which the AI keeps.", vec![
            switch!("gate.on", "Noise gate", "", "", gate.on),
            switch!("gate.auto", "Find the level by itself", "", "", gate.auto),
            slide!("gate.threshold", "Opens at", "", "!gate.auto", range::OPENS_AT, Loudness, gate.threshold_db),
            slide!("gate.attack", "Attack", "", "", range::ATTACK, Milliseconds, gate.attack_ms),
            slide!("gate.hold", "Hold", "", "", range::HOLD, Milliseconds, gate.hold_ms),
            slide!("gate.release", "Release", "", "", range::RELEASE, Milliseconds, gate.release_ms),
        ])
    };
}

pub static STRIP: LazyLock<Vec<Card<Strip>>> = LazyLock::new(|| {
    vec![
        shared!(eq),
        card("volume", "sound", "Volume", "Boost adds loudness; a limiter keeps it from clipping.", vec![slide!("boost", "Boost", "", "", range::BOOST, Decibels, boost_db)]),
        card("spatial", "spatial", "Spatial audio", "Surround sound for headphones.", vec![
            switch!("spatial.on", "Spatial audio", "", "", spatial.on),
            slide!("spatial.immersion", "Immersion", "", "", range::PART, Percent, spatial.immersion),
            slide!("spatial.distance", "Distance", "", "", range::PART, Percent, spatial.distance),
        ]),
        shared!(smart),
        shared!(compressor),
        card("denoise", "denoise", "AI noise cancellation", "Cleans up other people's mics. Not for music.", vec![
            switch!("denoise.on", "AI noise cancellation", "", "", denoise.on),
            slide!("denoise.amount", "Strength", "", "", range::PART, Percent, denoise.amount),
        ]),
        shared!(gate),
    ]
});

pub static VOICE: LazyLock<Vec<Card<Mic>>> = LazyLock::new(|| {
    vec![
        shared!(eq),
        card("denoise", "denoise", "AI noise cancellation", "Keeps your voice and removes everything else. It can't tell your voice from others, so for people talking in the room, add the noise gate.", vec![
            switch!("denoise.on", "AI noise cancellation", "", "", denoise.on),
            pick!("denoise.engine", "", vec![
                (json!(Engine::Strong), "Strong engine", "Removes key clicks too. Uses more processor, and your voice arrives 20 ms later than with Light. If there is a loud hum, your voice gets quieter; try Light then."),
                (json!(Engine::Light), "Light engine", "Uses the least processor and is the quickest, but lets key clicks through."),
            ], denoise.engine),
            switch!("denoise.cleanup", "Extra cleanup", "A second pass for what's left of fans and hiss. Your voice can sound a little thinner.", "", denoise.cleanup),
            switch!("denoise.smooth", "Keep my voice smooth", "Fills the short gaps that loud key presses and knocks would tear into your voice. Keys can be faintly heard under a word, but not between words. Your voice arrives 5 ms later.", "", denoise.smooth),
            slide!("denoise.amount", "Strength", "", "", range::PART, Percent, denoise.amount),
            slide!("denoise.voice", "Voice detection", "Closes the mic while nobody speaks. Higher is stricter; too high cuts off quiet words.", "", range::PART, Percent, denoise.voice),
            slide!("denoise.hold", "Stay open for", "", "denoise.voice", range::STAY_OPEN, Milliseconds, denoise.hold_ms),
        ]),
        card("input", "mic", "Input", "The microphone you speak into.", vec![slide!("gain", "Gain", "", "", range::GAIN, Decibels, gain_db)]),
        card("send", "send", "Send to apps", "Only needed without SiR Mic: a virtual cable that apps use as their microphone.", vec![]),
        card("reduction", "background", "Noise reduction", "Older and simpler than AI noise cancellation. Rarely needed next to it.", vec![
            switch!("background", "Fans and hum", "", "", background.on),
            slide!("background.amount", "Strength", "", "background", range::PART, Percent, background.amount),
            switch!("impact", "Keyboard and mouse clicks", "", "", impact.on),
            slide!("impact.amount", "Strength", "", "impact", range::PART, Percent, impact.amount),
        ]),
        shared!(gate),
        shared!(compressor),
        shared!(smart),
        card("sidetone", "sidetone", "Hear yourself", "Plays your voice in your headphones.", vec![
            switch!("sidetone.on", "Hear yourself", "", "", sidetone.on),
            slide!("sidetone.amount", "Volume", "", "", range::PART, Percent, sidetone.amount),
        ]),
    ]
});

macro_rules! choices {
    ($of:ident) => {
        $of::ALL.iter().map(|v| (json!(v), v.label(), "")).collect()
    };
}

pub static APP: LazyLock<Vec<Card<Config>>> = LazyLock::new(|| {
    vec![
        card("stream", "stream", "Stream mix", "Gives your stream its own volume for every channel.", vec![switch!("stream.on", "Stream mix", "", "", params.streamer_mode)]),
        card("defaults", "card", "Windows defaults", "The channel for new apps becomes the default output, Chat the one for calls, and SiR Mic the default microphone. When the mixer stops, Windows gets your own devices back.", vec![
            switch!("defaults", "Make them the Windows defaults while the mixer is on", "", "", cards.take_defaults),
        ]),
        card("theme", "looks", "Theme", "Channel colours stay yours; where needed they get a little darker or lighter so you can see them.", vec![pick!("theme", "", choices!(Theme), looks.theme)]),
        card("style", "style", "Style", "Corners, spacing and panels.", vec![pick!("style", "", choices!(Style), looks.style)]),
        card("icons", "icons", "Icons", "", vec![pick!("icons", "", choices!(IconSet), looks.icons)]),
        card("bars", "bars", "Level bars", "Next to every fader. They show how loud something is right now.", vec![pick!("bars", "", choices!(Bars), looks.bars)]),
        card("graph", "eq", "Equalizer", "The graph on the page of a channel or the mic.", vec![pick!("graph", "", choices!(EqLook), looks.eq)]),
        card("popup", "sound", "Show the volume on screen", "A small display appears for a moment when you use a shortcut. It never takes the focus away from your game, but some full-screen games hide it.", vec![
            switch!("popup.on", "Show the volume on screen", "", "", show_volume),
            slide!("popup.seconds", "Stays for", "", "", range::STAYS, Seconds, popup.seconds),
        ]),
        card("sounds", "sound", "Volume of all sounds", "How loud they are for others and for you.", vec![
            slide!("sounds.others", "Others", "", "", range::PART, Percent, sounds.others),
            slide!("sounds.me", "You", "", "", range::PART, Percent, sounds.me),
            switch!("sounds.even", "Make all sounds equally loud", "", "", sounds.even),
            switch!("sounds.muted", "Play while muted", "Others hear sounds even while your mic is muted. Your voice stays muted.", "", sounds.through_mute),
        ]),
        card("duck", "background", "Lower my voice", "Turns your voice down while a sound plays, and back up right after. It never touches your mic's own volume.", vec![
            switch!("duck.on", "Lower my voice", "", "", sounds.duck),
            slide!("duck.by", "By", "", "", crate::sounds::DUCK, Loudness, sounds.duck_db),
        ]),
        card("start", "power", "Starting and closing", "", vec![
            switch!("tray.close", "Keep running in the tray when closed", "", "", close_to_tray),
            switch!("tray.minimize", "Minimize to the tray", "", "", minimize_to_tray),
            switch!("tray.start", "Start minimized", "", "", start_minimized),
        ]),
        card("updates", "update", "Updates", "Looks at this app's releases on GitHub shortly after it starts and once a day. Nothing is downloaded or installed without you. GitHub sees an ordinary web request, nothing about your setup.", vec![
            switch!("updates", "Look for new versions", "", "", check_updates),
        ]),
        card("log", "text", "Log", "Notes for finding out what went wrong. They stay on this PC, never contain sound or what you type, and old ones are deleted.", vec![pick!("log", "", vec![
            (json!(Level::Off), "Off", "Nothing is written down, except the reason if the app crashes."),
            (json!(Level::Normal), "Normal", "Starting and stopping, changes of devices and channels, and errors with their reason."),
            (json!(Level::Advanced), "Advanced", "Also every app, every attempt to move one, and timing. Choose this to track down a problem."),
        ], logging)]),
    ]
});

/// All values by key.
pub fn values<T>(cards: &[Card<T>], of: &T) -> Map<String, Value> {
    cards.iter().flat_map(|c| &c.items).map(|i| (i.key.to_string(), (i.get)(of))).collect()
}

/// Changes one setting. False if there is no such thing.
pub fn set<T>(cards: &[Card<T>], to: &mut T, key: &str, v: &Value) -> bool {
    cards.iter().flat_map(|c| &c.items).find(|i| i.key == key).is_some_and(|i| i.put(to, v))
}

/// Brings everything into its range, whoever wrote it.
pub fn in_range<T: Default>(cards: &[Card<T>], of: &mut T) {
    let usual = T::default();
    for i in cards.iter().flat_map(|c| &c.items) {
        let v = (i.get)(of);
        let good = match &i.kind {
            Kind::Switch => true,
            Kind::Slide(a, b, _) => v.as_f64().is_some_and(|v| (*a as f64 - 1e-3..=*b as f64 + 1e-3).contains(&v)),
            Kind::Pick(list) => list.iter().any(|o| o.0 == v),
        };
        if !good && !i.put(of, &v) {
            (i.set)(of, &(i.get)(&usual));
        }
    }
}

/// Puts one card back to the standard. Whether it is switched on stays as it is.
pub fn reset<T: Default>(cards: &[Card<T>], to: &mut T, id: &str) -> bool {
    let Some(c) = cards.iter().find(|c| c.id == id) else { return false };
    let usual = T::default();
    c.items.iter().filter(|i| !i.key.ends_with(".on")).all(|i| (i.set)(to, &(i.get)(&usual)).is_some())
}

/// For the page: what there is, and what is standard.
pub fn describe<T: Default>(cards: &[Card<T>]) -> Value {
    let usual = T::default();
    let list: Vec<_> = cards.iter().map(|c| {
        let items: Vec<_> = c.items.iter().map(|i| {
            let mut v = json!({ "key": i.key, "label": i.label, "hint": i.hint, "when": i.when, "usual": (i.get)(&usual) });
            match &i.kind {
                Kind::Switch => v["kind"] = "switch".into(),
                Kind::Slide(a, b, unit) => {
                    v["kind"] = "slide".into();
                    (v["min"], v["max"], v["unit"]) = (json!(a), json!(b), format!("{unit:?}").into());
                }
                Kind::Pick(list) => {
                    v["kind"] = "pick".into();
                    v["list"] = list.iter().map(|o| json!({ "id": o.0, "label": o.1, "hint": o.2 })).collect();
                }
            }
            v
        }).collect();
        json!({ "id": c.id, "glyph": c.glyph, "title": c.title, "hint": c.hint, "items": items })
    }).collect();
    list.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn check<T: Default + Clone + PartialEq>(cards: &[Card<T>], source: &str) {
        let mut seen = HashSet::new();
        for c in cards {
            for text in [c.title, c.hint] {
                assert!(text.is_empty() || matches!(c.id, "eq" | "stream" | "defaults") || source.contains(text), "not in the app: {text}");
            }
            for i in &c.items {
                assert!(seen.insert(i.key), "{} twice", i.key);
                let word = |t: &str| t.is_empty() || c.id == "stream" || source.contains(&t.replace('"', "\\\""));
                assert!(word(i.label) && word(i.hint), "not in the app: {} {}", i.label, i.hint);
                let mut t = T::default();
                let values: Vec<Value> = match &i.kind {
                    Kind::Switch => vec![true.into(), false.into()],
                    Kind::Slide(a, b, _) => vec![json!(a), json!(b)],
                    Kind::Pick(l) => {
                        assert!(l.iter().all(|o| word(o.2)), "{}", i.key);
                        l.iter().map(|o| o.0.clone()).collect()
                    }
                };
                for v in values {
                    assert!(i.put(&mut t, &v));
                    let now = (i.get)(&t);
                    assert!(now == v || now.as_f64().zip(v.as_f64()).is_some_and(|(a, b)| (a - b).abs() < 1e-3), "{} {v} {now}", i.key);
                }
                // Nothing of another kind, and nothing outside the range.
                for v in [json!(null), json!("x"), json!([1]), json!({})] {
                    assert!(!i.put(&mut t, &v), "{} took {v}", i.key);
                }
                match &i.kind {
                    Kind::Switch => assert!(!i.put(&mut t, &json!(1))),
                    Kind::Pick(_) => assert!(!i.put(&mut t, &json!(99))),
                    Kind::Slide(a, b, _) => {
                        assert!(i.put(&mut t, &json!(1e30)) && ((i.get)(&t).as_f64().unwrap() - *b as f64).abs() < 1e-3);
                        assert!(i.put(&mut t, &json!(-1e30)) && ((i.get)(&t).as_f64().unwrap() - *a as f64).abs() < 1e-3);
                    }
                }
                let mut one = T::default();
                let _ = i.when;
                assert!(!set(cards, &mut one, "no.such", &json!(true)) && one == T::default());
            }
            // From anything back to the standard.
            let mut t = T::default();
            for i in &c.items {
                if let Kind::Slide(a, _, _) = i.kind {
                    i.put(&mut t, &json!(a));
                }
            }
            assert!(reset(cards, &mut t, c.id) && t == T::default(), "{}", c.id);
        }
        for i in cards.iter().flat_map(|c| &c.items) {
            assert!(i.when.is_empty() || seen.contains(i.when.trim_start_matches('!')), "{}", i.when);
        }
    }

    /// The page says the same as the app, and takes the same values.
    #[test]
    fn the_page_offers_what_the_app_does() {
        let app = concat!(include_str!("../ui/channel.rs"), include_str!("../ui/settings.rs"), include_str!("../ui/looks.rs"), include_str!("../ui/eq_view.rs"), include_str!("../ui/sounds.rs"));
        check(&STRIP, app);
        check(&VOICE, app);
        check(&APP, app);
    }
}

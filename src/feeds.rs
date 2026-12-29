//! Where the sources of added mics come from, and who would hear themselves.
//! No devices in here, so all of it can be tested.
use crate::config::DeviceRef;
use crate::dsp::noise::MicCleaner;
use crate::dsp::ring::{Reader, Writer};
use crate::params::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    /// A microphone, by its Windows id.
    Device(String),
    /// The output that belongs to this added mic.
    Own(ChannelId),
}

/// What happens to the sound on its way from a place to a mic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Clean {
    /// Nothing.
    No,
    /// The noise cancellation that SiR Mic has going for the same microphone.
    WithSir,
    /// The one that was started for this added mic, maybe shared with others.
    With(ChannelId),
}

/// One source of one added mic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub mic: ChannelId,
    pub key: u64,
    pub place: Place,
    pub clean: Clean,
}

/// Every source that has to be brought in from outside the mixer. `mic` is the
/// one SiR Mic uses. The same microphone with the same settings is only cleaned
/// once, however many mics are made from it.
pub fn routes(p: &Params, mic: Option<&DeviceRef>, shut: &BTreeMap<ChannelId, String>) -> Vec<Route> {
    let mut all: Vec<Route> = Vec::new();
    // Who cleans what, with which settings.
    let mut cleaning: Vec<(Place, Denoise, Clean)> = Vec::new();
    if let Some(m) = mic {
        cleaning.push((Place::Device(m.id.clone()), p.mic.denoise, Clean::WithSir));
    }
    for v in &p.voices {
        for f in &v.feeds {
            let place = match &f.from {
                Source::Raw => mic.map(|m| Place::Device(m.id.clone())),
                Source::Device(d) => Some(Place::Device(d.id.clone())),
                Source::Own => (!shut.contains_key(&v.id)).then_some(Place::Own(v.id)),
                Source::Sir | Source::Mic(_) => None,
            };
            let Some(place) = place else { continue };
            let clean = if !v.mic.denoise.on {
                Clean::No
            } else if let Some(c) = cleaning.iter().find(|c| c.0 == place && c.1 == v.mic.denoise) {
                c.2
            } else {
                cleaning.push((place.clone(), v.mic.denoise, Clean::With(v.id)));
                Clean::With(v.id)
            };
            all.push(Route { mic: v.id, key: f.from.key(), place, clean });
        }
    }
    all
}

/// Who gets the sound of one microphone or one noise cancellation.
#[derive(Clone, Default)]
pub struct Taps(Arc<Mutex<Vec<(ChannelId, u64, Writer)>>>);

impl Taps {
    pub fn add(&self, mic: ChannelId, key: u64, to: Writer) {
        self.0.lock().unwrap().push((mic, key, to));
    }

    pub fn remove(&self, mic: ChannelId, key: u64) {
        self.0.lock().unwrap().retain(|t| (t.0, t.1) != (mic, key));
    }

    pub fn push(&self, sound: &[f32]) {
        self.0.lock().unwrap().iter_mut().for_each(|t| t.2.push(sound));
    }
}

/// A microphone as it comes in, and as SiR Mic has it cleaned.
#[derive(Clone, Default)]
pub struct Tapped {
    pub raw: Taps,
    pub clean: Taps,
}

/// Noise cancellation for added mics, on a thread of its own, so that neither
/// the mixer nor a sound device ever waits for it.
pub struct Cleaning {
    cleaner: MicCleaner,
    from: Reader,
    settings: Arc<Mutex<Denoise>>,
    to: Taps,
    buf: Vec<f32>,
}

impl Cleaning {
    pub fn new(from: Reader, settings: Arc<Mutex<Denoise>>, to: Taps) -> Self {
        Self { cleaner: MicCleaner::default(), from, settings, to, buf: Vec::new() }
    }

    /// Loads the network, which takes a moment, and throws away what came in
    /// meanwhile.
    pub fn prepare(&mut self) {
        self.cleaner.process(*self.settings.lock().unwrap(), &mut [0.0; 2]);
        self.buf.clear();
        self.from.take_all(&mut self.buf);
    }

    /// Call every few milliseconds. True if there was anything to do.
    pub fn step(&mut self) -> bool {
        self.buf.clear();
        self.from.take_all(&mut self.buf);
        if self.buf.is_empty() {
            return false;
        }
        let settings = *self.settings.lock().unwrap();
        self.cleaner.process(settings, &mut self.buf);
        self.to.push(&self.buf);
        true
    }
}

/// An app with sound going, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy {
    pub exe: String,
    /// Added mics whose own output it plays into.
    pub plays: BTreeSet<ChannelId>,
    /// Added mics it records from.
    pub records: BTreeSet<ChannelId>,
}

/// Added mics that an app records from while playing into the very same one, or
/// one that is part of it: a voice changer that is set to the wrong microphone.
/// Their own outputs have to be shut, or the voice would go round and round.
pub fn loops(p: &Params, apps: &[Busy]) -> BTreeMap<ChannelId, String> {
    let mut shut = BTreeMap::new();
    for a in apps {
        for id in &a.plays {
            if p.voice(*id).is_some_and(Voice::has_own) && a.records.iter().any(|r| p.hears(*r, *id)) {
                shut.insert(*id, a.exe.clone());
            }
        }
    }
    shut
}

/// Which microphones have to be open.
pub fn devices(routes: &[Route], mic: Option<&DeviceRef>) -> HashSet<String> {
    let own = mic.map(|m| m.id.clone());
    own.into_iter().chain(routes.iter().filter_map(|r| if let Place::Device(id) = &r.place { Some(id.clone()) } else { None })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::ring;

    fn dev(id: &str) -> DeviceRef {
        DeviceRef { id: id.into(), name: id.into() }
    }

    #[test]
    fn the_same_noise_is_only_cancelled_once() {
        let mut p = Params::default();
        let mic = dev("mic");
        let same = p.mic.denoise;
        let other = Denoise { voice: 0.9, ..same };
        let mut add = |from, denoise: Denoise| {
            let id = p.add_voice("Mic", from).unwrap();
            p.voice_mut(id).unwrap().mic.denoise = denoise;
            id
        };
        let off = Denoise { on: false, ..same };
        let a = add(Source::Raw, same);
        let b = add(Source::Device(mic.clone()), same);
        let c = add(Source::Raw, other);
        let d = add(Source::Raw, other);
        let e = add(Source::Device(dev("webcam")), same);
        let f = add(Source::Raw, off);
        // Has noise cancellation of its own already.
        add(Source::Sir, other);
        add(Source::Mic(c), same);
        let r = routes(&p, Some(&mic), &BTreeMap::new());
        let got: Vec<_> = r.iter().map(|r| (r.mic, r.clean)).collect();
        assert_eq!(got, [(a, Clean::WithSir), (b, Clean::WithSir), (c, Clean::With(c)), (d, Clean::With(c)), (e, Clean::With(e)), (f, Clean::No)]);
        assert_eq!(devices(&r, Some(&mic)), ["mic".to_string(), "webcam".to_string()].into());
        // Without a mic of your own there is nothing to pass on.
        assert_eq!(routes(&p, None, &BTreeMap::new()).iter().map(|r| r.mic).collect::<Vec<_>>(), [b, e]);
    }

    #[test]
    fn a_voice_changer_that_records_its_own_result_is_shut_out() {
        let mut p = Params::default();
        let voice = p.add_voice("Voice", Source::Own).unwrap();
        let mixed = p.add_voice("Mixed", Source::Mic(voice)).unwrap();
        let plain = p.add_voice("Plain", Source::Sir).unwrap();
        let app = |plays: &[ChannelId], records: &[ChannelId]| Busy { exe: "changer.exe".into(), plays: plays.iter().copied().collect(), records: records.iter().copied().collect() };
        // As it should be: it records SiR Mic, which isn't an added one.
        assert!(loops(&p, &[app(&[voice], &[]), app(&[], &[voice, mixed])]).is_empty());
        assert!(loops(&p, &[app(&[voice], &[plain])]).is_empty());
        // Straight round, and round by way of another mic.
        for back in [voice, mixed] {
            let shut = loops(&p, &[app(&[voice], &[back])]);
            assert_eq!(shut.keys().copied().collect::<Vec<_>>(), [voice]);
            assert!(routes(&p, None, &shut).is_empty());
        }
        assert_eq!(routes(&p, None, &BTreeMap::new()).len(), 1);
    }

    #[test]
    fn cleaning_passes_on_to_everyone_and_leaves_no_gaps() {
        let (mut mic, from) = ring::pair(480);
        let settings = Arc::new(Mutex::new(Denoise { amount: 0.0, engine: Engine::Light, cleanup: false, ..Default::default() }));
        let to = Taps::default();
        let mut ends: Vec<Reader> = (0..2).map(|i| {
            let (w, r) = ring::pair(480);
            to.add(i, 2, w);
            r
        }).collect();
        let mut c = Cleaning::new(from, settings, to.clone());
        c.prepare();
        assert!(!c.step());
        let mut got = [Vec::new(), Vec::new()];
        let mut n = 0u32;
        for block in 0..300 {
            // Uneven lumps.
            for _ in 0..if block % 2 == 0 { 700 } else { 260 } {
                let s = (n as f32 * 0.05).sin() * 0.4;
                mic.push(&[s, s]);
                n += 1;
            }
            assert!(c.step());
            for (r, g) in ends.iter_mut().zip(&mut got) {
                r.take_all(g);
            }
        }
        for g in &got {
            assert_eq!(g.len(), n as usize * 2);
            // A sine never jumps; a gap would.
            let jump = g.chunks_exact(2).skip(4800).map(|f| f[0]).collect::<Vec<_>>().windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(jump < 0.021, "{jump}");
        }
        to.remove(0, 2);
        mic.push(&[0.1; 960]);
        c.step();
        let mut left = Vec::new();
        ends[0].take_all(&mut left);
        assert!(left.is_empty());
    }
}

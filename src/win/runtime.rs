//! Connects the mixer engine to Windows.
//!
//! Normally apps play straight into our own sound devices, one per channel, and
//! those are the Windows defaults while the mixer runs. Without the driver for
//! them, apps are moved to a muted spare output and picked up from there.
//!
//! Threads: one control loop, one audio loop, and one small loop per captured
//! app and per extra device. Audio crosses between them only through `ring`.
use super::process::{parents, ProcessRef};
use super::{devices, policy, stream::*, usbip};
use crate::cards::{CardState, unplug_left_behind, Format, Keeper, Key, Lines, Wanted};
use crate::config::*;
use crate::dsp::ring::{self, Reader, Writer};
use crate::engine::Engine;
use crate::feeds::{self, Busy, Clean, Cleaning, Place, Route, Tapped, Taps};
use crate::params::{ChannelId, Denoise, Source};
use crate::dsp::noise::MicCleaner;
use crate::routing::capture_roots;
use crate::steady::{self, *};
use crate::watch::{Hush, News, Seen as Known, Watch};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

/// Stands for noise cancellation where a source of a mic is expected.
const CLEANER: u64 = u64::MAX;

/// Frames kept between a capture thread and the mixer (15 ms).
const BUFFER: usize = 720;

/// A thread that ends when this is dropped.
struct Worker(Arc<AtomicBool>);

impl Worker {
    /// Runs `body` until told to stop, restarting it if a device goes away,
    /// less and less often while that keeps failing.
    fn new(what: String, mut body: impl FnMut(&AtomicBool) -> Res<()> + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        spawn(move || {
            devices::init_com();
            boost_priority();
            let mut fails = 0u32;
            while !flag.load(Relaxed) {
                let start = Instant::now();
                let Err(e) = body(&flag) else { continue };
                fails = if start.elapsed() > Duration::from_secs(30) { 1 } else { fails + 1 };
                note!("{what} stopped: {e}");
                let wait = Instant::now() + Duration::from_millis(400 << fails.min(4));
                while !flag.load(Relaxed) && Instant::now() < wait {
                    sleep(Duration::from_millis(50));
                }
            }
        });
        Self(stop)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

fn boost_priority() {
    use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
    let mut task = 0;
    unsafe {
        let _ = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut task);
    }
}

fn capture_worker(exe: String, mut open: impl FnMut() -> Res<Capture> + Send + 'static, mut to: Writer) -> Worker {
    Worker::new(format!("Picking up {exe}"), move |stop| {
        let mut cap = open()?;
        let mut buf = Vec::new();
        while !stop.load(Relaxed) {
            buf.clear();
            cap.read(&mut buf, 100)?;
            to.push(&buf);
        }
        Ok(())
    })
}

fn render_worker(device: DeviceRef, mut from: Reader) -> Worker {
    let id = device.id;
    Worker::new(format!("Playing to {}", device.name), move |stop| {
        let mut out = Render::new(Some(&id))?;
        let mut buf = Vec::new();
        while !stop.load(Relaxed) {
            let frames = out.wait()?;
            buf.clear();
            buf.resize(frames * 2, 0.0);
            from.add_to(&mut buf);
            out.write(&buf)?;
        }
        Ok(())
    })
}

/// The AI runs here and not in the mixer, so that a slow moment can't disturb
/// what you hear.
fn mic_worker(state: Arc<State>, mic: DeviceRef, mut to: Writer, taps: Tapped) -> Worker {
    let id = mic.id;
    Worker::new(format!("Your mic, {},", mic.name), move |stop| {
        let mut cleaner = MicCleaner::default();
        // Loads the network before the first sound arrives.
        cleaner.process(state.shared.denoise(), &mut [0.0; 2]);
        let mut cap = Capture::input(Some(&id))?;
        let mut buf = Vec::new();
        let (mut busy, mut worst, mut sound, mut told) = (0.0f32, 0.0f32, 0.0f32, Instant::now());
        while !stop.load(Relaxed) {
            buf.clear();
            cap.read(&mut buf, 100)?;
            taps.raw.push(&buf);
            let start = Instant::now();
            cleaner.process(state.shared.denoise(), &mut buf);
            let took = start.elapsed().as_secs_f32() * 1000.0;
            to.push(&buf);
            taps.clean.push(&buf);
            (busy, worst, sound) = (busy + took, worst.max(took), sound + buf.len() as f32 / 96.0);
            if told.elapsed() > Duration::from_secs(30) {
                detail!("Noise cancellation took {:.1}% of the time, {worst:.1} ms at most", busy / sound.max(1.0) * 100.0);
                if busy > sound * 0.8 && sound > 1000.0 {
                    note!("This PC is too busy for the noise cancellation; the mic may stutter. The Light engine needs less.");
                }
                (busy, worst, sound, told) = (0.0, 0.0, 0.0, Instant::now());
            }
        }
        Ok(())
    })
}

/// A microphone that only added mics use, passed on as it is.
fn input_worker(id: String, name: String, taps: Tapped) -> Worker {
    Worker::new(format!("The microphone {name}"), move |stop| {
        let mut cap = Capture::input(Some(&id))?;
        let mut buf = Vec::new();
        while !stop.load(Relaxed) {
            buf.clear();
            cap.read(&mut buf, 100)?;
            taps.raw.push(&buf);
        }
        Ok(())
    })
}

/// Noise cancellation that SiR Mic doesn't have going already.
fn cleaning_worker(from: Reader, settings: Arc<Mutex<Denoise>>, to: Taps) -> Worker {
    let mut from = Some(from);
    Worker::new("Noise cancellation for an added mic".into(), move |stop| {
        // The network has to be made on the thread that uses it.
        let Some(mut c) = from.take().map(|from| Cleaning::new(from, settings.clone(), to.clone())) else { return Ok(()) };
        c.prepare();
        while !stop.load(Relaxed) {
            if !c.step() {
                sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    })
}

/// Messages to the audio loop.
enum Patch {
    App(u32, Arc<AtomicU32>, Reader),
    RemoveApp(u32),
    /// One of our own devices, straight into its channel.
    Card(ChannelId, Reader),
    RemoveCard(ChannelId),
    MicCard(Option<Writer>),
    StreamCard(Option<Writer>),
    /// One of the sources of an added mic.
    Feed(ChannelId, u64, Reader),
    RemoveFeed(ChannelId, u64),
    /// Where an added mic goes.
    VoiceCard(ChannelId, Option<Writer>),
    Mic(Option<Reader>),
    MicOut(Option<Writer>),
    StreamOut(Option<Writer>),
}

/// The audio loop: the listening device sets the pace for everything.
fn mixer_worker(state: Arc<State>, output: DeviceRef, patches: mpsc::Receiver<Patch>, live: Arc<AtomicBool>) -> Worker {
    let id = output.id;
    let mut engine = Engine::new(state.shared.clone());
    let mut apps: Vec<(u32, Arc<AtomicU32>, Reader)> = Vec::new();
    let mut cards: Vec<(ChannelId, Reader)> = Vec::new();
    let (mut mic, mut mic_out, mut stream_out) = (None::<Reader>, None::<Writer>, None::<Writer>);
    let (mut feeds, mut voices) = (Vec::<(ChannelId, u64, Reader)>::new(), Vec::<(ChannelId, Writer)>::new());
    let (mut mic_card, mut stream_card) = (None::<Writer>, None::<Writer>);
    Worker::new(format!("Playing to {}", output.name), move |stop| {
        live.store(false, Relaxed);
        let mut out = Render::new(Some(&id))?;
        detail!("The output is open");
        while !stop.load(Relaxed) {
            let frames = out.wait().inspect_err(|_| live.store(false, Relaxed))?;
            while let Ok(p) = patches.try_recv() {
                match p {
                    Patch::App(pid, ch, r) => apps.push((pid, ch, r)),
                    Patch::RemoveApp(pid) => apps.retain(|a| a.0 != pid),
                    Patch::Card(id, r) => cards.push((id, r)),
                    Patch::RemoveCard(id) => cards.retain(|c| c.0 != id),
                    Patch::MicCard(w) => mic_card = w,
                    Patch::StreamCard(w) => stream_card = w,
                    Patch::Feed(id, key, r) => feeds.push((id, key, r)),
                    Patch::RemoveFeed(id, key) => feeds.retain(|f| (f.0, f.1) != (id, key)),
                    Patch::VoiceCard(id, w) => {
                        voices.retain(|v| v.0 != id);
                        voices.extend(w.map(|w| (id, w)));
                    }
                    Patch::Mic(r) => mic = r,
                    Patch::MicOut(w) => mic_out = w,
                    Patch::StreamOut(w) => stream_out = w,
                }
            }
            if frames == 0 {
                continue;
            }
            engine.begin(frames);
            for (_, ch, r) in &mut apps {
                r.add_to(engine.input(ch.load(Relaxed)));
            }
            for (id, r) in &mut cards {
                r.add_to(engine.input(*id));
            }
            if let Some(m) = &mut mic {
                m.add_to(&mut engine.mic);
            }
            for (id, key, r) in &mut feeds {
                engine.feed(*id, *key, |b| r.add_to(b));
            }
            engine.process();
            for (id, w) in &mut voices {
                if let Some(sound) = engine.voice(*id) {
                    w.push(sound);
                }
            }
            for w in [&mut mic_out, &mut mic_card].into_iter().flatten() {
                w.push(&engine.mic_out);
            }
            for w in [&mut stream_out, &mut stream_card].into_iter().flatten() {
                w.push(&engine.stream);
            }
            out.write(&engine.monitor).inspect_err(|_| live.store(false, Relaxed))?;
            live.store(true, Relaxed);
        }
        Ok(())
    })
}

/// An app process the mixer has taken over.
struct Taken {
    process: ProcessRef,
    exe: String,
    channel: Arc<AtomicU32>,
    since: Instant,
    last_seen: Instant,
    last_try: Instant,
    tries: u32,
    capture: Option<Worker>,
    stuck: bool,
}

struct Live {
    /// Set when apps are picked up from there instead of from our devices.
    spare: Option<String>,
    mixer: Worker,
    moves: Moves,
    /// Where apps were heard, for the log.
    told: HashMap<String, Option<ChannelId>>,
    patches: mpsc::Sender<Patch>,
    running: Arc<AtomicBool>,
    taken: HashMap<u32, Taken>,
    /// Every microphone that is open. Only one of them makes SiR Mic.
    mics: HashMap<String, (bool, Worker)>,
    taps: HashMap<String, Tapped>,
    routes: Vec<Route>,
    /// By the mic it was started for and where the sound comes from.
    cleaners: HashMap<(ChannelId, Place), (Arc<Mutex<Denoise>>, Taps, Worker)>,
    mic_out: Option<(String, Worker)>,
    stream_out: Option<(String, Worker)>,
    lines: Lines,
    /// Our own devices that are connected to the audio loop.
    cards: HashSet<Key>,
}

struct Seen {
    pid: u32,
    exe: String,
    path: String,
    playing: bool,
    /// Outputs with sound playing right now.
    places: BTreeSet<String>,
    /// The same, playing or not.
    open: BTreeSet<String>,
    /// Added mics whose own output it plays into. Not counted above.
    into: BTreeSet<ChannelId>,
}

impl Seen {
    /// Playing into an added mic is a choice of its own and none of the
    /// mixer's business. True if the app does nothing else.
    fn set_apart(&mut self, returns: &HashMap<String, ChannelId>) -> bool {
        if !self.open.iter().any(|id| returns.contains_key(id)) {
            return false;
        }
        self.into = self.places.iter().filter_map(|id| returns.get(id).copied()).collect();
        self.places.retain(|id| !returns.contains_key(id));
        self.open.retain(|id| !returns.contains_key(id));
        self.playing = !self.places.is_empty();
        !self.playing && (self.open.is_empty() || !self.into.is_empty())
    }

    /// Ignores the difference between "Steam.exe" and "steam.exe".
    fn key(&self) -> String {
        self.exe.to_lowercase()
    }
}

/// What the control loop knows about our own devices right now.
#[derive(Default)]
struct Field {
    /// Those that are up and running, by channel.
    cards: CardIds,
    /// Windows' default outputs: for sound, and for calls.
    default: Option<String>,
    calls: Option<String>,
    /// The channel that apps end up in by themselves, if ours is the default.
    follow: Option<ChannelId>,
}

impl Field {
    fn channel(&self, device: &str) -> Option<ChannelId> {
        self.cards.iter().find(|c| c.1 == device).map(|c| *c.0)
    }

    /// Which channel an app is really playing into, if it is exactly one.
    /// `own` says whether it was given an output of its own in Windows.
    fn heard(&self, places: &BTreeSet<String>, sent: impl Fn(&str) -> bool, own: impl Fn() -> bool) -> Option<Heard> {
        let mut all = places.iter();
        let (Some(place), None) = (all.next(), all.next()) else { return None };
        let channel = self.channel(place)?;
        let is = |d: &Option<String>| d.as_deref() == Some(place);
        if is(&self.calls) && !is(&self.default) && !own() {
            // A game's voice chat lands here. That doesn't make it a chat app.
            return None;
        }
        Some(Heard { channel, sent: sent(place) || (is(&self.default) && !own()) })
    }

    /// Whether an app may play there. `target` is where it belongs.
    fn fine(&self, place: &str, target: &str, ruled: bool, sent: bool) -> bool {
        place == target || (!ruled && !sent && self.channel(place).is_some() && self.default.as_deref() != Some(place))
    }
}

/// Recognises our own devices among everything Windows lists.
#[derive(Default)]
struct Ours {
    known: HashMap<String, Option<Key>>,
    looked: Option<Instant>,
}

impl Ours {
    fn key(&mut self, id: &str) -> Option<Key> {
        if let Some(Some(key)) = self.known.get(id) {
            return Some(*key);
        }
        // "Not ours" is checked again now and then: a new device may not have
        // had all its details yet.
        let wait = if self.known.contains_key(id) && !devices::settling() { 5000 } else { 200 };
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(wait)) {
            self.looked = Some(Instant::now());
            self.known = [false, true].into_iter().flat_map(devices::hardware_ids).map(|(id, device)| (id, usbip::card_of(&device))).collect();
        }
        self.known.get(id).copied().flatten()
    }

    /// Leaves ours out. The mixer must never listen to itself, so the name
    /// counts too.
    fn leave_out(&mut self, list: Vec<DeviceInfo>, cards: &[Wanted]) -> Vec<DeviceRef> {
        let named = |name: &str| cards.iter().any(|c| name.starts_with(&format!("{} (", c.1)) || name.ends_with(&format!("({})", c.1)) || name.ends_with(&format!("- {})", c.1)));
        list.into_iter().filter(|d| self.key(&d.id).is_none() && !named(&d.name)).map(|d| DeviceRef { id: d.id, name: d.name }).collect()
    }
}

fn exe_of(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_string()
}

/// Processes that hold audio sessions, with names looked up once.
fn look(names: &mut HashMap<u32, (u64, String)>, sessions: Vec<devices::Session>) -> Vec<Seen> {
    let mut by_pid: HashMap<u32, Seen> = HashMap::new();
    let me = std::process::id();
    for s in sessions {
        if s.pid == me {
            continue;
        }
        if !by_pid.contains_key(&s.pid) {
            let Some(p) = ProcessRef::open(s.pid) else { continue };
            let born = p.created();
            if names.get(&s.pid).is_none_or(|n| n.0 != born) {
                let Some(path) = p.path() else { continue };
                names.insert(s.pid, (born, path));
            }
            let path = names[&s.pid].1.clone();
            by_pid.insert(s.pid, Seen { pid: s.pid, exe: exe_of(&path), path, playing: false, places: BTreeSet::new(), open: BTreeSet::new(), into: BTreeSet::new() });
        }
        let seen = by_pid.get_mut(&s.pid).unwrap();
        seen.open.insert(s.device.clone());
        if s.active {
            seen.playing = true;
            seen.places.insert(s.device);
        }
    }
    names.retain(|pid, _| by_pid.contains_key(pid));
    // In a fixed order, or things would change from one look to the next.
    let mut all: Vec<_> = by_pid.into_values().collect();
    all.sort_by_key(|s| s.pid);
    all
}

/// Every app that records from SiR Mic or from the mic itself, once, by name.
fn mic_users(recording: &[Seen], c: &Config, mut ours: impl FnMut(&str) -> Option<Key>) -> Vec<MicApp> {
    let raw = c.devices.mic.as_ref().map(|m| m.id.as_str());
    let mut apps: BTreeMap<(Option<ChannelId>, String), MicApp> = BTreeMap::new();
    for s in recording {
        for id in &s.open {
            if let Some(Key::Voice(voice)) = ours(id) {
                let app = apps.entry((Some(voice), s.key())).or_insert_with(|| MicApp { exe: s.exe.clone(), voice: Some(voice), ..Default::default() });
                app.active |= s.places.contains(id);
            }
        }
        let through = s.open.iter().any(|id| ours(id) == Some(Key::Mic));
        let direct = s.open.iter().any(|id| Some(id.as_str()) == raw);
        if !through && !direct {
            continue;
        }
        let past = if s.playing { s.places.iter().any(|id| Some(id.as_str()) == raw) } else { !through };
        let app = apps.entry((None, s.key())).or_insert_with(|| MicApp { exe: s.exe.clone(), ..Default::default() });
        // What is recording now counts for more than what only could.
        app.direct = if s.playing == app.active { app.direct || past } else if s.playing { past } else { app.direct };
        app.active |= s.playing;
    }
    apps.into_values().collect()
}

/// What every app plays into and records from right now, as far as added mics go.
fn busy<'a>(playing: impl Iterator<Item = &'a Seen>, recording: &[Seen], mut ours: impl FnMut(&str) -> Option<Key>) -> Vec<Busy> {
    let mut all: BTreeMap<String, Busy> = BTreeMap::new();
    for s in playing.filter(|s| !s.into.is_empty()) {
        all.entry(s.key()).or_insert_with(|| Busy { exe: s.exe.clone(), plays: BTreeSet::new(), records: BTreeSet::new() }).plays.extend(&s.into);
    }
    for s in recording {
        if let Some(b) = all.get_mut(&s.key()) {
            b.records.extend(s.places.iter().filter_map(|id| if let Some(Key::Voice(v)) = ours(id) { Some(v) } else { None }));
        }
    }
    all.into_values().collect()
}

impl Live {
    /// `own`: apps play into our devices, so no spare output is touched.
    fn start(state: &Arc<State>, c: &Config, lines: Lines, own: bool) -> Result<Self, String> {
        let Some(output) = &c.devices.output else {
            return Err("Choose your devices in Settings first.".into());
        };
        if !own {
            Self::take_spare(state, c)?;
        }
        let (patches, rx) = mpsc::channel();
        let running = Arc::new(AtomicBool::new(false));
        Ok(Self {
            spare: c.devices.spare.as_ref().filter(|_| !own).map(|s| s.id.clone()),
            mixer: mixer_worker(state.clone(), output.clone(), rx, running.clone()),
            moves: Moves::default(),
            told: HashMap::new(),
            patches,
            running,
            taken: HashMap::new(),
            mics: HashMap::new(),
            taps: HashMap::new(),
            routes: Vec::new(),
            cleaners: HashMap::new(),
            mic_out: None,
            stream_out: None,
            lines,
            cards: HashSet::new(),
        })
    }

    fn take_spare(state: &Arc<State>, c: &Config) -> Result<(), String> {
        let Some(spare) = &c.devices.spare else {
            return Err("Choose your devices in Settings first.".into());
        };
        let was_muted = devices::endpoint_muted(&spare.id).map_err(|_| format!("{} isn't connected.", spare.name))?;
        // Written down first, so that a crash can always be undone.
        state.edit(|c| {
            c.undo = Some(Undo { spare_id: spare.id.clone(), spare_was_muted: was_muted });
        });
        state.save(true);
        devices::set_endpoint_mute(&spare.id, true).map_err(|e| format!("Couldn't mute {}: {e}", spare.name))
    }

    /// Connects our own devices to the audio loop.
    fn sync_cards(&mut self, wanted: &[Wanted]) {
        let want: HashSet<Key> = wanted.iter().map(|w| w.0).collect();
        for key in self.cards.symmetric_difference(&want) {
            let line = self.lines.get(*key);
            let on = want.contains(key);
            // The outputs of added mics are connected in `sync_feeds`.
            if matches!(key, Key::Return(_)) {
                continue;
            }
            if !on {
                line.disconnect();
            }
            let _ = self.patches.send(match key {
                Key::Channel(id) if on => Patch::Card(*id, line.played()),
                Key::Channel(id) => Patch::RemoveCard(*id),
                Key::Mic => Patch::MicCard(on.then(|| line.recorded())),
                Key::Stream => Patch::StreamCard(on.then(|| line.recorded())),
                Key::Voice(id) => Patch::VoiceCard(*id, on.then(|| line.recorded())),
                Key::Return(_) => continue,
            });
        }
        self.cards = want;
    }

    fn sync_devices(&mut self, state: &Arc<State>, c: &Config) {
        let mic = c.devices.mic.clone();
        let now = self.mics.iter().find(|m| m.1 .0).map(|m| m.0.clone());
        if now.as_ref() != mic.as_ref().map(|m| &m.id) {
            note!("Mic: {}", mic.as_ref().map_or("none", |m| &m.name));
            // `sync_feeds` opens it again if an added mic needs it.
            now.map(|id| self.mics.remove(&id));
            let _ = self.patches.send(Patch::Mic(mic.map(|m| {
                let (w, r) = ring::pair(BUFFER);
                let taps = self.taps.entry(m.id.clone()).or_default().clone();
                self.mics.insert(m.id.clone(), (true, mic_worker(state.clone(), m, w, taps)));
                r
            })));
        }
        let outs: [(_, _, fn(Option<Writer>) -> Patch); 2] = [
            (&mut self.mic_out, c.devices.mic_out.clone(), Patch::MicOut),
            (&mut self.stream_out, c.devices.stream_out.clone(), Patch::StreamOut),
        ];
        for (slot, device, patch) in outs {
            if slot.as_ref().map(|m| &m.0) == device.as_ref().map(|d| &d.id) {
                continue;
            }
            *slot = device.map(|d| {
                let (w, r) = ring::pair(BUFFER);
                let _ = self.patches.send(patch(Some(w)));
                (d.id.clone(), render_worker(d, r))
            });
            if slot.is_none() {
                let _ = self.patches.send(patch(None));
            }
        }
    }

    /// Connects the sources of added mics. Without our own devices nobody could
    /// hear those mics, so nothing is opened for them.
    fn sync_feeds(&mut self, c: &Config, shut: &BTreeMap<ChannelId, String>, own: bool) {
        let mic = c.devices.mic.as_ref();
        let routes = if own { feeds::routes(&c.params, mic, shut) } else { Vec::new() };
        for old in self.routes.iter().filter(|r| !routes.contains(r)) {
            let _ = self.patches.send(Patch::RemoveFeed(old.mic, old.key));
            match &old.place {
                Place::Own(id) => self.lines.get(Key::Return(*id)).disconnect(),
                Place::Device(id) => {
                    if let Some(t) = self.taps.get(id) {
                        t.raw.remove(old.mic, old.key);
                        t.clean.remove(old.mic, old.key);
                    }
                }
            }
            if let Clean::With(by) = old.clean {
                if let Some(c) = self.cleaners.get(&(by, old.place.clone())) {
                    c.1.remove(old.mic, old.key);
                }
            }
        }
        // Before anything new is connected.
        let leads: HashSet<(ChannelId, Place)> = routes.iter().filter_map(|r| if let Clean::With(by) = r.clean { Some((by, r.place.clone())) } else { None }).collect();
        for (by, place) in self.cleaners.keys().filter(|k| !leads.contains(k)) {
            if let Place::Device(id) = place {
                self.taps.get(id).inspect(|t| t.raw.remove(*by, CLEANER));
            }
        }
        self.cleaners.retain(|k, _| leads.contains(k));
        let needed = feeds::devices(&routes, mic);
        self.mics.retain(|id, m| m.0 || needed.contains(id));
        self.taps.retain(|id, _| needed.contains(id));
        for id in needed {
            if !self.mics.contains_key(&id) {
                let feeds = c.params.voices.iter().flat_map(|v| &v.feeds);
                let name = feeds.filter_map(|f| if let Source::Device(d) = &f.from { Some(d) } else { None }).find(|d| d.id == id).map_or(String::new(), |d| d.name.clone());
                note!("An added mic uses {name}");
                let taps = self.taps.entry(id.clone()).or_default().clone();
                self.mics.insert(id.clone(), (false, input_worker(id, name, taps)));
            }
        }
        for lead in leads {
            let Some(settings) = c.params.voice(lead.0).map(|v| v.mic.denoise) else { continue };
            if let Some(c) = self.cleaners.get(&lead) {
                *c.0.lock().unwrap() = settings;
                continue;
            }
            let from = match &lead.1 {
                Place::Own(id) => self.lines.get(Key::Return(*id)).played(),
                Place::Device(id) => {
                    let (w, r) = ring::pair(BUFFER);
                    self.taps.entry(id.clone()).or_default().raw.add(lead.0, CLEANER, w);
                    r
                }
            };
            let (settings, to) = (Arc::new(Mutex::new(settings)), Taps::default());
            let worker = cleaning_worker(from, settings.clone(), to.clone());
            self.cleaners.insert(lead, (settings, to, worker));
        }
        for r in routes.iter().filter(|r| !self.routes.contains(r)) {
            let tap = match (r.clean, &r.place) {
                (Clean::With(by), place) => self.cleaners.get(&(by, place.clone())).map(|c| c.1.clone()),
                (Clean::WithSir, Place::Device(id)) => self.taps.get(id).map(|t| t.clean.clone()),
                (Clean::No, Place::Device(id)) => self.taps.get(id).map(|t| t.raw.clone()),
                (_, Place::Own(id)) => {
                    let _ = self.patches.send(Patch::Feed(r.mic, r.key, self.lines.get(Key::Return(*id)).played()));
                    None
                }
            };
            if let Some(tap) = tap {
                let (w, reader) = ring::pair(BUFFER);
                tap.add(r.mic, r.key, w);
                let _ = self.patches.send(Patch::Feed(r.mic, r.key, reader));
            }
        }
        self.routes = routes;
    }

    fn release(&mut self, pid: u32) {
        if self.taken.remove(&pid).is_some() {
            let _ = self.patches.send(Patch::RemoveApp(pid));
        }
    }

    /// Sends every app straight to the device of its channel. Returns those that
    /// won't go, and the paths of those that have to stay as they are.
    fn direct(&mut self, state: &State, routing: &policy::AppRouting, c: &Config, seen: &[Seen], homes: &HashMap<String, Option<ChannelId>>, field: &Field) -> (HashSet<u32>, HashSet<String>) {
        let now = Instant::now();
        let (mut stuck, mut keep) = (HashSet::new(), HashSet::new());
        for s in seen {
            let key = s.key();
            let home = homes.get(&key).copied().flatten();
            let target = match home {
                Some(id) => field.cards.get(&id),
                // Not in the mixer: straight to where you listen.
                None => c.devices.output.as_ref().map(|o| &o.id),
            };
            let Some(target) = target else {
                if self.moves.knows(s.pid) {
                    keep.insert(s.path.clone());
                }
                continue;
            };
            let ruled = home.is_none() || c.rules.contains_key(&key);
            let wrong = s.places.iter().any(|p| !field.fine(p, target, ruled, p != target && self.moves.sent_to(s.pid, p)));
            // Already there because ours is the Windows default.
            if home.is_some() && home == field.follow && !wrong && !self.moves.knows(s.pid) {
                continue;
            }
            keep.insert(s.path.clone());
            if self.moves.due(s.pid, target, wrong, now) {
                let ok = send(state, routing, s, target, |id| field.channel(id).is_some() || c.devices.spare.as_ref().is_some_and(|d| d.id == id));
                self.moves.result(s.pid, ok);
                detail!("Sent {} ({}) to {}: {}", s.exe, s.pid, home.map_or("your output".into(), |id| Target::Channel(id).name(&c.params)), if ok { "accepted" } else { "refused" });
            }
            if self.moves.stuck(s.pid, now) {
                stuck.insert(s.pid);
            }
        }
        self.moves.keep(|pid| seen.iter().any(|s| s.pid == pid));
        (stuck, keep)
    }

    /// Writes down where apps belong whenever that changes.
    fn tell(&mut self, c: &Config, homes: &HashMap<String, Option<ChannelId>>) {
        for (exe, home) in homes {
            if self.told.get(exe) != Some(home) {
                note!("{exe} is in {}", home.map_or("no channel".into(), |id| Target::Channel(id).name(&c.params)));
                self.told.insert(exe.clone(), *home);
            }
        }
        self.told.retain(|exe, _| homes.contains_key(exe));
    }

    /// The way without our own devices: from the spare output.
    fn sync_apps(&mut self, state: &State, routing: &policy::AppRouting, homes: &HashMap<String, Option<ChannelId>>, seen: &[Seen], spare: &str) {
        let now = Instant::now();
        for s in seen {
            let Some(channel) = homes.get(&s.key()).copied().flatten() else {
                self.release(s.pid);
                continue;
            };
            let fresh = self.taken.get(&s.pid).is_none_or(|t| !t.process.running());
            if fresh {
                self.release(s.pid);
                let Some(process) = ProcessRef::open(s.pid) else { continue };
                send(state, routing, s, spare, |id| id == spare);
                self.taken.insert(s.pid, Taken {
                    process,
                    exe: s.exe.clone(),
                    channel: Arc::new(AtomicU32::new(channel)),
                    since: now,
                    last_seen: now,
                    last_try: now,
                    tries: 0,
                    capture: None,
                    stuck: false,
                });
            }
            let t = self.taken.get_mut(&s.pid).unwrap();
            t.last_seen = now;
            t.channel.store(channel, Relaxed);
            // Still heard on a normal output: Windows hasn't moved it, or the
            // app insists on its own choice. Capturing it would play it twice.
            let elsewhere = s.places.iter().any(|p| p != spare);
            if elsewhere && now - t.last_try > Duration::from_secs(2 << t.tries.min(5)) {
                send(state, routing, s, spare, |id| id == spare);
                (t.last_try, t.tries) = (now, t.tries + 1);
            }
            t.stuck = elsewhere && now - t.since > Duration::from_secs(3);
            if !elsewhere {
                (t.since, t.tries) = (now, 0);
            }
        }
        // Sessions vanish briefly while an app changes track, so wait a little.
        let gone: Vec<u32> = self.taken.iter()
            .filter(|(_, t)| !t.process.running() || now - t.last_seen > Duration::from_secs(20))
            .map(|(p, _)| *p).collect();
        for pid in gone {
            self.release(pid);
        }

        let elsewhere: HashSet<u32> = seen.iter().filter(|s| s.places.iter().any(|p| p != spare)).map(|s| s.pid).collect();
        let ready: HashMap<u32, u64> = self.taken.iter()
            .filter(|(pid, _)| !elsewhere.contains(pid))
            .map(|(pid, t)| (*pid, t.process.created())).collect();
        let roots = capture_roots(&ready, &parents());
        for (pid, t) in &mut self.taken {
            let want = roots.contains(pid);
            if want && t.capture.is_none() {
                let (w, r) = ring::pair(BUFFER);
                let id = *pid;
                let _ = self.patches.send(Patch::App(id, t.channel.clone(), r));
                t.capture = Some(capture_worker(t.exe.clone(), move || Capture::process(id), w));
            } else if !want && t.capture.take().is_some() {
                let _ = self.patches.send(Patch::RemoveApp(*pid));
            }
        }
    }

    fn stop(mut self, state: &State, routing: &policy::AppRouting) {
        self.sync_cards(&[]);
        for r in &self.routes {
            if let Place::Own(id) = r.place {
                self.lines.get(Key::Return(id)).disconnect();
            }
        }
        let mut running: Vec<(u32, String)> = self.taken.iter()
            .filter(|(_, t)| t.process.running())
            .filter_map(|(pid, t)| Some((*pid, t.process.path()?))).collect();
        running.extend(look(&mut HashMap::new(), devices::sessions(false).unwrap_or_default()).into_iter().filter(|s| !self.taken.contains_key(&s.pid)).map(|s| (s.pid, s.path)));
        put_back(state, routing, &running, |_| false);
        unmute_spare(state);
        drop(self.mixer);
    }
}

/// Moves an app, after writing down what it used before. `passing` recognises
/// outputs that are only there while the mixer is, which are no place to go
/// back to. False if Windows refuses.
fn send(state: &State, routing: &policy::AppRouting, s: &Seen, device: &str, passing: impl Fn(&str) -> bool) -> bool {
    if !state.peek(|c| c.moved.contains_key(&s.path)) {
        // Without knowing the old choice there would be no way back.
        let Ok(before) = routing.choice(s.pid) else { return false };
        let before = before.map(|d| d.filter(|d| !passing(d)));
        state.edit(|c| c.moved.insert(s.path.clone(), before));
        state.save(true);
    }
    routing.set(s.pid, Some(device)).is_ok()
}

/// Gives running apps their old output again, except those to `keep`. The rest
/// stay on the list, because Windows refuses to change apps that are closed.
fn put_back(state: &State, routing: &policy::AppRouting, running: &[(u32, String)], keep: impl Fn(&str) -> bool) {
    for (path, before) in state.get().moved {
        if keep(&path) {
            continue;
        }
        let mut done = false;
        for (pid, _) in running.iter().filter(|r| r.1 == path) {
            done |= routing.restore(*pid, &before);
        }
        if done {
            detail!("{} has its old output back", exe_of(&path));
            state.edit(|c| c.moved.remove(&path));
            state.save(true);
        }
    }
}

/// Forgets apps that were uninstalled or updated to a new folder.
fn drop_missing(state: &State) {
    let missing = |p: &str| {
        let p = std::path::Path::new(p);
        let drive_present = p.ancestors().last().is_some_and(|root| root.exists());
        drive_present && matches!(p.try_exists(), Ok(false))
    };
    let gone: Vec<String> = state.get().moved.into_keys().filter(|p| missing(p)).collect();
    if !gone.is_empty() {
        state.edit(|c| gone.iter().for_each(|p| drop(c.moved.remove(p))));
    }
}

/// Safe to call at any time.
fn unmute_spare(state: &State) {
    let Some(u) = state.get().undo else { return };
    if !u.spare_was_muted {
        let _ = devices::set_endpoint_mute(&u.spare_id, false);
    }
    state.edit(|c| c.undo = None);
    state.save(true);
}

/// Applies what `DefaultKeeper` decides.
struct Defaults {
    keeper: DefaultKeeper,
    /// When a device last came or went.
    changed: Instant,
    there: (usize, Vec<String>),
}

const ROLES: [&str; 4] = ["sound", "calls", "recording", "recording calls"];

impl Defaults {
    fn watch(state: &State) -> Self {
        // After a crash the ones written down then are the right ones.
        state.edit(|c| {
            c.cards.defaults.get_or_insert_with(devices::defaults);
        });
        state.save(true);
        Self { keeper: DefaultKeeper::default(), changed: Instant::now(), there: Default::default() }
    }

    /// Call often. `on` is how many of ours are plugged in.
    fn check(&mut self, state: &State, c: &Config, ours: &mut Ours, on: usize, real: &[String], want: &DefaultDevices, coming: [bool; 4]) {
        if on != self.there.0 || real != self.there.1 {
            (self.there, self.changed) = ((on, real.to_vec()), Instant::now());
            self.keeper.news();
        }
        if state.retake.swap(false, Relaxed) {
            self.keeper.retake();
        }
        let before = c.cards.defaults.clone().unwrap_or_default();
        let now = devices::defaults();
        let look = steady::Devices {
            now: &now,
            ours: now.each_ref().map(|d| d.as_ref().is_some_and(|id| ours.key(id).is_some())),
            coming,
            // Later than this it was the user, in Windows' own settings.
            settling: self.changed.elapsed() < Duration::from_secs(15),
            chosen: &c.cards.chosen,
            spare: c.devices.spare.as_ref().map(|d| d.id.as_str()),
            output: c.devices.output.as_ref().map(|d| d.id.as_str()),
        };
        let mut keep = before.clone();
        let set = self.keeper.step(&mut keep, want, &look, Instant::now());
        if keep != before || c.cards.defaults.is_none() {
            state.edit(|c| c.cards.defaults = Some(keep));
            // On disk before anything changes.
            state.save(true);
        }
        for (i, id) in set {
            let result = policy::restore_default(&id, i % 2 == 1);
            note!("Windows default for {} set to {}: {}", ROLES[i], devices::name(&id), result.map_or_else(|e| e.message(), |_| "done".into()));
        }
    }
}

/// Before ours go: whatever they are the default for goes back to what it was,
/// or to something else that can be heard.
fn give_back_defaults(state: &State, ours: &mut Ours) {
    let c = state.get();
    let before = c.cards.defaults.clone().unwrap_or_default();
    for attempt in 0..3 {
        let now = devices::defaults();
        let mine = now.each_ref().map(|d| d.as_ref().is_some_and(|id| ours.key(id).is_some()));
        if mine == [false; 4] {
            break;
        }
        let mut real = |capture| -> Vec<String> {
            let list = list_devices(capture).unwrap_or_default();
            ours.leave_out(list, &c.wanted_cards()).into_iter().map(|d| d.id).collect()
        };
        let (outputs, inputs) = (real(false), real(true));
        let id = |d: &Option<DeviceRef>| d.as_ref().map(|d| d.id.clone());
        let (output, mic) = (id(&c.devices.output), id(&c.devices.mic));
        let back = give_back(&before, &now, mine, output.as_deref(), mic.as_deref(), &outputs, &inputs);
        if back.is_empty() {
            break;
        }
        if attempt > 0 {
            sleep(Duration::from_millis(200));
        }
        for (i, id) in back {
            let result = policy::restore_default(&id, i % 2 == 1);
            note!("Windows default for {} put back to {}: {}", ROLES[i], devices::name(&id), result.map_or_else(|e| e.message(), |_| "done".into()));
        }
    }
    state.edit(|c| {
        c.cards.defaults = None;
        c.cards.chosen.clear();
    });
    state.save(true);
}

/// Makes "SiR Game" the main name of our devices. New ones say so themselves;
/// this is for when Windows shows something else, such as "Speakers".
#[derive(Default)]
struct Names(HashMap<String, u32>);

impl Names {
    fn check(&mut self, ours: &Ours, wanted: &[Wanted]) {
        for (id, key) in ours.known.iter().filter_map(|(id, key)| Some((id, (*key)?))) {
            let Some((_, name, _)) = wanted.iter().find(|w| w.0 == key) else { continue };
            let tries = self.0.entry(format!("{id}{name}")).or_default();
            if *tries >= 3 {
                continue;
            }
            match devices::main_name(id) {
                Ok(now) if now == *name => {
                    note!("Windows shows {name} by its own name");
                    *tries = 3;
                }
                Ok(now) => {
                    *tries += 1;
                    let result = policy::set_name(id, name);
                    note!("Windows calls {name} \"{now}\"; renaming it: {}", result.map_or_else(|e| e.message(), |_| "done".into()));
                }
                Err(_) => *tries += 1,
            }
        }
    }
}

/// Makes sure Windows took over a new quality. It keeps settings by device and
/// doesn't say what it does when the device no longer has the one it kept.
#[derive(Default)]
struct Formats {
    tries: BTreeMap<(String, Format), (u32, Option<Instant>)>,
    now: BTreeMap<Key, Format>,
}

impl Formats {
    /// `ids` are those that are plugged in.
    fn check(&mut self, ids: &BTreeMap<Key, String>, wanted: &[Wanted]) {
        self.now.retain(|key, _| ids.contains_key(key));
        for (key, id) in ids {
            let Some((_, name, want)) = wanted.iter().find(|w| w.0 == *key) else { continue };
            // Coming back to an earlier choice counts as new.
            self.tries.retain(|(i, f), _| i != id || f == want);
            let (tries, last) = self.tries.entry((id.clone(), *want)).or_default();
            if *tries >= 3 || last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                continue;
            }
            *last = Some(Instant::now());
            match policy::device_format(id) {
                Some(now) if now == *want => {
                    self.now.insert(*key, now);
                    detail!("Windows uses {name} with {}", now.name());
                    *tries = 3;
                }
                Some(now) => {
                    self.now.insert(*key, now);
                    *tries += 1;
                    let result = policy::set_device_format(id, *want);
                    note!("Windows uses {name} with {} instead of {}; changing it: {}", now.name(), want.name(), result.map_or_else(|e| e.message(), |_| "done".into()));
                }
                None => *tries += 1,
            }
        }
    }
}

/// Unplugs what a crash left behind.
fn clean_cards(state: &State) {
    let left = state.peek(|c| c.cards.plugged.clone());
    if left.is_empty() && state.peek(|c| c.cards.defaults.is_none()) {
        return;
    }
    give_back_defaults(state, &mut Ours::default());
    if let Some(driver) = usbip::Usbip::find() {
        unplug_left_behind(&driver, &left);
    }
    state.edit(|c| c.cards.plugged.clear());
    state.save(true);
}

fn start_keeper(state: &Arc<State>, lines: &Lines) -> Option<Keeper> {
    let s = state.clone();
    let note = move |plugged| {
        s.edit(|c| c.cards.plugged = plugged);
        s.save(true);
    };
    let left = state.peek(|c| c.cards.plugged.clone());
    Some(Keeper::start(Arc::new(usbip::Usbip::find()?), lines.clone(), left, Box::new(note)))
}

/// Undoes what an earlier run left behind, without starting anything. Returns
/// the apps that are closed and so can't be put back yet.
pub fn restore(state: &State) -> Vec<String> {
    devices::init_com();
    unmute_spare(state);
    drop_missing(state);
    clean_cards(state);
    if !state.get().moved.is_empty() {
        if let Ok(routing) = policy::AppRouting::new() {
            let running: Vec<_> = look(&mut HashMap::new(), devices::sessions(false).unwrap_or_default()).into_iter().map(|s| (s.pid, s.path)).collect();
            put_back(state, &routing, &running, |_| false);
        }
    }
    state.save(true);
    state.get().moved.keys().map(|p| exe_of(p)).collect()
}

static STOP: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>> = Mutex::new(None);

pub struct Runtime(Arc<State>);

impl Runtime {
    pub fn start(state: Arc<State>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, s) = (stop.clone(), state.clone());
        let thread = spawn(move || {
            devices::init_com();
            control(&s, &flag);
        });
        *STOP.lock().unwrap() = Some((stop, thread));
        Self(state)
    }

    pub fn stop(self) {
        shut_down(&self.0);
    }
}

/// Stops the mixer, undoes its changes to Windows and saves. Waits for all of it.
pub fn shut_down(state: &State) {
    if let Some((stop, thread)) = STOP.lock().unwrap().take() {
        stop.store(true, Relaxed);
        let _ = thread.join();
    }
    state.save(true);
}

/// Everything the user has to change before the mixer is worth trying again.
fn setup(c: &Config, own: bool) -> (bool, Option<DeviceRef>, Option<DeviceRef>, bool) {
    (c.running, c.devices.output.clone(), c.devices.spare.clone().filter(|_| !own), own)
}

fn control(state: &Arc<State>, stop: &AtomicBool) {
    note!("SiR Audio {} started, build {}", env!("CARGO_PKG_VERSION"), option_env!("SIR_AUDIO_BUILD").unwrap_or("for tests"));
    devices::remember();
    // Left over from a crash or a power cut.
    unmute_spare(state);
    clean_cards(state);
    let routing = policy::AppRouting::new()
        .map_err(|e| format!("This version of Windows won't let apps be moved between outputs ({:#010x}).", e.0));
    if let Err(e) = &routing {
        note!("{e}");
    }
    let mut live: Option<Live> = None;
    let (lines, mut ours) = (Lines::default(), Ours::default());
    let (mut driver, mut driver_file) = (usbip::state(), usbip::stamp());
    note!("Driver for our sound devices: {driver:?}");
    let mut started = setup(&Config::default(), false);
    let (mut backoff, mut here, mut spare_here) = (Backoff::default(), Presence::default(), Presence::default());
    let mut error: Option<String> = None;
    let (mut names, mut listeners) = (HashMap::new(), HashMap::new());
    let (mut recording, mut mic_apps) = (Vec::new(), Vec::new());
    let mut slow = Instant::now() - Duration::from_secs(60);
    let mut other_mixer = false;
    // Lists of all devices and programs take longest and change least.
    let (mut listed_at, mut searched) = (None::<(u32, Instant)>, None::<Instant>);
    let mut icons: HashMap<String, Option<Arc<AppIcon>>> = HashMap::new();
    let mut keeper: Option<(Keeper, Defaults)> = None;
    let (mut homes, mut titles, mut formats) = (Homes::default(), Names::default(), Formats::default());
    let mut shut: BTreeMap<ChannelId, String> = BTreeMap::new();
    let (mut outputs, mut inputs): (Vec<DeviceRef>, Vec<DeviceRef>) = Default::default();
    let mut listed: (Vec<String>, Vec<String>) = Default::default();
    // What is wanted, and since when. A name being typed isn't final yet.
    let mut asked = (Vec::new(), Instant::now());
    let mut cards: Vec<Wanted> = Vec::new();
    let mut cards_since = Instant::now();
    let (mut watch, mut switches) = (Watch::default(), None);
    // Nothing is asked of Windows' sound service while our devices are coming.
    let (mut hush, mut quiet) = (Hush::default(), None::<Instant>);
    let mut behind: HashMap<String, Key> = HashMap::new();
    let (mut arrived, mut looked_at) = (BTreeSet::new(), None);
    let born = Instant::now();
    let (mut ready, mut told_all) = (BTreeSet::new(), false);
    let (mut told_states, mut told_apps) = (BTreeMap::new(), String::new());
    while !stop.load(Relaxed) {
        let c = state.get();
        let round = Instant::now();
        crate::log::set_level(c.logging);
        let own = c.own_devices(&driver);
        // Such a device is gone for all apps, so it can always be found later why.
        let now_switches = [("All of SiR Audio's own sound devices were", c.cards.on), ("SiR Mic was", c.cards.mic), ("SiR Stream was", c.cards.stream)];
        for (new, old) in now_switches.iter().zip(switches.replace(now_switches).unwrap_or(now_switches)) {
            if new.1 != old.1 {
                always!("{} turned {} in the app", new.0, if new.1 { "on" } else { "off" });
            }
        }
        if quiet.is_none() && slow.elapsed() > Duration::from_secs(1) {
            slow = Instant::now();
            drop_missing(state);
            if searched.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
                searched = Some(Instant::now());
                other_mixer = super::process::is_running("SteelSeriesSonar.exe") || super::process::is_running("SteelSeriesGG.exe");
            }
            // Installed, updated or removed while the mixer was open.
            if usbip::stamp() != driver_file {
                (driver, driver_file) = (usbip::state(), usbip::stamp());
                note!("Driver for our sound devices: {driver:?}");
            }
            // Only asks Windows who is recording; the mic itself stays closed.
            recording = look(&mut listeners, devices::sessions(true).unwrap_or_default());
            mic_apps = mic_users(&recording, &c, |id| ours.key(id));
        }
        let changes = devices::changes();
        if quiet.is_none() && listed_at.is_none_or(|(n, t)| (n != changes && t.elapsed() > Duration::from_millis(400)) || t.elapsed() > Duration::from_secs(if devices::settling() { 1 } else { 4 })) {
            listed_at = Some((changes, Instant::now()));
            if let (Ok(o), Ok(i)) = (list_devices(false), list_devices(true)) {
                let mine = c.wanted_cards();
                (outputs, inputs) = (ours.leave_out(o, &mine), ours.leave_out(i, &mine));
                let mut d = c.devices.clone();
                let mut voices = c.params.voices.clone();
                let more = voices.iter_mut().flat_map(|v| &mut v.feeds).filter_map(|f| if let Source::Device(d) = &mut f.from { Some(d) } else { None }).collect();
                if d.relink(&outputs, &inputs, more) {
                    note!("Found a device again that Windows gave a new id");
                    // Unless the user has just chosen something else.
                    state.edit(|now| {
                        if now.devices == c.devices {
                            now.devices = d;
                        }
                        if now.params.voices == c.params.voices {
                            now.params.voices = voices;
                            now.params.tidy();
                        }
                    });
                }
                let now = (outputs.iter().map(|d| d.name.clone()).collect::<Vec<_>>(), inputs.iter().map(|d| d.name.clone()).collect::<Vec<_>>());
                if now != listed {
                    note!("Outputs: {}. Inputs: {}", now.0.join(", "), now.1.join(", "));
                    listed = now;
                }
            }
        }
        let time = Instant::now();
        let there = |d: &Option<DeviceRef>| d.as_ref().is_some_and(|d| outputs.iter().any(|o| o.id == d.id));
        let id = |d: &Option<DeviceRef>| d.as_ref().map(|d| d.id.clone());
        let output_here = here.update(id(&c.devices.output).as_deref(), there(&c.devices.output), time);
        let spare_there = spare_here.update(id(&c.devices.spare).as_deref(), there(&c.devices.spare), time);
        let wanted = c.running && c.device_problem(own).is_none();
        let missing = match () {
            _ if !wanted => None,
            _ if !output_here => c.devices.output.as_ref(),
            _ if !own && !spare_there => c.devices.spare.as_ref(),
            _ => None,
        };
        // Other devices, or another way of working, mean starting over.
        let now_set = setup(&c, own);
        let changed = now_set != started;
        if changed {
            started = now_set;
            error = None;
            backoff.reset();
        }
        if live.is_some() && (!wanted || changed || missing.is_some()) {
            if let (Some(l), Ok(r)) = (live.take(), &routing) {
                note!("Mixer stops: {}", match missing {
                    Some(d) => format!("{} is gone", d.name),
                    None if !c.running => "switched off".into(),
                    None => "the devices were changed".into(),
                });
                l.stop(state, r);
            }
            if missing.is_some() {
                backoff.failed(time);
            }
            // Nobody would hear them now. They are taken again with the start.
            if keeper.is_some() && !changed {
                give_back_defaults(state, &mut ours);
            }
        }
        if let Some(d) = missing {
            error = Some(format!("{} isn't connected or is turned off in Windows. The mixer goes on by itself when it's back.", d.name));
        } else if wanted && live.is_none() && backoff.may_start(time) {
            match routing.as_ref().map_err(Clone::clone).and_then(|_| Live::start(state, &c, lines.clone(), own)) {
                Ok(l) => {
                    let name = |d: &Option<DeviceRef>| d.as_ref().map_or("none".into(), |d| d.name.clone());
                    note!("Mixer starts. You listen on {}; apps play into {}", name(&c.devices.output), if own { "our own devices".into() } else { format!("the spare output, {}", name(&c.devices.spare)) });
                    live = Some(l);
                    error = None;
                    backoff.started(time);
                    if let Some((_, d)) = &mut keeper {
                        d.keeper.retake();
                    }
                }
                Err(e) => {
                    unmute_spare(state);
                    let wait = backoff.failed(time);
                    note!("The mixer couldn't start: {e} Next try in {} s", wait.as_secs());
                    error = Some(e);
                }
            }
        } else if !wanted {
            error = None;
        }
        // Our own devices are there while the mixer is on. They stay through a
        // change of headphones, which starts `live` over.
        let want = if wanted && own { c.wanted_cards() } else { Vec::new() };
        if want != asked.0 {
            asked = (want, time);
        }
        if keeper.is_none() || asked.0.is_empty() || asked.1.elapsed() > Duration::from_millis(1500) {
            if cards != asked.0 {
                cards_since = time;
            }
            cards = asked.0.clone();
        }
        if cards.is_empty() && keeper.is_some() {
            watch = Watch::default();
            give_back_defaults(state, &mut ours);
            keeper = None;
        } else if !cards.is_empty() && live.is_some() && keeper.is_none() {
            // Written down before the first one is plugged in.
            let defaults = Defaults::watch(state);
            keeper = start_keeper(state, &lines).map(|k| (k, defaults));
        }
        let mut field = Field::default();
        let (mut card_states, mut given_up) = (BTreeMap::new(), false);
        let mut returns = HashMap::new();
        let mut progress = None;
        if let Some((k, d)) = &mut keeper {
            k.want(in_order(cards.clone(), c.catch_all));
            card_states = k.states();
            if card_states != told_states {
                detail!("Our devices: {card_states:?}");
                told_states = card_states.clone();
            }
            let on = |key: &Key| card_states.get(key) == Some(&CardState::On);
            // Which ones Windows has by now, from its own list.
            let up = cards.iter().filter(|w| on(&w.0)).count();
            let look = Some((devices::changes(), up));
            let listed: BTreeSet<Key> = if quiet.is_none() && look == looked_at && arrived.len() == cards.len() {
                arrived.clone()
            } else {
                devices::listed().into_iter().filter_map(|(_, device)| {
                    if !behind.contains_key(&device) {
                        behind.insert(device.clone(), usbip::card_of(&device)?);
                    }
                    behind.get(&device).copied()
                }).filter(|key| on(key) && cards.iter().any(|w| w.0 == *key)).collect()
            };
            looked_at = look;
            for w in cards.iter().filter(|w| listed.contains(&w.0) && !arrived.contains(&w.0)) {
                detail!("{} is in Windows' list, {:.2} s after the start", w.1, born.elapsed().as_secs_f32());
            }
            arrived = listed;
            let wanted = cards.iter().filter(|w| !matches!(card_states.get(&w.0), Some(CardState::Failed(_)))).count();
            if hush.keep(up, arrived.len(), wanted, time) {
                if quiet.is_none() {
                    detail!("Waiting for devices, without asking Windows anything");
                    quiet = Some(time);
                }
                {
                    let mut st = state.status.lock().unwrap();
                    (st.outputs, st.inputs) = (outputs.clone(), inputs.clone());
                    st.live = live.as_ref().is_some_and(|l| l.running.load(Relaxed));
                    (st.error, st.driver) = (error.clone(), driver.clone());
                    card_states.iter_mut().filter(|(key, s)| **s == CardState::On && !arrived.contains(key)).for_each(|(_, s)| *s = CardState::Starting);
                    st.progress = (arrived.len() < cards.len()).then_some((arrived.len(), cards.len()));
                    st.cards = card_states;
                }
                sleep(Duration::from_millis(30));
                continue;
            }
            if let Some(t) = quiet.take() {
                detail!("Done waiting after {:.2} s: Windows has {} of {}", t.elapsed().as_secs_f32(), arrived.len(), wanted);
                // What was known is from before.
                devices::changed();
            }
            // Makes sure that new ones are recognised.
            let active: HashSet<String> = devices::active_ids().into_iter().collect();
            for id in &active {
                ours.key(id);
            }
            let ids: BTreeMap<Key, String> = ours.known.iter().filter_map(|(id, key)| Some(((*key)?, id.clone()))).filter(|(key, id)| on(key) && active.contains(id)).collect();
            field.cards = ids.iter().filter_map(|(key, id)| if let Key::Channel(ch) = key { Some((*ch, id.clone())) } else { None }).collect();
            returns = ours.known.iter().filter_map(|(id, key)| if let Some(Key::Return(v)) = key { Some((id.clone(), *v)) } else { None }).collect();
            let playing = live.as_ref().is_some_and(|l| l.running.load(Relaxed));
            // Which were turned off is only of interest if one is missing.
            let mut off = HashSet::new();
            if cards.iter().any(|w| on(&w.0) && !ids.contains_key(&w.0)) {
                off.extend(devices::turned_off().iter().filter_map(|id| ours.key(id)));
            }
            let look = |key: Key| match () {
                _ if ids.contains_key(&key) => Known::There,
                _ if !on(&key) => Known::Busy,
                _ if off.contains(&key) => Known::TurnedOff,
                _ => Known::Gone,
            };
            let title = |key: Key| cards.iter().find(|w| w.0 == key).map_or("A sound device", |w| w.1.as_str());
            for news in watch.round(&cards, look, time) {
                match news {
                    News::Lost(key, before) => {
                        always!("{} is gone from Windows, although it should be there. Plugging it in again{}", title(key), if before > 0 { format!(", for the {}. time", before + 1) } else { String::new() });
                        k.again(key);
                    }
                    News::TurnedOff(key) => always!("{} was turned off in Windows' sound settings, so it stays off", title(key)),
                    News::Back(key, away) => always!("{} is back in Windows after {:.0} s", title(key), away.as_secs_f32()),
                }
            }
            let recent = cards_since.elapsed() < Duration::from_secs(20);
            let coming = |key: Key| (recent || watch.soon_back(key)) && cards.iter().any(|w| w.0 == key) && !ids.contains_key(&key) && !matches!(card_states.get(&key), Some(CardState::Failed(_)));
            for w in cards.iter().filter(|w| ids.contains_key(&w.0)) {
                if ready.insert(w.0) {
                    note!("{} is ready in Windows, {:.1} s after the start", w.1, born.elapsed().as_secs_f32());
                }
            }
            ready.retain(|key| ids.contains_key(key));
            if recent && cards.iter().any(|w| coming(w.0)) {
                progress = Some((ready.len(), cards.len()));
                told_all = false;
            } else if !std::mem::replace(&mut told_all, true) {
                note!("{} of {} sound devices are ready, {:.1} s after the start", ready.len(), cards.len(), born.elapsed().as_secs_f32());
            }
            // Without a channel for new apps, Windows' output stays as it is.
            let take = c.cards.take_defaults && playing;
            let main = c.catch_all.filter(|id| take && cards.iter().any(|w| w.0 == Key::Channel(*id)));
            let (want, coming) = steady::roles(main, take && c.devices.mic.is_some(), &ids, coming);
            let real: Vec<String> = outputs.iter().chain(&inputs).map(|d| d.id.clone()).collect();
            if live.is_some() {
                let up = card_states.values().filter(|s| **s == CardState::On).count();
                d.check(state, &c, &mut ours, up * 100 + ids.len(), &real, &want, coming);
                given_up = want[0].is_some() && d.keeper.given_up();
            }
            // Plugged in, but Windows is still busy with it.
            if recent {
                card_states.iter_mut().filter(|(key, s)| **s == CardState::On && !ids.contains_key(key)).for_each(|(_, s)| *s = CardState::Starting);
            }
            for (key, s) in card_states.iter_mut().filter(|(key, s)| !ids.contains_key(key) && !matches!(s, CardState::Failed(_))) {
                if watch.lost(*key) {
                    *s = CardState::Lost;
                } else if watch.off(*key) {
                    *s = CardState::TurnedOff;
                }
            }
            titles.check(&ours, &cards);
            formats.check(&ids, &cards);
        }
        let [default, calls, default_input, _] = devices::defaults();
        field.default = default;
        if keeper.is_some() {
            field.calls = calls;
            field.follow = field.default.as_ref().and_then(|d| field.channel(d));
        }

        let mut seen = look(&mut names, devices::sessions(false).unwrap_or_default());
        // Voice changers and the like.
        let apart: Vec<Seen> = seen.extract_if(.., |s| s.set_apart(&returns)).collect();
        let mut players: BTreeMap<ChannelId, BTreeSet<String>> = BTreeMap::new();
        for s in seen.iter().chain(&apart) {
            for id in &s.into {
                players.entry(*id).or_default().insert(s.exe.clone());
            }
        }
        let now_shut = feeds::loops(&c.params, &busy(seen.iter().chain(&apart), &recording, |id| ours.key(id)));
        if now_shut != shut {
            for (id, exe) in now_shut.iter().filter(|s| !shut.contains_key(s.0)) {
                note!("{exe} records from a mic that it plays into itself. {} is shut until that changes", Target::Voice(*id).name(&c.params));
            }
            shut = now_shut;
        }
        // One place for all processes of an app.
        let mut places: BTreeMap<String, (BTreeSet<String>, Vec<u32>)> = BTreeMap::new();
        for s in &seen {
            let app = places.entry(s.key()).or_default();
            app.0.extend(s.places.iter().cloned());
            app.1.push(s.pid);
        }
        let mut at = HashMap::new();
        for (exe, (places, pids)) in places {
            let heard = live.as_ref().and_then(|l| {
                let own = || routing.as_ref().is_ok_and(|r| pids.iter().any(|p| r.choice(*p).is_ok_and(|c| c[0].is_some())));
                field.heard(&places, |id| pids.iter().any(|p| l.moves.sent_to(*p, id)), own)
            });
            let home = homes.settle(&c, &exe, heard, time);
            at.insert(exe, home);
        }
        homes.tidy(time);
        let mut stuck = HashSet::new();
        if let Ok(r) = &routing {
            let mut keep = HashSet::new();
            if let Some(l) = &mut live {
                l.sync_cards(if keeper.is_some() { &cards } else { &[] });
                l.sync_devices(state, &c);
                l.sync_feeds(&c, &shut, keeper.is_some());
                l.tell(&c, &at);
                if let Some(spare) = l.spare.clone() {
                    l.sync_apps(state, r, &at, &seen, &spare);
                    stuck.extend(l.taken.iter().filter(|t| t.1.stuck).map(|t| *t.0));
                    keep.extend(seen.iter().filter(|s| at.get(&s.key()).copied().flatten().is_some()).map(|s| s.path.clone()));
                } else {
                    (stuck, keep) = l.direct(state, r, &c, &seen, &at, &field);
                }
            }
            if state.peek(|c| !c.moved.is_empty()) {
                let running: Vec<_> = seen.iter().chain(&apart).map(|s| (s.pid, s.path.clone())).collect();
                put_back(state, r, &running, |path| keep.contains(path));
            }
        }

        let known = icons.len();
        for s in seen.iter().chain(&apart).chain(&recording) {
            icons.entry(s.key()).or_insert_with(|| super::icons::of(&s.path).map(Arc::new));
        }
        let fresh_icons = (icons.len() != known).then(|| Arc::new(icons.clone()));
        let mut apps: Vec<AppInfo> = Vec::new();
        for s in &seen {
            let stuck = stuck.contains(&s.pid);
            match apps.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&s.exe)) {
                Some(a) => {
                    a.playing |= s.playing;
                    a.stuck |= stuck;
                }
                None => apps.push(AppInfo { exe: s.exe.clone(), channel: at.get(&s.key()).copied().flatten(), playing: s.playing, stuck }),
            }
        }
        apps.sort_by_key(|a| a.exe.to_lowercase());
        let look = apps.iter().map(|a| format!("{}{}{} {}", a.exe, if a.playing { " plays" } else { "" }, if a.stuck { " elsewhere" } else { "" }, a.channel.map_or("-".into(), |c| c.to_string()))).collect::<Vec<_>>().join(", ");
        if look != told_apps {
            detail!("Apps and channels: {look}");
            told_apps = look;
        }
        {
            let mut st = state.status.lock().unwrap();
            st.outputs = outputs.clone();
            st.inputs = inputs.clone();
            st.default_output = field.default.clone();
            st.default_input = default_input;
            st.card_ids = ours.known.iter().filter_map(|(id, key)| Some(((*key)?, id.clone()))).collect();
            st.defaults_left = given_up;
            st.apps = apps;
            st.mic_apps = mic_apps.clone();
            st.live = live.as_ref().is_some_and(|l| l.running.load(Relaxed));
            st.error = error.clone();
            st.other_mixer = other_mixer;
            st.driver = driver.clone();
            // Nothing about a card that is only just being asked for.
            st.cards = card_states;
            st.progress = progress;
            st.formats = formats.now.clone();
            st.loops = shut.clone();
            st.voice_players = players;
            if let Some(i) = fresh_icons {
                st.icons = i;
            }
        }
        state.save(false);
        state.shared.deck.tidy();
        state.warm_sounds();
        if round.elapsed() > Duration::from_secs(1) {
            note!("Windows took {:.1} s to answer about its sound devices", round.elapsed().as_secs_f32());
        }
        // More often while devices are coming.
        sleep(Duration::from_millis(if progress.is_some() { 50 } else { 200 }));
    }
    if let (Some(l), Ok(r)) = (live, &routing) {
        l.stop(state, r);
    }
    if keeper.is_some() {
        give_back_defaults(state, &mut ours);
        drop(keeper);
    }
    note!("SiR Audio closed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::GAME;

    /// The whole loop with the mixer switched off: it asks Windows everything
    /// it always asks, and changes and opens nothing.
    #[test]
    fn hundreds_of_quick_starts_and_stops() {
        let lanes: Vec<_> = (0..4u64).map(|lane| spawn(move || {
            for i in 0..75 {
                let state = State::new(Config { running: false, ..Default::default() }, None);
                let stop = Arc::new(AtomicBool::new(false));
                let (s, flag) = (state.clone(), stop.clone());
                let mixer = spawn(move || {
                    devices::init_com();
                    control(&s, &flag);
                });
                sleep(Duration::from_millis((lane * 13 + i * 7) % 60));
                stop.store(true, Relaxed);
                mixer.join().unwrap();
                assert!(!state.status.lock().unwrap().live);
            }
        })).collect();
        lanes.into_iter().for_each(|l| l.join().unwrap());
    }

    #[test]
    fn apps_using_the_mic_are_listed_once() {
        let mut c = Config::default();
        c.devices.mic = Some(DeviceRef { id: "real".into(), name: "Mic".into() });
        let app = |pid, exe: &str, open: &[&str], active: &[&str]| Seen {
            pid,
            exe: exe.into(),
            path: exe.into(),
            playing: !active.is_empty(),
            places: active.iter().map(|s| s.to_string()).collect(),
            open: open.iter().map(|s| s.to_string()).collect(),
            into: BTreeSet::new(),
        };
        let seen = [
            app(1, "obs64.exe", &["real"], &["real"]),
            app(2, "Discord.exe", &["ours", "real"], &["ours"]),
            app(3, "discord.exe", &["real"], &[]),
            app(4, "other.exe", &["webcam"], &["webcam"]),
            app(5, "idle.exe", &["ours"], &[]),
        ];
        let list = |s: &[Seen]| mic_users(s, &c, |id| (id == "ours").then_some(Key::Mic));
        let found = list(&seen);
        let short: Vec<_> = found.iter().map(|a| (a.exe.as_str(), a.active, a.direct)).collect();
        assert_eq!(short, [("Discord.exe", true, false), ("idle.exe", false, false), ("obs64.exe", true, true)]);
        let mut turned = seen;
        turned.reverse();
        assert_eq!(list(&turned).iter().map(|a| (a.active, a.direct)).collect::<Vec<_>>(), [(true, false), (false, false), (true, true)]);
    }

    /// The Steam case from start to end: silent sessions on all of our devices,
    /// listed in any order, and Game as the Windows default.
    #[test]
    fn an_app_with_a_session_on_every_device_keeps_its_channel() {
        let card = |id: ChannelId| (id, format!("card {id}"));
        let field = Field { cards: (0..4).map(card).collect(), default: Some("card 0".into()), calls: Some("card 1".into()), follow: Some(GAME) };
        let (c, mut homes, t) = (Config::default(), Homes::default(), Instant::now());
        for i in 0..2000u64 {
            // Playing somewhere for a moment now and then.
            let places: BTreeSet<String> = if i % 40 == 7 { [format!("card {}", i / 40 % 4)].into() } else { BTreeSet::new() };
            let heard = field.heard(&places, |_| false, || false);
            assert_eq!(homes.settle(&c, "steam.exe", heard, t + Duration::from_millis(200 * i)), Some(GAME));
        }
        // A game whose voice chat plays on the device for calls is no chat app.
        assert_eq!(field.heard(&["card 1".to_string()].into(), |_| false, || false), None);
        assert!(field.fine("card 1", "card 0", false, false));
        // Discord on the default device belongs somewhere else.
        assert!(!field.fine("card 0", "card 1", false, false));
        assert!(!field.fine("phones", "card 1", false, false));
        // A saved choice holds for every part of the app.
        assert!(!field.fine("card 1", "card 0", true, false));
    }

    #[test]
    fn our_own_devices_are_never_offered() {
        let dev = |id: &str, name: &str| DeviceInfo { id: id.into(), name: name.into() };
        let mut ours = Ours { known: HashMap::from([("a".to_string(), Some(Key::Channel(GAME)))]), looked: Some(Instant::now()) };
        let cards = [(Key::Channel(GAME), "SiR Game".to_string(), Format::default()), (Key::Mic, "SiR Mic".to_string(), Format::default())];
        let list = vec![
            dev("a", "Renamed in Windows"),
            // Too new for Windows to have told us what they are.
            dev("b", "Speakers (SiR Game)"),
            dev("c", "Microphone (3- SiR Mic)"),
            dev("d", "Speakers (USB Audio Device)"),
            dev("e", "Speakers (SiR Gamer)"),
        ];
        let left: Vec<_> = ours.leave_out(list, &cards).into_iter().map(|d| d.id).collect();
        assert_eq!(left, ["d", "e"]);
    }
}

//! Connects the mixer engine to Windows: finds apps, moves them to the spare
//! output, captures them, and plays the result.
//!
//! Threads: one control loop, one audio loop, and one small loop per captured
//! app and per extra device. Audio crosses between them only through `ring`.
use super::process::{parents, ProcessRef};
use super::{devices, policy, stream::*, usbip};
use crate::cards::{CardState, unplug_left_behind, Keeper, Key, Lines};
use crate::config::*;
use crate::dsp::ring::{self, Reader, Writer};
use crate::dsp::whine::WhineFilter;
use crate::engine::Engine;
use crate::params::ChannelId;
use crate::routing::capture_roots;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

/// Frames kept between a capture thread and the mixer (15 ms).
const BUFFER: usize = 720;

/// A thread that ends when this is dropped.
struct Worker(Arc<AtomicBool>);

impl Worker {
    /// Runs `body` until told to stop, restarting it if a device goes away.
    fn new(mut body: impl FnMut(&AtomicBool) -> Res<()> + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        spawn(move || {
            devices::init_com();
            boost_priority();
            while !flag.load(Relaxed) {
                if body(&flag).is_err() {
                    sleep(Duration::from_millis(400));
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

fn capture_worker(mut open: impl FnMut() -> Res<Capture> + Send + 'static, mut to: Writer) -> Worker {
    Worker::new(move |stop| {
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

fn render_worker(id: String, mut from: Reader) -> Worker {
    Worker::new(move |stop| {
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

/// The whine has to go before the ring, which bends its pitch.
fn mic_worker(state: Arc<State>, id: String, mut to: Writer) -> Worker {
    Worker::new(move |stop| {
        let shared = &state.shared;
        let mut cap = Capture::input(Some(&id))?;
        let (mut buf, mut filter) = (Vec::new(), WhineFilter::default());
        while !stop.load(Relaxed) {
            buf.clear();
            cap.read(&mut buf, 100)?;
            if shared.dewhine.load(Relaxed) {
                filter.process(&mut buf);
                shared.whine.store(filter.level().to_bits(), Relaxed);
            } else {
                shared.whine.store(0, Relaxed);
            }
            to.push(&buf);
        }
        shared.whine.store(0, Relaxed);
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
    Mic(Option<Reader>),
    MicOut(Option<Writer>),
    StreamOut(Option<Writer>),
}

/// The audio loop: the listening device sets the pace for everything.
fn mixer_worker(state: Arc<State>, id: String, patches: mpsc::Receiver<Patch>, live: Arc<AtomicBool>) -> Worker {
    let mut engine = Engine::new(state.shared.clone());
    let mut apps: Vec<(u32, Arc<AtomicU32>, Reader)> = Vec::new();
    let mut cards: Vec<(ChannelId, Reader)> = Vec::new();
    let (mut mic, mut mic_out, mut stream_out) = (None::<Reader>, None::<Writer>, None::<Writer>);
    let (mut mic_card, mut stream_card) = (None::<Writer>, None::<Writer>);
    Worker::new(move |stop| {
        live.store(false, Relaxed);
        let mut out = Render::new(Some(&id))?;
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
            engine.process();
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
    capture: Option<Worker>,
    stuck: bool,
}

struct Live {
    spare: String,
    mixer: Worker,
    patches: mpsc::Sender<Patch>,
    running: Arc<AtomicBool>,
    taken: HashMap<u32, Taken>,
    mic: Option<(String, Worker)>,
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
    places: HashSet<String>,
    /// Outputs it has open, playing or not.
    open: HashSet<String>,
    /// The channel whose own device this app chose to play into.
    card: Option<ChannelId>,
}

impl Seen {
    /// Finds out whether the app is on one of our devices by choice, rather
    /// than because that device happens to be the Windows default.
    fn find_card(&mut self, ours: &mut Ours, routing: &policy::AppRouting, c: &Config, default: Option<&str>) {
        let places = if self.places.is_empty() { &self.open } else { &self.places };
        self.card = places.iter().find_map(|p| {
            let Some(Key::Channel(id)) = ours.key(p) else { return None };
            let by_default = default == Some(p) && routing.choice(self.pid).is_ok_and(|c| c[0].is_none());
            (!by_default && c.stays_on_card(&self.exe, id)).then_some(id)
        });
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
        let wait = if self.known.contains_key(id) { 5000 } else { 200 };
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(wait)) {
            self.looked = Some(Instant::now());
            self.known = [false, true].into_iter().flat_map(devices::hardware_ids).map(|(id, device)| (id, usbip::card_of(&device))).collect();
        }
        self.known.get(id).copied().flatten()
    }

    /// Leaves ours out. The mixer listening to itself would howl, so the name
    /// counts too.
    fn leave_out(&mut self, list: Vec<DeviceInfo>, cards: &[(Key, String)]) -> Vec<DeviceRef> {
        let named = |name: &str| cards.iter().any(|c| name.ends_with(&format!("({})", c.1)) || name.ends_with(&format!("- {})", c.1)));
        list.into_iter().filter(|d| self.key(&d.id).is_none() && !named(&d.name)).map(|d| DeviceRef { id: d.id, name: d.name }).collect()
    }
}

fn exe_of(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_string()
}

/// Processes that hold audio sessions, with names looked up once.
fn look(names: &mut HashMap<u32, (u64, String)>) -> Vec<Seen> {
    let mut by_pid: HashMap<u32, Seen> = HashMap::new();
    let me = std::process::id();
    for s in devices::sessions().unwrap_or_default() {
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
            by_pid.insert(s.pid, Seen { pid: s.pid, exe: exe_of(&path), path, playing: false, places: HashSet::new(), open: HashSet::new(), card: None });
        }
        let seen = by_pid.get_mut(&s.pid).unwrap();
        seen.open.insert(s.device.clone());
        if s.active {
            seen.playing = true;
            seen.places.insert(s.device);
        }
    }
    names.retain(|pid, _| by_pid.contains_key(pid));
    by_pid.into_values().collect()
}

impl Live {
    fn start(state: &Arc<State>, c: &Config, lines: Lines) -> Result<Self, String> {
        let (Some(output), Some(spare)) = (&c.devices.output, &c.devices.spare) else {
            return Err("Choose your devices in Settings first.".into());
        };
        let was_muted = devices::endpoint_muted(&spare.id).map_err(|_| format!("{} isn't connected.", spare.name))?;
        // Written down first, so that a crash can always be undone.
        state.edit(|c| {
            c.undo = Some(Undo { spare_id: spare.id.clone(), spare_was_muted: was_muted });
        });
        state.save(true);
        devices::set_endpoint_mute(&spare.id, true).map_err(|e| format!("Couldn't mute {}: {e}", spare.name))?;
        let (patches, rx) = mpsc::channel();
        let running = Arc::new(AtomicBool::new(false));
        Ok(Self {
            spare: spare.id.clone(),
            mixer: mixer_worker(state.clone(), output.id.clone(), rx, running.clone()),
            patches,
            running,
            taken: HashMap::new(),
            mic: None,
            mic_out: None,
            stream_out: None,
            lines,
            cards: HashSet::new(),
        })
    }

    /// Connects our own devices to the audio loop.
    fn sync_cards(&mut self, wanted: &[(Key, String)]) {
        let want: HashSet<Key> = wanted.iter().map(|w| w.0).collect();
        for key in self.cards.symmetric_difference(&want) {
            let line = self.lines.get(*key);
            let on = want.contains(key);
            if !on {
                line.disconnect();
            }
            let _ = self.patches.send(match key {
                Key::Channel(id) if on => Patch::Card(*id, line.played()),
                Key::Channel(id) => Patch::RemoveCard(*id),
                Key::Mic => Patch::MicCard(on.then(|| line.recorded())),
                Key::Stream => Patch::StreamCard(on.then(|| line.recorded())),
            });
        }
        self.cards = want;
    }

    fn sync_devices(&mut self, state: &Arc<State>, c: &Config) {
        let want = |d: &Option<DeviceRef>| d.as_ref().map(|d| d.id.clone());
        let id = want(&c.devices.mic);
        if self.mic.as_ref().map(|m| &m.0) != id.as_ref() {
            self.mic = id.map(|id| {
                let (w, r) = ring::pair(BUFFER);
                let _ = self.patches.send(Patch::Mic(Some(r)));
                (id.clone(), mic_worker(state.clone(), id, w))
            });
            if self.mic.is_none() {
                let _ = self.patches.send(Patch::Mic(None));
            }
        }
        let outs: [(_, _, fn(Option<Writer>) -> Patch); 2] = [
            (&mut self.mic_out, want(&c.devices.mic_out), Patch::MicOut),
            (&mut self.stream_out, want(&c.devices.stream_out), Patch::StreamOut),
        ];
        for (slot, id, patch) in outs {
            if slot.as_ref().map(|m| &m.0) == id.as_ref() {
                continue;
            }
            *slot = id.map(|id| {
                let (w, r) = ring::pair(BUFFER);
                let _ = self.patches.send(patch(Some(w)));
                (id.clone(), render_worker(id, r))
            });
            if slot.is_none() {
                let _ = self.patches.send(patch(None));
            }
        }
    }

    fn release(&mut self, pid: u32) {
        if self.taken.remove(&pid).is_some() {
            let _ = self.patches.send(Patch::RemoveApp(pid));
        }
    }

    fn sync_apps(&mut self, state: &State, routing: &policy::AppRouting, c: &Config, seen: &[Seen]) {
        let now = Instant::now();
        for s in seen {
            if s.card.is_some() {
                self.release(s.pid);
                // Chosen in Windows since we moved it: that choice now stands.
                let moved = c.moved.contains_key(&s.path);
                if moved && routing.choice(s.pid).is_ok_and(|now| now[0].as_deref() != Some(&self.spare)) {
                    state.edit(|c| c.moved.remove(&s.path));
                }
                continue;
            }
            let Some(channel) = c.channel_for(&s.exe) else {
                self.release(s.pid);
                continue;
            };
            let fresh = self.taken.get(&s.pid).is_none_or(|t| !t.process.running());
            if fresh {
                self.release(s.pid);
                let Some(process) = ProcessRef::open(s.pid) else { continue };
                send_to_spare(state, routing, s, &self.spare);
                self.taken.insert(s.pid, Taken {
                    process,
                    exe: s.exe.clone(),
                    channel: Arc::new(AtomicU32::new(channel)),
                    since: now,
                    last_seen: now,
                    last_try: now,
                    capture: None,
                    stuck: false,
                });
            }
            let t = self.taken.get_mut(&s.pid).unwrap();
            t.last_seen = now;
            t.channel.store(channel, Relaxed);
            // Still heard on a normal output: Windows hasn't moved it, or the
            // app insists on its own choice. Capturing it would play it twice.
            let elsewhere = s.places.iter().any(|p| *p != self.spare);
            if elsewhere && now - t.last_try > Duration::from_secs(2) {
                send_to_spare(state, routing, s, &self.spare);
                t.last_try = now;
            }
            t.stuck = elsewhere && now - t.since > Duration::from_secs(3);
            if !elsewhere {
                t.since = now;
            }
        }
        // Sessions vanish briefly while an app changes track, so wait a little.
        let gone: Vec<u32> = self.taken.iter()
            .filter(|(_, t)| !t.process.running() || now - t.last_seen > Duration::from_secs(20))
            .map(|(p, _)| *p).collect();
        for pid in gone {
            self.release(pid);
        }

        let elsewhere: HashSet<u32> = seen.iter().filter(|s| s.places.iter().any(|p| *p != self.spare)).map(|s| s.pid).collect();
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
                t.capture = Some(capture_worker(move || Capture::process(id), w));
            } else if !want && t.capture.take().is_some() {
                let _ = self.patches.send(Patch::RemoveApp(*pid));
            }
        }
    }

    fn stop(mut self, state: &State, routing: &policy::AppRouting) {
        self.sync_cards(&[]);
        let mut running: Vec<(u32, String)> = self.taken.iter()
            .filter(|(_, t)| t.process.running())
            .filter_map(|(pid, t)| Some((*pid, t.process.path()?))).collect();
        running.extend(look(&mut HashMap::new()).into_iter().filter(|s| !self.taken.contains_key(&s.pid)).map(|s| (s.pid, s.path)));
        put_back(state, routing, &running, |_| false);
        unmute_spare(state);
        drop(self.mixer);
    }
}

/// Moves an app, after writing down what it used before.
fn send_to_spare(state: &State, routing: &policy::AppRouting, s: &Seen, spare: &str) {
    if !state.get().moved.contains_key(&s.path) {
        // Without knowing the old choice there would be no way back.
        let Ok(before) = routing.choice(s.pid) else { return };
        state.edit(|c| c.moved.insert(s.path.clone(), before));
        state.save(true);
    }
    let _ = routing.set(s.pid, Some(spare));
}

/// Gives running apps their old output again, except those to `keep`. The rest
/// stay on the list, because Windows refuses to change apps that are closed.
fn put_back(state: &State, routing: &policy::AppRouting, running: &[(u32, String)], keep: impl Fn(&str) -> bool) {
    for (path, before) in state.get().moved {
        if keep(&exe_of(&path)) {
            continue;
        }
        let mut done = false;
        for (pid, _) in running.iter().filter(|r| r.1 == path) {
            done |= routing.restore(*pid, &before);
        }
        if done {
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

/// Keeps Windows' default devices as they were. Windows likes to switch to a
/// device that has just been plugged in, and ours are plugged in at every start.
struct Defaults {
    /// When one of ours last came or went.
    changed: Instant,
    on: usize,
}

impl Defaults {
    fn watch(state: &State) -> Self {
        // After a crash the ones written down then are the right ones.
        state.edit(|c| {
            c.cards.defaults.get_or_insert_with(devices::defaults);
        });
        state.save(true);
        Self { changed: Instant::now(), on: 0 }
    }

    /// Call often. `on` is how many of ours are plugged in.
    fn check(&mut self, state: &State, ours: &mut Ours, on: usize) {
        if on != self.on {
            (self.on, self.changed) = (on, Instant::now());
        }
        // Later than this it was the user, in Windows' own settings.
        let settling = self.changed.elapsed() < Duration::from_secs(15);
        let Some(before) = state.peek(|c| c.cards.defaults.clone()) else { return };
        let now = devices::defaults();
        let is_ours = now.each_ref().map(|d| d.as_ref().is_some_and(|id| ours.key(id).is_some()));
        let chosen = state.peek(|c| c.cards.chosen.clone());
        let (keep, back) = judge(&before, now, is_ours, settling, &chosen);
        for i in back {
            let _ = policy::restore_default(before[i].as_ref().unwrap(), i % 2 == 1);
        }
        if keep != before {
            state.edit(|c| c.cards.defaults = Some(keep));
        }
    }
}

/// The defaults to remember, and which of them to put back now.
fn judge(before: &DefaultDevices, now: DefaultDevices, ours: [bool; 4], settling: bool, chosen: &BTreeSet<String>) -> (DefaultDevices, Vec<usize>) {
    let (mut keep, mut back) = (before.clone(), Vec::new());
    for (i, now) in now.into_iter().enumerate() {
        if !ours[i] {
            keep[i] = now;
        } else if settling && before[i].is_some() && now.is_some_and(|id| !chosen.contains(&id)) {
            back.push(i);
        }
    }
    (keep, back)
}

/// Before ours go: whatever they are the default for goes back to what it was.
fn give_back_defaults(state: &State, ours: &mut Ours) {
    let Some(before) = state.peek(|c| c.cards.defaults.clone()) else { return };
    for (i, now) in devices::defaults().into_iter().enumerate() {
        if let (Some(b), true) = (&before[i], now.is_some_and(|id| ours.key(&id).is_some())) {
            let _ = policy::restore_default(b, i % 2 == 1);
        }
    }
    state.edit(|c| {
        c.cards.defaults = None;
        c.cards.chosen.clear();
    });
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
    Some(Keeper::start(Box::new(usbip::Usbip::find()?), lines.clone(), left, Box::new(note)))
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
            let running: Vec<_> = look(&mut HashMap::new()).into_iter().map(|s| (s.pid, s.path)).collect();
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

fn control(state: &Arc<State>, stop: &AtomicBool) {
    // Left over from a crash or a power cut.
    unmute_spare(state);
    clean_cards(state);
    let routing = policy::AppRouting::new()
        .map_err(|e| format!("This version of Windows won't let apps be moved between outputs ({:#010x}).", e.0));
    let mut live: Option<Live> = None;
    let mut started_with = Devices::default();
    let mut names = HashMap::new();
    let mut error = None;
    let mut retry = Instant::now();
    let mut slow = Instant::now() - Duration::from_secs(60);
    let mut other_mixer = false;
    let mut spare_lost = false;
    let mut icons: HashMap<String, Option<Arc<AppIcon>>> = HashMap::new();
    let mut speakers = (None, false);
    let (lines, mut ours) = (Lines::default(), Ours::default());
    let mut keeper: Option<(Keeper, Defaults)> = None;
    let (mut driver, mut driver_file) = (usbip::state(), usbip::stamp());
    let mut default = devices::default_id(false);
    // What is wanted, and since when. A name being typed isn't final yet.
    let mut asked = (Vec::new(), Instant::now());
    let mut cards = Vec::new();
    while !stop.load(Relaxed) {
        let c = state.get();
        // A different output or spare means starting over.
        let moved = c.devices.output != started_with.output || c.devices.spare != started_with.spare;
        let wanted = c.running && c.device_problem().is_none();
        // Without the spare output the apps would play past the mixer.
        if live.is_some() && (!wanted || moved || std::mem::take(&mut spare_lost)) {
            if let (Some(l), Ok(r)) = (live.take(), &routing) {
                l.stop(state, r);
            }
        }
        if !c.running || moved {
            error = None;
            retry = Instant::now();
        }
        if wanted && live.is_none() && Instant::now() >= retry {
            started_with = c.devices.clone();
            match routing.as_ref().map_err(Clone::clone).and_then(|_| Live::start(state, &c, lines.clone())) {
                Ok(l) => {
                    live = Some(l);
                    error = None;
                }
                Err(e) => {
                    unmute_spare(state);
                    error = Some(e);
                    retry = Instant::now() + Duration::from_secs(3);
                }
            }
        }
        // Our own devices are there while the mixer is on. They stay through a
        // change of headphones, which starts `live` over.
        let want = if wanted && driver == DriverState::Ready { c.wanted_cards() } else { Vec::new() };
        if want != asked.0 {
            asked = (want, Instant::now());
        }
        if keeper.is_none() || asked.0.is_empty() || asked.1.elapsed() > Duration::from_millis(1500) {
            cards = asked.0.clone();
        }
        if cards.is_empty() && keeper.is_some() {
            give_back_defaults(state, &mut ours);
            keeper = None;
        } else if !cards.is_empty() && live.is_some() && keeper.is_none() {
            // Written down before the first one is plugged in.
            let defaults = Defaults::watch(state);
            keeper = start_keeper(state, &lines).map(|k| (k, defaults));
        }
        let mut card_states = BTreeMap::new();
        if let Some((k, d)) = &mut keeper {
            k.want(cards.clone());
            card_states = k.states();
            d.check(state, &mut ours, card_states.values().filter(|s| **s == CardState::On).count());
        }
        let mut seen = look(&mut names);
        if let Ok(r) = &routing {
            if keeper.is_some() {
                seen.iter_mut().for_each(|s| s.find_card(&mut ours, r, &c, default.as_deref()));
            }
            if let Some(l) = &mut live {
                l.sync_cards(if keeper.is_some() { &cards } else { &[] });
                l.sync_devices(state, &c);
                l.sync_apps(state, r, &c, &seen);
            }
            if !c.moved.is_empty() {
                let running: Vec<_> = seen.iter().map(|s| (s.pid, s.path.clone())).collect();
                put_back(state, r, &running, |exe| live.is_some() && c.channel_for(exe).is_some());
            }
        }

        let known = icons.len();
        for s in &seen {
            icons.entry(s.exe.to_lowercase()).or_insert_with(|| super::icons::of(&s.path).map(Arc::new));
        }
        let fresh_icons = (icons.len() != known).then(|| Arc::new(icons.clone()));
        let output = c.devices.output.as_ref().map(|o| o.id.clone());
        if speakers.0 != output {
            speakers = (output.clone(), output.is_some_and(|id| devices::is_speakers(&id)));
        }
        let mut apps: Vec<AppInfo> = Vec::new();
        for s in &seen {
            let stuck = live.as_ref().and_then(|l| l.taken.get(&s.pid)).is_some_and(|t| t.stuck && t.exe == s.exe);
            match apps.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&s.exe)) {
                Some(a) => {
                    a.playing |= s.playing;
                    a.stuck |= stuck;
                }
                None => apps.push(AppInfo { exe: s.exe.clone(), channel: s.card.or_else(|| c.channel_for(&s.exe)), playing: s.playing, stuck }),
            }
        }
        apps.sort_by_key(|a| a.exe.to_lowercase());
        if slow.elapsed() > Duration::from_secs(2) {
            slow = Instant::now();
            drop_missing(state);
            other_mixer = super::process::is_running("SteelSeriesSonar.exe") || super::process::is_running("SteelSeriesGG.exe");
            let (outs, ins) = (list_devices(false), list_devices(true));
            default = devices::default_id(false);
            // Installed, updated or removed while the mixer was open.
            if usbip::stamp() != driver_file {
                (driver, driver_file) = (usbip::state(), usbip::stamp());
            }
            let names = c.wanted_cards();
            let mut st = state.status.lock().unwrap();
            if let (Ok(o), Ok(i)) = (outs, ins) {
                st.outputs = ours.leave_out(o, &names);
                st.inputs = ours.leave_out(i, &names);
                let mut d = c.devices.clone();
                if d.relink(&st.outputs, &st.inputs) {
                    // Unless the user has just chosen something else.
                    state.edit(|now| if now.devices == c.devices { now.devices = d });
                }
                let here = |d: &Option<DeviceRef>| d.as_ref().is_none_or(|d| st.outputs.iter().any(|o| o.id == d.id));
                spare_lost = !here(&started_with.spare);
            }
            st.default_output = default.clone();
            st.default_input = devices::default_id(true);
            st.card_ids = ours.known.iter().filter_map(|(id, key)| Some(((*key)?, id.clone()))).collect();
        }
        {
            let mut st = state.status.lock().unwrap();
            st.apps = apps;
            st.live = live.as_ref().is_some_and(|l| l.running.load(Relaxed));
            st.error = error.clone();
            st.other_mixer = other_mixer;
            st.speakers = speakers.1;
            st.driver = driver.clone();
            // Nothing about a card that is only just being asked for.
            st.cards = card_states;
            if let Some(i) = fresh_icons {
                st.icons = i;
            }
        }
        state.save(false);
        sleep(Duration::from_millis(200));
    }
    if let (Some(l), Ok(r)) = (live, &routing) {
        l.stop(state, r);
    }
    if keeper.is_some() {
        give_back_defaults(state, &mut ours);
        drop(keeper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::GAME;

    fn ids(d: [&str; 4]) -> DefaultDevices {
        d.map(|d| Some(d.to_string()))
    }

    #[test]
    fn windows_switching_to_a_new_card_by_itself_is_undone() {
        let before = ids(["phones", "phones", "mic", "mic"]);
        let none = BTreeSet::new();
        // Windows took "SiR Game" for sound and "SiR Mic" for calls.
        let now = ids(["game", "phones", "mic", "sir mic"]);
        let ours = [true, false, false, true];
        assert_eq!(judge(&before, now.clone(), ours, true, &none), (before.clone(), vec![0, 3]));
        // Much later it can only have been the user, and stays.
        assert_eq!(judge(&before, now.clone(), ours, false, &none), (before.clone(), vec![]));
        // So does what they chose with our button.
        let chosen = BTreeSet::from(["game".to_string()]);
        assert_eq!(judge(&before, now, ours, true, &chosen).1, [3]);
        // Another ordinary device is the new one to go back to.
        let (keep, back) = judge(&before, ids(["speakers", "phones", "mic", "mic"]), [false; 4], true, &none);
        assert_eq!((keep, back), (ids(["speakers", "phones", "mic", "mic"]), vec![]));
    }

    #[test]
    fn our_own_devices_are_never_offered() {
        let dev = |id: &str, name: &str| DeviceInfo { id: id.into(), name: name.into() };
        let mut ours = Ours { known: HashMap::from([("a".to_string(), Some(Key::Channel(GAME)))]), looked: Some(Instant::now()) };
        let cards = [(Key::Channel(GAME), "SiR Game".to_string()), (Key::Mic, "SiR Mic".to_string())];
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

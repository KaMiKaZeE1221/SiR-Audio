//! SiR Audio's own sound devices: "SiR Game", "SiR Mic" and so on.
//!
//! Each one is a USB sound card that exists only in software. This module plays
//! the part of the USB port, on 127.0.0.1; the separately installed usbip-win2
//! driver plugs the cards into Windows, which then uses its own USB sound
//! driver for them. Without that driver nothing here runs.
use crate::dsp::resample::Resampler;
use crate::dsp::ring::{self, Reader, Writer};
pub use crate::format::Format;
use crate::format::Shaped;
use crate::params::ChannelId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use usbip_audio::uac2::{Uac2Config, Uac2Device, Uac2Streams};
use usbip_audio::{MonotonicClock, Server};

/// The USB vendor and product id of our cards, set in `.cargo/config.toml`.
/// The serial number is what sets them apart from each other.
const USB_ID: (u16, u16) = usb_id(env!("SIR_AUDIO_USB_ID"));
/// What every serial number starts with. The id is shared by many makers'
/// devices, and its rules tell them apart by this: an Internet domain and a
/// colon, always compared from the first character up to the colon.
const OWNER: &str = owner(env!("SIR_AUDIO_USB_OWNER"));
/// Ids that earlier builds used, with serial numbers that had no owner. Never
/// given to a card again, but still recognised, so that one left over from an
/// update isn't taken for a real sound card. Up to 0.7.0 it was one of
/// pid.codes' ids for private tests.
/// Nothing else has to move to a new id: channels, apps and defaults are saved
/// by channel and app, never by the Windows id of a card.
const EARLIER_IDS: [(u16, u16); 1] = [(0x1209, 0x000A)];

/// "1209:000A", checked while compiling.
const fn usb_id(text: &str) -> (u16, u16) {
    let t = text.as_bytes();
    assert!(t.len() == 9 && t[4] == b':', "SIR_AUDIO_USB_ID must look like 1209:000A");
    let mut parts = [0u16; 2];
    let mut i = 0;
    while i < 9 {
        if i != 4 {
            let digit = match t[i] {
                c @ b'0'..=b'9' => c - b'0',
                c @ b'A'..=b'F' => c - b'A' + 10,
                c @ b'a'..=b'f' => c - b'a' + 10,
                _ => panic!("SIR_AUDIO_USB_ID must be hexadecimal"),
            };
            parts[i / 5] = parts[i / 5] << 4 | digit as u16;
        }
        i += 1;
    }
    (parts[0], parts[1])
}

/// "example.org:", checked while compiling. Windows makes the serial number part
/// of the device's id, where spaces, commas, backslashes and anything beyond
/// ASCII aren't allowed.
const fn owner(text: &'static str) -> &'static str {
    let t = text.as_bytes();
    assert!(t.len() > 4 && t.len() <= 80 && t[t.len() - 1] == b':', "SIR_AUDIO_USB_OWNER must look like example.org:");
    let (mut i, mut dots) = (0, 0);
    while i + 1 < t.len() {
        assert!(matches!(t[i], b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.'), "SIR_AUDIO_USB_OWNER must be a domain in small letters");
        dots += (t[i] == b'.') as usize;
        i += 1;
    }
    assert!(dots > 0, "SIR_AUDIO_USB_OWNER must be a whole domain");
    text
}

/// How Windows names a USB device with this id.
fn hardware(id: (u16, u16)) -> String {
    format!(r"USB\VID_{:04X}&PID_{:04X}\", id.0, id.1)
}
/// Frames kept between a card and the mixer (20 ms). Windows delivers in lumps.
const BUFFER: usize = 960;
/// How long to leave a card alone after it failed.
const RETRY: Duration = Duration::from_secs(30);
/// Time between two cards. Windows' sound service needs about 80 ms for a new
/// device. When the next one is there before it is done with the last, it sleeps
/// for 4 seconds, and that over and over: 8 devices at once took 13 to 29 seconds.
/// From 100 ms apart that never happened. The rest is for slower PCs.
const APART: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 200 });
/// How long the others wait for one that the driver doesn't answer about.
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 1000 });

/// What a card is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Key {
    Channel(ChannelId),
    Mic,
    Stream,
    /// An added mic.
    Voice(ChannelId),
    /// The output that goes into it.
    Return(ChannelId),
}

/// A card as it should be: what for, its name and its quality.
pub type Wanted = (Key, String, Format);

impl Key {
    /// Windows records from these and plays to the others.
    pub fn records(self) -> bool {
        !matches!(self, Self::Channel(_) | Self::Return(_))
    }

    /// Windows keeps a device's settings, and its name, by serial number. The
    /// same channel under the same name is always the same device; a new name
    /// makes a new one, so Windows can't go on showing the old name.
    ///
    /// It says nothing about the PC or its user, so two PCs can have the same
    /// ones: the cards never leave the PC they are on.
    ///
    /// The quality isn't part of it: changing that must not make a new device.
    ///
    /// The leading "2" belongs to the names: up to 0.3.1 the main name was
    /// "Speakers", and Windows would have kept it under the old serial numbers.
    fn serial(self, name: &str) -> String {
        let hash = std::iter::once(b'2').chain(name.bytes()).fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
        let (kind, id) = match self {
            Self::Channel(id) => ('C', id),
            Self::Mic => ('M', 0),
            Self::Stream => ('S', 0),
            Self::Voice(id) => ('V', id),
            Self::Return(id) => ('R', id),
        };
        format!("{OWNER}SIR{kind}{id:08X}{hash:08X}")
    }

    /// The reverse, from the device id Windows gives a card.
    pub fn from_device_id(id: &str) -> Option<Self> {
        let id = id.to_ascii_uppercase();
        let own = |id: &str| id.strip_prefix(&hardware(USB_ID))?.strip_prefix(&OWNER.to_ascii_uppercase()).map(String::from);
        let serial = own(&id).or_else(|| EARLIER_IDS.iter().find_map(|i| id.strip_prefix(&hardware(*i)).map(String::from)))?;
        let number = u32::from_str_radix(serial.get(4..12)?, 16).ok()?;
        match serial.get(..4)? {
            "SIRC" => Some(Self::Channel(number)),
            "SIRM" => Some(Self::Mic),
            "SIRS" => Some(Self::Stream),
            "SIRV" => Some(Self::Voice(number)),
            "SIRR" => Some(Self::Return(number)),
            _ => None,
        }
    }
}

/// Where a card's sound meets the mixer's. Outlives the card, so renaming or
/// unplugging one doesn't disturb the mixer.
#[derive(Default)]
pub struct Line {
    to_mixer: Mutex<Option<Writer>>,
    from_mixer: Mutex<Option<(Reader, Vec<f32>)>>,
}

/// One card's end of a line. Everything beyond it runs at 48 kHz.
struct Plug {
    line: Arc<Line>,
    bits: u8,
    /// Not needed at 48 kHz.
    into: Option<Mutex<Resampler>>,
    out_of: Option<Mutex<(Resampler, Vec<f32>)>>,
    dither: Mutex<u32>,
}

impl Plug {
    fn new(line: Arc<Line>, key: Key, format: Format) -> Self {
        let other = format.rate != RATE;
        Self {
            line,
            bits: format.bits,
            into: (other && !key.records()).then(|| Mutex::new(Resampler::new(format.rate, RATE))),
            out_of: (other && key.records()).then(|| Mutex::new((Resampler::new(RATE, format.rate), Vec::with_capacity(9600)))),
            dither: Mutex::new(1),
        }
    }
}

/// What the mixer runs at.
const RATE: u32 = 48_000;

impl Line {
    /// What Windows plays into the card, for the mixer to read.
    pub fn played(&self) -> Reader {
        let (w, r) = ring::pair(BUFFER);
        *self.to_mixer.lock().unwrap() = Some(w);
        r
    }

    /// For the mixer to write what Windows should record.
    pub fn recorded(&self) -> Writer {
        let (w, r) = ring::pair(BUFFER);
        *self.from_mixer.lock().unwrap() = Some((r, Vec::with_capacity(9600)));
        w
    }

    /// The mixer has stopped: the card goes on, in silence.
    pub fn disconnect(&self) {
        *self.to_mixer.lock().unwrap() = None;
        *self.from_mixer.lock().unwrap() = None;
    }
}

/// The cards carry samples of any size in the top of 32 bits.
impl Uac2Streams for Plug {
    fn playback(&self, _frame: u64, samples: &[i32]) {
        if let Some(w) = &mut *self.line.to_mixer.lock().unwrap() {
            const SCALE: f32 = 1.0 / 2_147_483_648.0;
            let frames = samples.chunks_exact(2).map(|f| [f[0] as f32 * SCALE, f[1] as f32 * SCALE]);
            match &self.into {
                None => frames.for_each(|f| w.push(&f)),
                Some(r) => {
                    let mut r = r.lock().unwrap();
                    frames.for_each(|f| r.push(&f));
                    r.drain(|f| w.push(&f));
                }
            }
        }
    }

    fn capture(&self, _frame: u64, samples: &mut [i32]) {
        samples.fill(0);
        if let Some((r, buf)) = &mut *self.line.from_mixer.lock().unwrap() {
            buf.clear();
            buf.resize(samples.len(), 0.0);
            match &self.out_of {
                None => r.add_to(buf),
                Some(c) => {
                    let (c, raw) = &mut *c.lock().unwrap();
                    raw.clear();
                    raw.resize(c.needs(samples.len() / 2) * 2, 0.0);
                    r.add_to(raw);
                    c.push(raw);
                    c.fill(buf);
                }
            }
            if self.bits == 16 {
                // Two random numbers of up to half a step each: rounding then
                // sounds like very faint hiss instead of distortion.
                let mut seed = self.dither.lock().unwrap();
                let mut random = || {
                    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (*seed >> 16) as f32 / 65_536.0 - 0.5
                };
                for (s, f) in samples.iter_mut().zip(buf) {
                    // Real silence stays silent.
                    let noise = if *f == 0.0 { 0.0 } else { random() + random() };
                    *s = ((f.clamp(-1.0, 1.0) * 32_767.0 + noise).round().clamp(-32_768.0, 32_767.0) as i32) << 16;
                }
            } else {
                for (s, f) in samples.iter_mut().zip(buf) {
                    *s = ((f.clamp(-1.0, 1.0) * 8_388_607.0) as i32) << 8;
                }
            }
        }
    }
}

/// One of our cards as the driver knows it. Saved, so that cards left behind by
/// a crash can be unplugged without touching anyone else's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plugged {
    /// The driver's number for it.
    pub port: u32,
    /// Where we served it.
    pub tcp: u16,
    pub bus: String,
}

/// The installed driver's side.
/// It is asked for many cards at the same time.
pub trait Driver: Send + Sync {
    fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String>;
    fn detach(&self, port: u32) -> Result<(), String>;
    /// Everything plugged in, by any program.
    fn attached(&self) -> Result<Vec<Plugged>, String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum CardState {
    Starting,
    On,
    Failed(String),
    /// It was there and is gone from Windows. It is being plugged in again.
    Lost,
    /// Somebody turned it off in Windows' own settings.
    TurnedOff,
}

struct Card {
    name: String,
    format: Format,
    bus: String,
    port: u32,
}

/// A card that the driver is being asked for. The answer comes from a thread of
/// its own, so that a slow one holds up nobody else.
struct Coming {
    name: String,
    format: Format,
    bus: String,
    /// Others were being plugged in at the same time.
    crowd: bool,
    answer: JoinHandle<Result<u32, String>>,
}

/// Plugs cards in and out so that Windows has the wanted ones.
pub struct Cards {
    server: Server,
    driver: Arc<dyn Driver>,
    lines: Lines,
    plugged: BTreeMap<Key, Card>,
    coming: BTreeMap<Key, Coming>,
    /// Refused among many. These get a second try at once, one by one.
    alone: BTreeSet<Key>,
    failed: BTreeMap<Key, (String, Format, String, Instant)>,
    next: u32,
    /// When the driver was last asked for a card, and when it last answered.
    asked: Option<Instant>,
    answered: Option<Instant>,
    /// Told after every change, before anything else happens.
    note: Box<dyn Fn(Vec<Plugged>) + Send>,
}

/// One line per card, made when first asked for.
#[derive(Clone, Default)]
pub struct Lines(Arc<Mutex<BTreeMap<Key, Arc<Line>>>>);

impl Lines {
    pub fn get(&self, key: Key) -> Arc<Line> {
        self.0.lock().unwrap().entry(key).or_default().clone()
    }
}

impl Cards {
    /// `left` is what an earlier run may have left plugged in.
    pub fn new(driver: Arc<dyn Driver>, lines: Lines, left: &[Plugged], note: Box<dyn Fn(Vec<Plugged>) + Send>) -> Result<Self, String> {
        unplug_left_behind(&*driver, left);
        note(Vec::new());
        let server = Server::start(0, Arc::new(MonotonicClock::new())).map_err(|e| format!("Couldn't open a local port: {e}"))?;
        Ok(Self { server, driver, lines, plugged: BTreeMap::new(), coming: BTreeMap::new(), alone: BTreeSet::new(), failed: BTreeMap::new(), next: 1, asked: None, answered: None, note })
    }

    /// Plugs in what is missing, one shortly after the other, without waiting for
    /// Windows to be done with it. Plugs or unplugs at most one per call, so the
    /// caller can stop in between. True if there is more to do.
    pub fn step(&mut self, wanted: &[Wanted]) -> bool {
        let look = |key: &Key| wanted.iter().find(|w| w.0 == *key).map(|w| (&w.1, w.2));
        let news = self.arrivals(false);
        self.failed.retain(|key, f| look(key) == Some((&f.0, f.1)) && f.3.elapsed() < RETRY);
        self.alone.retain(|key| look(key).is_some());
        let stale = self.plugged.iter().find(|(key, card)| look(key) != Some((&card.name, card.format))).map(|(key, _)| *key);
        if let Some(key) = stale {
            self.unplug(key);
            return true;
        }
        let idle = |key: &Key| !self.plugged.contains_key(key) && !self.failed.contains_key(key) && !self.coming.contains_key(key);
        let (again, mut missing): (Vec<_>, Vec<_>) = wanted.iter().filter(|w| idle(&w.0)).partition(|w| self.alone.contains(&w.0));
        if missing.is_empty() && self.coming.is_empty() {
            missing.extend(again.first());
        }
        let crowd = missing.len() + self.coming.len() > 1;
        let since = |t: Option<Instant>, least| t.is_none_or(|t| t.elapsed() >= least);
        let turn = since(self.asked, APART) && since(self.answered, APART) && (self.coming.is_empty() || since(self.asked, PATIENCE));
        match missing.first().filter(|_| turn) {
            Some((key, name, format)) => {
                self.alone.remove(key);
                self.asked = Some(Instant::now());
                if let Err(why) = self.plug(*key, name, *format, crowd) {
                    self.refused(*key, name, *format, why);
                }
            }
            None if !news && !(missing.is_empty() && self.coming.is_empty()) => std::thread::sleep(Duration::from_millis(5)),
            None => {}
        }
        !missing.is_empty() || news || !self.coming.is_empty()
    }

    fn refused(&mut self, key: Key, name: &str, format: Format, why: String) {
        note!("Sound device {name} couldn't be added: {why}");
        self.failed.insert(key, (name.into(), format, why, Instant::now()));
    }

    /// Takes in what the driver has answered by now, or, with `all`, waits for
    /// the rest too. True if there was something.
    fn arrivals(&mut self, all: bool) -> bool {
        let done: Vec<Key> = self.coming.iter().filter(|c| all || c.1.answer.is_finished()).map(|c| *c.0).collect();
        for key in &done {
            let Some(Coming { name, format, bus, crowd, answer }) = self.coming.remove(key) else { continue };
            match answer.join().unwrap_or_else(|_| Err("Something went wrong while adding it.".into())) {
                Ok(port) => {
                    note!("Sound device added: {name}, {}", format.name());
                    self.plugged.insert(*key, Card { name, format, bus, port });
                    self.tell();
                }
                Err(why) => {
                    self.server.remove(&bus);
                    if crowd {
                        note!("Sound device {name} couldn't be added together with the others, so it is tried again by itself: {why}");
                        self.alone.insert(*key);
                    } else {
                        self.refused(*key, &name, format, why);
                    }
                }
            }
        }
        if !done.is_empty() {
            self.answered = Some(Instant::now());
        }
        !done.is_empty()
    }

    /// Asks the driver for a card. The answer comes to `arrivals`.
    fn plug(&mut self, key: Key, name: &str, format: Format, crowd: bool) -> Result<(), String> {
        let channels = |yes: bool| if yes { 2 } else { 0 };
        let config = Uac2Config {
            vendor_id: USB_ID.0,
            product_id: USB_ID.1,
            bcd_device: 0x0100,
            manufacturer: "SiR Audio".into(),
            product: name.into(),
            serial: key.serial(name),
            sample_rate: format.rate,
            playback_channels: channels(!key.records()),
            capture_channels: channels(key.records()),
            // What Windows shows as the main name.
            playback_name: (!key.records()).then(|| name.into()),
            capture_name: key.records().then(|| name.into()),
            capture_connector: false,
            playback_volume: false,
        };
        let bus = format!("1-{}", self.next);
        self.next += 1;
        self.server.add(&bus, Arc::new(Shaped::new(Uac2Device::new(config, Plug::new(self.lines.get(key), key, format))?, format.bits, name)));
        let (driver, tcp, asked) = (self.driver.clone(), self.server.port(), bus.clone());
        match std::thread::Builder::new().name("card".into()).spawn(move || driver.attach(tcp, &asked)) {
            Ok(answer) => {
                self.coming.insert(key, Coming { name: name.into(), format, bus, crowd, answer });
                Ok(())
            }
            Err(e) => {
                self.server.remove(&bus);
                Err(e.to_string())
            }
        }
    }

    fn unplug(&mut self, key: Key) {
        let Some(card) = self.plugged.remove(&key) else { return };
        if let Err(why) = self.driver.detach(card.port) {
            note!("Sound device {} didn't come off cleanly: {why}", card.name);
        }
        note!("Sound device removed: {}", card.name);
        // Closes the connection too, which unplugs it if the driver didn't.
        self.server.remove(&card.bus);
        self.tell();
    }

    /// For a card that Windows has lost: takes the rest of it away, so that
    /// `step` plugs it in again. The same serial number makes it the same device.
    pub fn lost(&mut self, key: Key) {
        let Some(card) = self.plugged.remove(&key) else { return };
        let own = Plugged { port: card.port, tcp: self.server.port(), bus: card.bus.clone() };
        let there = self.driver.attached();
        always!("{} is missing in Windows: {}", card.name, match &there {
            Ok(all) if all.contains(&own) => "the driver still has it, but Windows shows no sound device for it".to_string(),
            Ok(all) => format!("the driver has unplugged it by itself. It has {} others", all.len()),
            Err(why) => format!("the driver doesn't answer: {why}"),
        });
        // The port may belong to something else by now.
        if there.is_ok_and(|all| all.contains(&own)) {
            if let Err(why) = self.driver.detach(card.port) {
                always!("Sound device {} didn't come off cleanly: {why}", card.name);
            }
        }
        self.server.remove(&card.bus);
        self.tell();
    }

    fn tell(&self) {
        let tcp = self.server.port();
        (self.note)(self.plugged.values().map(|c| Plugged { port: c.port, tcp, bus: c.bus.clone() }).collect());
    }

    pub fn states(&self, wanted: &[Wanted]) -> BTreeMap<Key, CardState> {
        wanted.iter().map(|(key, name, format)| {
            let state = if self.plugged.get(key).is_some_and(|c| c.name == *name && c.format == *format) {
                CardState::On
            } else if let Some(f) = self.failed.get(key) {
                CardState::Failed(f.2.clone())
            } else {
                CardState::Starting
            };
            (*key, state)
        }).collect()
    }
}

impl Drop for Cards {
    fn drop(&mut self) {
        // What the driver is still busy with has to be unplugged too.
        self.arrivals(true);
        let keys: Vec<Key> = self.plugged.keys().copied().collect();
        keys.into_iter().for_each(|k| self.unplug(k));
    }
}

/// Only what matches port, address and bus id exactly is ours.
pub fn unplug_left_behind(driver: &dyn Driver, left: &[Plugged]) {
    if left.is_empty() {
        return;
    }
    for p in driver.attached().unwrap_or_default().iter().filter(|p| left.contains(p)) {
        let _ = driver.detach(p.port);
    }
}

type Report = Arc<Mutex<(Vec<Wanted>, BTreeMap<Key, CardState>)>>;
type Missing = Arc<Mutex<Vec<Key>>>;

/// Runs `Cards` on its own thread, because the driver can take seconds.
pub struct Keeper {
    stop: Arc<AtomicBool>,
    report: Report,
    missing: Missing,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    pub fn start(driver: Arc<dyn Driver>, lines: Lines, left: Vec<Plugged>, note: Box<dyn Fn(Vec<Plugged>) + Send>) -> Self {
        let (stop, report) = (Arc::new(AtomicBool::new(false)), Report::default());
        let missing = Missing::default();
        let (flag, shared, gone) = (stop.clone(), report.clone(), missing.clone());
        let thread = std::thread::spawn(move || {
            let mut cards = Cards::new(driver, lines, &left, note);
            while !flag.load(Relaxed) {
                let wanted = shared.lock().unwrap().0.clone();
                let lost = std::mem::take(&mut *gone.lock().unwrap());
                if let Ok(c) = &mut cards {
                    lost.into_iter().for_each(|key| c.lost(key));
                }
                let busy = cards.as_mut().is_ok_and(|c| c.step(&wanted));
                let states = match &cards {
                    Ok(c) => c.states(&wanted),
                    Err(why) => wanted.iter().map(|w| (w.0, CardState::Failed(why.clone()))).collect(),
                };
                shared.lock().unwrap().1 = states;
                if !busy {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self { stop, report, missing, thread: Some(thread) }
    }

    /// Windows has lost this one: plug it in again.
    pub fn again(&self, key: Key) {
        self.missing.lock().unwrap().push(key);
        // So that nobody asks for it twice.
        self.report.lock().unwrap().1.insert(key, CardState::Starting);
    }

    pub fn want(&self, cards: Vec<Wanted>) {
        self.report.lock().unwrap().0 = cards;
    }

    pub fn states(&self) -> BTreeMap<Key, CardState> {
        self.report.lock().unwrap().1.clone()
    }
}

/// Waits until every card is unplugged.
impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Reads what `usbip.exe port` prints.
pub fn parse_ports(text: &str) -> Vec<Plugged> {
    let mut port = None;
    let mut found = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Port ") {
            port = rest.split(':').next().and_then(|n| n.trim().parse().ok());
        } else if let Some((_, url)) = line.split_once("usbip://127.0.0.1:") {
            let Some((tcp, bus)) = url.split_once('/') else { continue };
            if let (Some(port), Ok(tcp)) = (port.take(), tcp.parse()) {
                found.push(Plugged { port, tcp, bus: bus.trim().into() });
            }
        }
    }
    found
}

/// The first driver version that takes sound without dropping devices, and
/// that Microsoft signed for this use.
pub const DRIVER_SINCE: [u32; 4] = [0, 9, 8, 1];

pub fn version_is_enough(text: &str) -> bool {
    let parts: Option<Vec<u32>> = text.trim().split('.').map(|p| p.parse().ok()).collect();
    parts.is_some_and(|v| v.as_slice() >= DRIVER_SINCE.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use crate::engine::{Engine, Shared};
    use crate::params::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    /// The driver's side of the conversation, as far as Windows' sound driver
    /// uses it.
    struct Usb {
        s: TcpStream,
        seq: u32,
    }

    fn be(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn at(b: &[u8], i: usize) -> u32 {
        u32::from_be_bytes(b[i..i + 4].try_into().unwrap())
    }

    impl Usb {
        fn plug(tcp: u16, bus: &str) -> Self {
            let mut s = TcpStream::connect(("127.0.0.1", tcp)).unwrap();
            s.set_nodelay(true).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut hello = vec![1, 0x11, 0x80, 3, 0, 0, 0, 0];
            hello.extend(bus.bytes().chain(std::iter::repeat(0)).take(32));
            s.write_all(&hello).unwrap();
            let mut u = Self { s, seq: 0 };
            let reply = u.read(8 + 312);
            assert_eq!(at(&reply, 4), 0, "refused");
            assert_eq!(&reply[308..312], [USB_ID.0.to_be_bytes(), USB_ID.1.to_be_bytes()].concat(), "vendor and product");
            u
        }

        fn read(&mut self, n: usize) -> Vec<u8> {
            let mut b = vec![0; n];
            self.s.read_exact(&mut b).unwrap();
            b
        }

        fn submit(&mut self, input: bool, ep: u32, len: usize, packets: u32, setup: [u8; 8], data: &[u8]) {
            self.seq += 1;
            let mut b = be(&[1, self.seq, 0x10001, input as u32, ep, 0, len as u32, 0, packets, 0]);
            b.extend(setup);
            b.extend(data);
            if packets != u32::MAX {
                let each = len as u32 / packets;
                (0..packets).for_each(|i| b.extend(be(&[i * each, each, 0, 0])));
            }
            self.s.write_all(&b).unwrap();
        }

        fn control(&mut self, setup: [u8; 8]) -> Vec<u8> {
            let len = u16::from_le_bytes([setup[6], setup[7]]) as usize;
            self.submit(setup[0] & 0x80 != 0, 0, len, u32::MAX, setup, &[]);
            let h = self.read(48);
            assert_eq!((at(&h, 0), at(&h, 20)), (3, 0), "refused {setup:x?}");
            self.read(if setup[0] & 0x80 != 0 { at(&h, 24) as usize } else { 0 })
        }

        fn text(&mut self, index: u8) -> String {
            let d = self.control([0x80, 6, index, 3, 9, 4, 255, 0]);
            let units: Vec<u16> = d[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).unwrap()
        }

        fn start_streaming(&mut self) {
            self.control([0, 9, 1, 0, 0, 0, 0, 0]);
            self.control([1, 11, 1, 0, 1, 0, 0, 0]);
        }

        /// 10 ms at once, as Windows does, without waiting for the reply.
        fn play(&mut self, sound: &[f32]) {
            let data: Vec<u8> = sound.iter().flat_map(|s| (((s * 8_388_607.0) as i32) << 8).to_le_bytes()).collect();
            self.submit(false, 1, data.len(), (sound.len() / 12) as u32, [0; 8], &data);
        }

        fn played(&mut self) {
            let h = self.read(48);
            assert_eq!(at(&h, 20), 0);
            self.read(at(&h, 32) as usize * 16);
        }

        /// One transfer with packets of different sizes.
        fn packets(&mut self, input: bool, ep: u32, sizes: &[usize], data: &[u8]) {
            self.seq += 1;
            let total: usize = sizes.iter().sum();
            let mut b = be(&[1, self.seq, 0x10001, input as u32, ep, 0, total as u32, 0, sizes.len() as u32, 0]);
            b.extend([0; 8]);
            b.extend(data);
            let mut at = 0;
            for s in sizes {
                b.extend(be(&[at, *s as u32, 0, 0]));
                at += *s as u32;
            }
            self.s.write_all(&b).unwrap();
        }

        fn record(&mut self) {
            self.submit(true, 2, 80 * 48, 80, [0; 8], &[]);
        }

        fn recorded(&mut self) -> Vec<f32> {
            let h = self.read(48);
            let data = self.read(at(&h, 24) as usize);
            self.read(at(&h, 32) as usize * 16);
            data.chunks(4).map(|b| i32::from_le_bytes(b.try_into().unwrap()) as f32 / 2_147_483_648.0).collect()
        }
    }

    #[derive(Clone, Default)]
    struct Fake {
        /// (port, tcp, bus)
        ports: Arc<Mutex<Vec<Plugged>>>,
        log: Arc<Mutex<Vec<String>>>,
        refuse: Arc<AtomicBool>,
    }

    impl Driver for Fake {
        fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String> {
            if self.refuse.load(Relaxed) {
                return Err("no free port".into());
            }
            let mut ports = self.ports.lock().unwrap();
            let port = (1..).find(|n| ports.iter().all(|p| p.port != *n)).unwrap();
            ports.push(Plugged { port, tcp, bus: bus.into() });
            self.log.lock().unwrap().push(format!("attach {port}"));
            Ok(port)
        }
        fn detach(&self, port: u32) -> Result<(), String> {
            self.ports.lock().unwrap().retain(|p| p.port != port);
            self.log.lock().unwrap().push(format!("detach {port}"));
            Ok(())
        }
        fn attached(&self) -> Result<Vec<Plugged>, String> {
            Ok(self.ports.lock().unwrap().clone())
        }
    }

    /// The driver drops one by itself, and its port goes to another program.
    #[test]
    fn a_lost_card_comes_back_as_the_same_device() {
        let (f, lines) = (Fake::default(), Lines::default());
        let want = all(&[(Key::Channel(GAME), "SiR Game"), (Key::Mic, "SiR Mic")]);
        let mut c = cards(&f, &lines, &want);
        let serial = |i: usize| connect(&f, i).text(3);
        let before = serial(1);
        let stranger = Plugged { port: 2, tcp: 3240, bus: "1-1".into() };
        f.ports.lock().unwrap()[1] = stranger.clone();
        f.log.lock().unwrap().clear();
        c.lost(Key::Mic);
        assert_eq!(c.states(&want)[&Key::Mic], CardState::Starting);
        while c.step(&want) {}
        assert_eq!(*f.log.lock().unwrap(), ["attach 3"], "nothing of the other program was touched");
        assert!(f.ports.lock().unwrap().contains(&stranger));
        assert_eq!(c.states(&want)[&Key::Mic], CardState::On);
        assert_eq!(serial(2), before);
        // Windows lost it, but the driver still has it.
        c.lost(Key::Mic);
        while c.step(&want) {}
        assert_eq!(*f.log.lock().unwrap(), ["attach 3", "detach 3", "attach 3"]);
        c.lost(Key::Stream);
        assert!(!c.step(&want));
    }

    fn all(list: &[(Key, &str)]) -> Vec<Wanted> {
        list.iter().map(|(k, n)| (*k, n.to_string(), Format::default())).collect()
    }

    fn cards(f: &Fake, lines: &Lines, wanted: &[Wanted]) -> Cards {
        let mut c = Cards::new(Arc::new(f.clone()), lines.clone(), &[], Box::new(|_| {})).unwrap();
        in_turn(&mut c, wanted);
        c
    }

    /// One after another, so that a test knows which port each one gets.
    fn in_turn(c: &mut Cards, wanted: &[Wanted]) {
        for n in 1..=wanted.len() {
            while c.step(&wanted[..n]) {}
        }
    }

    fn connect(f: &Fake, i: usize) -> Usb {
        let p = f.ports.lock().unwrap()[i].clone();
        let mut u = Usb::plug(p.tcp, &p.bus);
        u.start_streaming();
        u
    }

    /// The quietest the tone gets, and the most of anything else (clicks, gaps).
    /// In pieces of 10 ms, because the ring bends the pitch a little to keep pace.
    fn tone(sound: &[f32], hz: f32) -> (f32, f32) {
        sound.chunks_exact(960).map(|c| piece(c, hz)).fold((9.0, 0.0), |a, b| (b.0.min(a.0), b.1.max(a.1)))
    }

    fn piece(sound: &[f32], hz: f32) -> (f32, f32) {
        let left: Vec<f32> = sound.chunks(2).map(|f| f[0]).collect();
        let n = left.len() as f32;
        let (mut a, mut b) = (0.0, 0.0);
        for (i, s) in left.iter().enumerate() {
            let w = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
            a += s * w.sin() * 2.0 / n;
            b += s * w.cos() * 2.0 / n;
        }
        let rest = left.iter().enumerate().map(|(i, s)| {
            let w = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
            (s - a * w.sin() - b * w.cos()).powi(2)
        }).sum::<f32>() / n;
        ((a * a + b * b).sqrt(), rest.sqrt())
    }

    fn sine(hz: f32, block: usize, level: f32) -> Vec<f32> {
        (0..480).flat_map(|i| {
            let s = (std::f32::consts::TAU * hz * (block * 480 + i) as f32 / 48_000.0).sin() * level;
            [s, s]
        }).collect()
    }

    fn quiet() -> Params {
        let mut p = Params::default();
        p.mic.denoise.on = false;
        p
    }

    /// Real time: what an app plays into "SiR Game" comes out of your
    /// headphones, and only through that channel.
    #[test]
    fn sound_played_into_a_card_reaches_its_channel() {
        let (f, lines) = (Fake::default(), Lines::default());
        let _c = cards(&f, &lines, &all(&[(Key::Channel(GAME), "SiR Game"), (Key::Channel(CHAT), "SiR Chat")]));
        let (mut game, mut chat) = (connect(&f, 0), connect(&f, 1));
        let mut from = [(GAME, lines.get(Key::Channel(GAME)).played()), (CHAT, lines.get(Key::Channel(CHAT)).played())];
        let mut p = quiet();
        p.channel_mut(CHAT).unwrap().strip.monitor.mute = true;
        let mut e = Engine::new(Shared::new(p));
        let (mut heard, start) = (Vec::new(), Instant::now());
        for block in 0..200 {
            game.play(&sine(500.0, block, 0.25));
            chat.play(&sine(1700.0, block, 0.25));
            e.begin(480);
            from.iter_mut().for_each(|(id, r)| r.add_to(e.input(*id)));
            e.process();
            heard.extend_from_slice(&e.monitor);
            if block >= 2 {
                game.played();
                chat.played();
            }
            std::thread::sleep((start + Duration::from_millis(10) * (block as u32 + 1)).saturating_duration_since(Instant::now()));
        }
        let steady = &heard[48_000 * 2..48_000 * 2 + 48_000];
        let (level, rest) = tone(steady, 500.0);
        assert!((level - 0.25).abs() < 0.01, "level {level}");
        assert!(rest < 0.01, "clicks or other sound: {rest}");
        assert!(tone(steady, 1700.0).0 < 0.005, "the muted channel is heard");
    }

    /// Frames in each of the 80 packets of 10 ms.
    fn shares(rate: u32) -> Vec<usize> {
        (0..80).map(|k| ((k + 1) * rate / 8000 - k * rate / 8000) as usize).collect()
    }

    fn tone_at(sound: &[f32], hz: f32, rate: u32) -> (f32, f32) {
        sound.chunks_exact(rate as usize / 100 * 2).map(|c| {
            let left: Vec<f32> = c.chunks(2).map(|f| f[0]).collect();
            let n = left.len() as f32;
            let w = |i: usize| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin_cos();
            let (a, b) = left.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, s)| (a + s * w(i).0 * 2.0 / n, b + s * w(i).1 * 2.0 / n));
            let rest = left.iter().enumerate().map(|(i, s)| (s - a * w(i).0 - b * w(i).1).powi(2)).sum::<f32>() / n;
            (a.hypot(b), rest.sqrt())
        }).fold((9.0, 0.0), |a, b| (b.0.min(a.0), b.1.max(a.1)))
    }

    /// Real time, as Windows' driver would: every bit depth with every rate, to
    /// the mixer and from it, all at the same time.
    #[test]
    fn every_format_works_both_ways() {
        let (f, lines) = (Fake::default(), Lines::default());
        let mut wanted: Vec<Wanted> = Vec::new();
        for bits in Format::BITS {
            for records in [false, true] {
                for rate in Format::rates(records) {
                    let id = wanted.len() as u32;
                    wanted.push((if records { Key::Voice(id) } else { Key::Return(id) }, format!("SiR {id}"), Format { bits, rate }));
                }
            }
        }
        assert_eq!(wanted.len(), 27);
        let _c = cards(&f, &lines, &wanted);
        enum End {
            Out(Reader),
            In(Writer),
        }
        let mut all: Vec<_> = wanted.iter().enumerate().map(|(i, w)| {
            let mut u = connect(&f, i);
            // What Windows goes by.
            let d = u.control([0x80, 6, 0, 2, 0, 0, 255, 0]);
            let mut at = 0;
            let (mut stream, mut seen) = (false, None);
            while at + 2 < d.len() {
                match d[at + 1] {
                    4 => stream = d[at + 6] == 2,
                    0x24 if stream && d[at + 2] == 2 => seen = Some((d[at + 4], d[at + 5])),
                    _ => {}
                }
                at += d[at] as usize;
            }
            assert_eq!(seen, Some((if w.2.bits == 16 { 2 } else { 4 }, w.2.bits)));
            assert_eq!(u.control([0xA1, 1, 0, 1, 0, clock(&d), 4, 0]), w.2.rate.to_le_bytes(), "{}", w.2.name());
            let line = lines.get(w.0);
            (u, if w.0.records() { End::In(line.recorded()) } else { End::Out(line.played()) }, w.2, Vec::new())
        }).collect();
        let start = Instant::now();
        for block in 0..300usize {
            for (u, end, format, got) in &mut all {
                let (rate, size) = (format.rate, if format.bits == 16 { 2 } else { 4 });
                let sizes: Vec<usize> = shares(rate).iter().map(|n| n * 2 * size).collect();
                match end {
                    End::Out(r) => {
                        let n = rate as usize / 100;
                        let data: Vec<u8> = (0..n).flat_map(|i| {
                            let v = (std::f64::consts::TAU * 500.0 * (block * n + i) as f64 / rate as f64).sin() * 0.25;
                            let s = if size == 2 { ((v * 32_767.0) as i16).to_le_bytes().to_vec() } else { ((v * 2_147_483_647.0) as i32).to_le_bytes().to_vec() };
                            [s.clone(), s].concat()
                        }).collect();
                        u.packets(false, 1, &sizes, &data);
                        if block >= 2 {
                            u.played();
                        }
                        let at = got.len();
                        got.resize(at + 960, 0.0);
                        r.add_to(&mut got[at..]);
                    }
                    End::In(w) => {
                        w.push(&sine(500.0, block, 0.25));
                        let most = rate.div_ceil(8000) as usize * 2 * size;
                        u.packets(true, 2, &[most; 80], &[]);
                        if block >= 2 {
                            let h = u.read(48);
                            let data = u.read(at(&h, 24) as usize);
                            u.read(at(&h, 32) as usize * 16);
                            got.extend(data.chunks(size).map(|b| if size == 2 { i16::from_le_bytes(b.try_into().unwrap()) as f32 / 32_768.0 } else { i32::from_le_bytes(b.try_into().unwrap()) as f32 / 2_147_483_648.0 }));
                        }
                    }
                }
            }
            std::thread::sleep((start + Duration::from_millis(10) * (block as u32 + 1)).saturating_duration_since(Instant::now()));
        }
        for (_, end, format, got) in &all {
            let rate = if let End::In(_) = end { format.rate } else { RATE };
            // The last second and a half.
            let (level, rest) = tone_at(&got[got.len() - rate as usize * 3..], 500.0, rate);
            let way = if let End::In(_) = end { "recorded" } else { "played" };
            assert!((level - 0.25).abs() < 0.005 && rest < 0.006, "{} {way}: level {level}, anything else {rest}", format.name());
        }
    }

    /// The id of the clock in a configuration.
    fn clock(d: &[u8]) -> u8 {
        let mut at = 0;
        while at + 3 < d.len() {
            if d[at + 1] == 0x24 && d[at + 2] == 0x0A {
                return d[at + 3];
            }
            at += d[at] as usize;
        }
        panic!("no clock");
    }

    /// A device whose clock is off by `ppm`, for that long. Faster than real
    /// time. Returns the greatest error against a clean tone in any 10 ms, and
    /// how far off the pitch is, in millionths.
    fn drift(rate: u32, records: bool, ppm: f64, minutes: usize) -> (f32, f64) {
        let line = Arc::new(Line::default());
        let plug = Plug::new(line.clone(), if records { Key::Voice(0) } else { Key::Return(0) }, Format { bits: 24, rate });
        let device = rate as f64 * (1.0 + ppm / 1e6);
        let seen_at = if records { rate } else { RATE };
        let (mut w, mut r) = (records.then(|| line.recorded()), (!records).then(|| line.played()));
        let (mut done, mut fed) = (0u64, 0u64);
        let (mut worst, mut last, mut ups, mut frames, mut first_up) = (0.0f32, 0.0f32, 0u64, 0u64, 0u64);
        let mut last_up = 0;
        let wave = |n: u64, rate: u32| (std::f64::consts::TAU * ((n * 500) % rate as u64) as f64 / rate as f64).sin() * 0.25;
        let mut out = vec![0.0f32; 960];
        for step in 0..minutes * 6000 {
            if let Some(w) = &mut w {
                let b: Vec<f32> = (0..480).flat_map(|i| [wave(fed + i, RATE) as f32; 2]).collect();
                fed += 480;
                w.push(&b);
            }
            let until = ((step + 1) as f64 * device / 100.0) as u64;
            let mut heard = Vec::new();
            // Four lumps, as they come in.
            for part in 1..=4 {
                let to = done.max(until - (until - done) * (4 - part) / 4);
                let n = (to - done) as usize;
                if records {
                    let mut s = vec![0i32; n * 2];
                    plug.capture(0, &mut s);
                    heard.extend(s.iter().map(|v| *v as f32 / 2_147_483_648.0));
                } else {
                    let s: Vec<i32> = (0..n as u64).flat_map(|i| [(wave(done + i, rate) * 2_147_483_647.0) as i32; 2]).collect();
                    plug.playback(0, &s);
                }
                done = to;
            }
            if let Some(r) = &mut r {
                out.fill(0.0);
                r.add_to(&mut out);
                heard.extend_from_slice(&out);
            }
            // Once it plays.
            if step < 200 {
                continue;
            }
            // The right speed takes half a minute to find.
            for f in heard.chunks_exact(2).filter(|_| step >= 3000) {
                frames += 1;
                if last < 0.0 && f[0] >= 0.0 {
                    first_up = if ups == 0 { frames } else { first_up };
                    last_up = frames;
                    ups += 1;
                }
                last = f[0];
            }
            let whole = seen_at as usize / 100 * 2;
            if heard.len() >= whole {
                worst = worst.max(tone_at(&heard[..whole], 500.0, seen_at).1);
                worst = worst.max((tone_at(&heard[..whole], 500.0, seen_at).0 - 0.25).abs());
            }
        }
        let hz = (ups - 1) as f64 * seen_at as f64 / (last_up - first_up) as f64;
        (worst, (hz / 500.0 - 1.0) * 1e6)
    }

    fn drifts(minutes: usize) {
        let mut jobs: Vec<_> = Vec::new();
        for records in [false, true] {
            for rate in Format::rates(records) {
                jobs.extend([-300.0, 300.0].map(|ppm| (rate, records, ppm)));
            }
        }
        let jobs = Mutex::new(jobs);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let Some((rate, records, ppm)) = jobs.lock().unwrap().pop() else { return };
                    let (worst, off) = drift(rate, records, ppm, minutes);
                    // The mixer hears a fast device's tone higher, and a fast device
                    // hears the mixer's lower. Nobody else's clock is to blame.
                    let want = if records { -ppm } else { ppm };
                    println!("{rate} Hz, {ppm:+} ppm, {}: worst {worst:.4}, pitch off by {off:+.0} ppm", if records { "recorded" } else { "played" });
                    assert!(worst < 0.006, "{rate} {records} {ppm}: {worst}");
                    assert!((off - want).abs() < if minutes > 10 { 5.0 } else { 30.0 }, "{rate} {records} {ppm}: pitch {off}");
                });
            }
        });
    }

    #[test]
    fn clocks_that_differ_never_cause_a_gap() {
        drifts(1);
    }

    /// An hour for each rate: `cargo test --release an_hour -- --ignored`.
    #[test]
    #[ignore = "takes a few minutes"]
    fn an_hour_with_clocks_that_differ() {
        drifts(60);
    }

    #[test]
    fn eight_devices_at_192_khz_are_affordable() {
        for (rate, bits) in [(48_000, 24), (192_000, 32)] {
            let make = |key| {
                let line = Arc::new(Line::default());
                (Plug::new(line.clone(), key, Format { bits, rate }), line)
            };
            let outs: Vec<_> = (0..4).map(|i| make(Key::Return(i))).map(|(p, l)| (p, l.played())).collect();
            let ins: Vec<_> = (0..4).map(|i| make(Key::Voice(i))).map(|(p, l)| (p, l.recorded())).collect();
            let (mut outs, mut ins) = (outs, ins);
            let mut s = vec![1 << 20; rate as usize / 100 * 2];
            let mut b = vec![0.0; 960];
            let t = Instant::now();
            for _ in 0..300 {
                for (p, r) in &mut outs {
                    p.playback(0, &s);
                    r.add_to(&mut b);
                }
                for (p, w) in &mut ins {
                    w.push(&b);
                    p.capture(0, &mut s);
                }
            }
            println!("8 devices at {rate} Hz: {:.1}% of one core", t.elapsed().as_secs_f32() / 3.0 * 100.0);
        }
    }

    /// A new format is a new plug, but still the same device to Windows.
    #[test]
    fn a_new_format_replugs_one_card_and_keeps_its_serial() {
        let (f, lines) = (Fake::default(), Lines::default());
        let mut wanted = all(&[(Key::Channel(GAME), "SiR Game"), (Key::Mic, "SiR Mic")]);
        let mut c = cards(&f, &lines, &wanted);
        let serial = connect(&f, 1).text(3);
        f.log.lock().unwrap().clear();
        wanted[1].2 = Format { bits: 16, rate: 44_100 };
        while c.step(&wanted) {}
        assert_eq!(*f.log.lock().unwrap(), ["detach 2", "attach 2"]);
        assert_eq!(connect(&f, 1).text(3), serial);
    }

    /// Real time, all kinds at once, with more cards than most people will have.
    #[test]
    fn many_cards_record_and_play_together_without_dropouts() {
        let (f, lines) = (Fake::default(), Lines::default());
        let mut wanted = all(&[(Key::Mic, "SiR Mic"), (Key::Stream, "SiR Stream")]);
        wanted.extend((0..12).map(|i| (Key::Channel(i), format!("SiR {i}"), Format::default())));
        let _c = cards(&f, &lines, &wanted);
        let mut usb: Vec<Usb> = (0..14).map(|i| connect(&f, i)).collect();
        let mut to = [lines.get(Key::Mic).recorded(), lines.get(Key::Stream).recorded()];
        let mut from: Vec<Reader> = (0..12).map(|i| lines.get(Key::Channel(i)).played()).collect();
        let (mut got, mut sums) = ([Vec::new(), Vec::new()], vec![Vec::new(); 12]);
        let start = Instant::now();
        for block in 0..200 {
            to[0].push(&sine(400.0, block, 0.5));
            to[1].push(&sine(900.0, block, 0.5));
            for (i, u) in usb.iter_mut().enumerate() {
                if i < 2 { u.record() } else { u.play(&sine(300.0, block, 0.1)) }
                if block >= 2 {
                    if i < 2 { got[i].extend(u.recorded()) } else { u.played() }
                }
            }
            for (r, sum) in from.iter_mut().zip(&mut sums) {
                let mut b = vec![0.0; 960];
                r.add_to(&mut b);
                sum.extend(b);
            }
            std::thread::sleep((start + Duration::from_millis(10) * (block as u32 + 1)).saturating_duration_since(Instant::now()));
        }
        let steady = |s: &Vec<f32>| s[48_000 * 2..48_000 * 2 + 48_000].to_vec();
        for (sound, hz) in got.iter().zip([400.0, 900.0]) {
            let (level, rest) = tone(&steady(sound), hz);
            assert!((level - 0.5).abs() < 0.02 && rest < 0.02, "{hz} Hz: {level}, {rest}");
        }
        for sound in &sums {
            let (level, rest) = tone(&steady(sound), 300.0);
            assert!((level - 0.1).abs() < 0.01 && rest < 0.01, "{level}, {rest}");
        }
    }

    /// Everything Windows' driver asks while it sets up a device, at every quality,
    /// also what we don't have: that has to be refused, not left unanswered.
    #[test]
    fn every_request_gets_a_quick_answer() {
        for (key, records) in [(Key::Channel(GAME), false), (Key::Mic, true)] {
            for bits in Format::BITS {
                for rate in Format::rates(records) {
                    let (f, lines) = (Fake::default(), Lines::default());
                    let _c = cards(&f, &lines, &[(key, "SiR Test".into(), Format { bits, rate })]);
                    let mut u = connect(&f, 0);
                    let mut asks: Vec<[u8; 8]> = (1..=15).map(|kind| [0x80, 6, 0, kind, 0, 0, 255, 0]).collect();
                    asks.extend((0..=8).chain([0xEE]).map(|i| [0x80, 6, i, 3, 9, 4, 255, 0]));
                    asks.extend([[0x80, 0, 0, 0, 0, 0, 2, 0], [0x81, 10, 0, 0, 1, 0, 1, 0], [0xC0, 0x20, 0, 0, 4, 0, 16, 0], [0x82, 0, 0, 0, 1, 0, 2, 0], [0x02, 1, 0, 0, 1, 0, 0, 0]]);
                    // Current value and range of all there is in each unit.
                    for unit in 0..16 {
                        for control in 1..=4 {
                            asks.extend([[0xA1, 1, 0, control, 0, unit, 4, 0], [0xA1, 2, 0, control, 0, unit, 14, 0]]);
                        }
                    }
                    for on in [1, 0, 1, 0] {
                        asks.push([1, 11, on, 0, 1, 0, 0, 0]);
                    }
                    for setup in asks {
                        let len = u16::from_le_bytes([setup[6], setup[7]]) as usize;
                        let start = Instant::now();
                        u.submit(setup[0] & 0x80 != 0, 0, len, u32::MAX, setup, &[]);
                        let h = u.read(48);
                        assert_eq!((at(&h, 0), at(&h, 4)), (3, u.seq));
                        if setup[0] & 0x80 != 0 {
                            u.read(at(&h, 24) as usize);
                        }
                        assert!(start.elapsed() < Duration::from_millis(100), "{setup:02x?} at {bits} bits, {rate} Hz took {:?}", start.elapsed());
                    }
                }
            }
        }
    }

    #[test]
    fn windows_sees_the_right_names() {
        let (f, lines) = (Fake::default(), Lines::default());
        let _c = cards(&f, &lines, &all(&[(Key::Channel(GAME), "SiR Spiel für zwei"), (Key::Mic, "SiR Mic")]));
        let mut game = connect(&f, 0);
        assert_eq!(game.text(1), "SiR Audio");
        assert_eq!(game.text(2), "SiR Spiel für zwei");
        let serial = game.text(3);
        // The rules of the shared id, and what Windows takes in a device's id.
        assert!(serial.starts_with("thesaltygamers.net:SIRC"), "{serial}");
        assert!(serial.chars().all(|c| c.is_ascii_graphic() && !matches!(c, ',' | '\\' | '/' | '#')), "{serial}");
        assert!(hardware(USB_ID).len() + serial.len() < 200 && serial.len() <= 126, "{serial}");
        assert_eq!(Key::from_device_id(&format!("{}{serial}", hardware(USB_ID))), Some(Key::Channel(GAME)));
        let serial = connect(&f, 1).text(3);
        assert_eq!(Key::from_device_id(&format!("{}{serial}", hardware(USB_ID))), Some(Key::Mic));
        // As Windows writes it.
        assert_eq!(Key::from_device_id(&format!("{}{}", hardware(USB_ID), serial.to_uppercase())), Some(Key::Mic));
        // One that an earlier version left behind.
        let bare = serial.split_once(':').unwrap().1;
        assert_eq!(Key::from_device_id(&format!(r"USB\VID_1209&PID_000A\{bare}")), Some(Key::Mic));
        // Another maker's device with the shared id is never ours.
        for other in [bare.to_string(), format!("example.org:{bare}"), format!("x{serial}"), format!("thesaltygamers.net.example.org:{bare}"), format!("thesaltygamers.net{bare}")] {
            assert_eq!(Key::from_device_id(&format!("{}{other}", hardware(USB_ID))), None, "{other}");
        }
        for other in [r"USB\VID_1209&PID_000A\0001", r"USB\VID_1038&PID_12AA\SIRC0000000000000000", "", r"USB\VID_1209&PID_000A\ÄÖÜ"] {
            assert_eq!(Key::from_device_id(other), None, "{other}");
        }
    }

    #[test]
    fn reads_the_owner_setting() {
        assert_eq!(owner("example.org:"), "example.org:");
        for bad in ["example.org", "example:", "Example.org:", "exa mple.org:", "a,b.org:", ":", ""] {
            assert!(std::panic::catch_unwind(|| owner(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_the_usb_id_setting() {
        assert_eq!(usb_id("1209:000A"), (0x1209, 0x000A));
        assert_eq!(usb_id("1d50:61Ff"), (0x1D50, 0x61FF));
        assert!(std::panic::catch_unwind(|| usb_id("1209-000A")).is_err());
        assert!(std::panic::catch_unwind(|| usb_id("1209:00G0")).is_err());
    }

    #[test]
    fn only_a_new_name_makes_a_new_device() {
        let k = Key::Channel(7);
        assert_eq!(k.serial("SiR Game"), k.serial("SiR Game"));
        assert_ne!(k.serial("SiR Game"), k.serial("SiR Games"));
        assert_ne!(k.serial("SiR Game"), Key::Channel(8).serial("SiR Game"));
        // The same in every version from now on, or Windows would forget what
        // was set for the device.
        assert_eq!(Key::Channel(1).serial("SiR Game"), "thesaltygamers.net:SIRC000000018C444F49");
    }

    #[test]
    fn no_two_cards_share_a_serial() {
        let mut all: Vec<String> = (0..2000).map(|i| Key::Channel(i).serial(&format!("SiR {i}"))).collect();
        all.extend([Key::Mic.serial("SiR Mic"), Key::Stream.serial("SiR Mic"), Key::Channel(0).serial("SiR Mic"), Key::Voice(0).serial("SiR Mic"), Key::Return(0).serial("SiR Mic")]);
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn changes_touch_only_the_cards_they_concern() {
        let (f, lines) = (Fake::default(), Lines::default());
        let other = Plugged { port: 1, tcp: 3240, bus: "1-1".into() };
        f.ports.lock().unwrap().push(other.clone());
        let notes: Arc<Mutex<Vec<Vec<Plugged>>>> = Default::default();
        let n = notes.clone();
        let mut c = Cards::new(Arc::new(f.clone()), lines, &[], Box::new(move |p| n.lock().unwrap().push(p))).unwrap();
        let first = all(&[(Key::Channel(GAME), "SiR Game"), (Key::Channel(CHAT), "SiR Chat"), (Key::Mic, "SiR Mic")]);
        in_turn(&mut c, &first);
        assert_eq!(*f.log.lock().unwrap(), ["attach 2", "attach 3", "attach 4"]);
        assert!(c.states(&first).values().all(|s| *s == CardState::On));
        // Chat renamed, mic switched off.
        f.log.lock().unwrap().clear();
        while c.step(&all(&[(Key::Channel(GAME), "SiR Game"), (Key::Channel(CHAT), "SiR Friends")])) {}
        assert_eq!(*f.log.lock().unwrap(), ["detach 3", "detach 4", "attach 3"]);
        assert_eq!(notes.lock().unwrap().last().unwrap().len(), 2);
        drop(c);
        assert_eq!(*f.ports.lock().unwrap(), [other], "someone else's device was touched");
        assert!(notes.lock().unwrap().last().unwrap().is_empty());
    }

    #[test]
    fn a_crash_is_cleaned_up_without_touching_others() {
        let f = Fake::default();
        let p = |port, tcp, bus: &str| Plugged { port, tcp, bus: bus.into() };
        // Port 2 went to another program since; port 3 is still ours.
        *f.ports.lock().unwrap() = vec![p(1, 3240, "1-1"), p(2, 3240, "1-2"), p(3, 50_000, "1-2")];
        let left = [p(2, 50_000, "1-1"), p(3, 50_000, "1-2")];
        drop(Cards::new(Arc::new(f.clone()), Lines::default(), &left, Box::new(|_| {})));
        assert_eq!(*f.log.lock().unwrap(), ["detach 3"]);
    }

    #[test]
    fn a_failure_is_reported_and_not_repeated_at_once() {
        let f = Fake::default();
        f.refuse.store(true, Relaxed);
        let wanted = all(&[(Key::Mic, "SiR Mic")]);
        let mut c = cards(&f, &Lines::default(), &wanted);
        assert_eq!(c.states(&wanted)[&Key::Mic], CardState::Failed("no free port".into()));
        f.refuse.store(false, Relaxed);
        assert!(!c.step(&wanted), "tried again straight away");
        // Changing the name is a new start.
        let renamed = all(&[(Key::Mic, "SiR Voice")]);
        while c.step(&renamed) {}
        assert_eq!(c.states(&renamed)[&Key::Mic], CardState::On);
    }

    #[test]
    fn stopping_the_keeper_unplugs_everything() {
        let f = Fake::default();
        let k = Keeper::start(Arc::new(f.clone()), Lines::default(), Vec::new(), Box::new(|_| {}));
        let wanted = all(&[(Key::Channel(GAME), "SiR Game"), (Key::Mic, "SiR Mic")]);
        k.want(wanted);
        let start = Instant::now();
        while k.states().values().filter(|s| **s == CardState::On).count() < 2 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(k);
        assert!(f.ports.lock().unwrap().is_empty());
    }

    /// A driver that answers only when told to, and keeps count.
    #[derive(Clone, Default)]
    struct Held {
        fake: Fake,
        open: Arc<AtomicBool>,
        now: Arc<AtomicU32>,
        /// Which ones were asked for, and how many were being asked for then.
        asked: Arc<Mutex<Vec<(String, u32)>>>,
        bad: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Driver for Held {
        fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String> {
            let n = self.now.fetch_add(1, Relaxed) + 1;
            self.asked.lock().unwrap().push((bus.into(), n));
            let end = Instant::now() + Duration::from_secs(10);
            while !self.open.load(Relaxed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            let r = if self.bad.lock().unwrap().contains(&bus) { Err("not now".into()) } else { self.fake.attach(tcp, bus) };
            self.now.fetch_sub(1, Relaxed);
            r
        }
        fn detach(&self, port: u32) -> Result<(), String> {
            self.fake.detach(port)
        }
        fn attached(&self) -> Result<Vec<Plugged>, String> {
            self.fake.attached()
        }
    }

    fn eight() -> Vec<Wanted> {
        (0..8).map(|i| (Key::Channel(i), format!("SiR {i}"), Format::default())).collect()
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_driver_that_is_slow_holds_up_nobody_for_long() {
        let (d, wanted) = (Held::default(), eight());
        let mut c = Cards::new(Arc::new(d.clone()), Lines::default(), &[], Box::new(|_| {})).unwrap();
        until("not all were asked for", || c.step(&wanted) && d.now.load(Relaxed) == 8);
        assert!(c.step(&wanted) && c.states(&wanted).values().all(|s| *s == CardState::Starting));
        d.open.store(true, Relaxed);
        while c.step(&wanted) {}
        assert!(c.states(&wanted).values().all(|s| *s == CardState::On));
        assert_eq!(d.asked.lock().unwrap().len(), 8, "asked twice");
        // Each is still the device it was, whatever port it got.
        let mut serials: Vec<String> = (0..8).map(|i| connect(&d.fake, i).text(3)).collect();
        let mut want: Vec<String> = wanted.iter().map(|w| w.0.serial(&w.1)).collect();
        (serials.sort(), want.sort());
        assert_eq!(serials, want);
    }

    /// Windows gets time for each, also when one is refused, lost or added later.
    #[test]
    fn they_come_one_shortly_after_the_other() {
        #[derive(Clone, Default)]
        struct Timed(Fake, Arc<Mutex<Vec<(Instant, Instant)>>>);
        impl Driver for Timed {
            fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String> {
                let start = Instant::now();
                std::thread::sleep(Duration::from_millis(3));
                let r = if bus == "1-3" { Err("not now".into()) } else { self.0.attach(tcp, bus) };
                self.1.lock().unwrap().push((start, Instant::now()));
                r
            }
            fn detach(&self, port: u32) -> Result<(), String> {
                self.0.detach(port)
            }
            fn attached(&self) -> Result<Vec<Plugged>, String> {
                self.0.attached()
            }
        }
        let (d, wanted) = (Timed::default(), eight());
        let mut c = Cards::new(Arc::new(d.clone()), Lines::default(), &[], Box::new(|_| {})).unwrap();
        while c.step(&wanted[..6]) {}
        c.lost(Key::Channel(1));
        c.lost(Key::Channel(4));
        while c.step(&wanted) {}
        assert!(c.states(&wanted).values().all(|s| *s == CardState::On));
        let times = d.1.lock().unwrap();
        assert_eq!(times.len(), 6 + 1 + 2 + 2);
        for t in times.windows(2) {
            assert!(t[1].0 >= t[0].1 + APART - Duration::from_millis(1), "only {:?} apart", t[1].0 - t[0].1);
        }
    }

    /// The third is refused, then refused again by itself, and left alone after that.
    #[test]
    fn one_that_fails_holds_up_nobody() {
        for refusals in [1, 2] {
            let (d, wanted) = (Held::default(), eight());
            *d.bad.lock().unwrap() = ["1-3", "1-9"][..refusals].to_vec();
            let mut c = Cards::new(Arc::new(d.clone()), Lines::default(), &[], Box::new(|_| {})).unwrap();
            until("not all were asked for", || c.step(&wanted) && d.now.load(Relaxed) == 8);
            d.open.store(true, Relaxed);
            while c.step(&wanted) {}
            let states = c.states(&wanted);
            let third = if refusals == 1 { CardState::On } else { CardState::Failed("not now".into()) };
            assert_eq!(states[&Key::Channel(2)], third);
            assert_eq!(states.values().filter(|s| **s == CardState::On).count(), 9 - refusals);
            let asked = d.asked.lock().unwrap();
            assert_eq!((asked.len(), &asked[8]), (9, &("1-9".to_string(), 1)), "the second try is by itself");
        }
    }

    #[test]
    fn quitting_while_all_are_starting_leaves_nothing_behind() {
        let (d, noted) = (Held::default(), Arc::new(Mutex::new(Vec::new())));
        *d.bad.lock().unwrap() = vec!["1-5"];
        let n = noted.clone();
        let k = Keeper::start(Arc::new(d.clone()), Lines::default(), Vec::new(), Box::new(move |p| *n.lock().unwrap() = p));
        k.want(eight());
        until("not all were asked for", || d.now.load(Relaxed) == 8);
        let quit = std::thread::spawn(move || drop(k));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!quit.is_finished(), "left before the driver was done");
        d.open.store(true, Relaxed);
        quit.join().unwrap();
        assert!(d.fake.ports.lock().unwrap().is_empty() && noted.lock().unwrap().is_empty());
        assert_eq!(d.fake.log.lock().unwrap().iter().filter(|l| l.starts_with("detach")).count(), 7);
        assert_eq!(d.asked.lock().unwrap().len(), 8, "started another one while quitting");
    }

    /// A driver that is slow and now and then refuses.
    #[derive(Clone)]
    struct Slow(Fake, Arc<AtomicU32>);

    impl Driver for Slow {
        fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String> {
            let n = self.1.fetch_add(1, Relaxed).wrapping_mul(2654435761) >> 16;
            std::thread::sleep(Duration::from_millis(n as u64 % 9));
            if n % 7 == 0 { Err("not now".into()) } else { self.0.attach(tcp, bus) }
        }
        fn detach(&self, port: u32) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(1));
            self.0.detach(port)
        }
        fn attached(&self) -> Result<Vec<Plugged>, String> {
            self.0.attached()
        }
    }

    /// Closed at any moment of the start, also in the middle of plugging in.
    #[test]
    fn hundreds_of_starts_and_quick_ends_leave_nothing_behind() {
        let starts: Vec<_> = (0..8u32).map(|lane| std::thread::spawn(move || {
            for i in 0..60 {
                let (f, noted) = (Fake::default(), Arc::new(Mutex::new(Vec::new())));
                let n = noted.clone();
                let k = Keeper::start(Arc::new(Slow(f.clone(), Arc::new(AtomicU32::new(lane * 1000 + i * 10)))), Lines::default(), Vec::new(), Box::new(move |p| *n.lock().unwrap() = p));
                let wanted = all(&[(Key::Channel(GAME), "SiR Game"), (Key::Channel(CHAT), "SiR Chat"), (Key::Mic, "SiR Mic"), (Key::Channel(2), "SiR Media")]);
                k.want(wanted.clone());
                if i % 6 == 0 {
                    // This one may finish. A refusal holds up none of the others.
                    let end = Instant::now() + Duration::from_secs(10);
                    while k.states().len() < 4 || k.states().values().any(|s| *s == CardState::Starting) {
                        assert!(Instant::now() < end, "stuck at {:?}", k.states());
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let on = k.states().values().filter(|s| **s == CardState::On).count();
                    assert_eq!(on, f.ports.lock().unwrap().len());
                } else {
                    std::thread::sleep(Duration::from_millis((i * 7 % 40) as u64));
                }
                drop(k);
                assert!(f.ports.lock().unwrap().is_empty() && noted.lock().unwrap().is_empty(), "left behind");
            }
        })).collect();
        starts.into_iter().for_each(|s| s.join().unwrap());
    }

    #[test]
    fn reads_the_drivers_list_and_version() {
        let text = "Imported USB devices\r\n====================\r\nPort 01: device in use at High Speed(480Mbps)\r\n         unknown vendor : unknown product (1209:000a)\r\n           -> usbip://127.0.0.1:50123/1-2\r\n           -> remote bus/dev: 001/001\r\n           -> serial: \r\n           -> mode: low-latency\r\nPort 12: device in use at Super Speed\r\n         Some : Disk (0781:5581)\r\n           -> usbip://192.168.1.9:3240/3-2\r\n           -> remote bus/dev: 003/002\r\n";
        assert_eq!(parse_ports(text), [Plugged { port: 1, tcp: 50123, bus: "1-2".into() }]);
        for (v, ok) in [("0.9.8.1\r\n", true), ("0.9.9.0", true), ("1.0", true), ("0.9.7.8", false), ("0.9.8.0", false), ("", false), ("x", false)] {
            assert_eq!(version_is_enough(v), ok, "{v}");
        }
    }
}

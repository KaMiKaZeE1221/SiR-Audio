//! The dashboard: a small web server, so that a phone or tablet in the same home
//! network can be a remote control. It has threads of its own and never waits for
//! or holds up the audio threads.
mod catalog;
pub mod protocol;
mod server;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::backup::Pages;
use crate::config::Action;
use crate::press::Holds;

pub use server::{loopback, start};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, port: 47800 }
    }
}

/// One of this PC's addresses in a home network.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub ip: Ipv4Addr,
    pub prefix: u8,
}

impl Place {
    /// Whether an address is in the same network, and that network a private one.
    pub fn neighbour(&self, other: Ipv4Addr) -> bool {
        let mask = u32::MAX.checked_shl(32 - self.prefix.min(32) as u32).unwrap_or(0);
        let private = |ip: Ipv4Addr| ip.is_private() || ip.is_loopback();
        private(self.ip) && private(other) && u32::from(self.ip) & mask == u32::from(other) & mask
    }
}

/// What this PC's network allows right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Access {
    Ready(Vec<Place>),
    /// Windows Firewall has no rule for the dashboard yet.
    Firewall,
    NoNetwork,
}

/// How the dashboard is doing, for its page in the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Report {
    #[default]
    Off,
    Starting,
    Open(Vec<SocketAddrV4>),
    Waiting(Access),
    Failed(String),
}

/// Brings all settings into the range that the page and the window allow.
pub(crate) fn in_range(c: &mut crate::config::Config) {
    catalog::in_range(&catalog::APP, c);
    c.params.channels.iter_mut().for_each(|ch| catalog::in_range(&catalog::STRIP, &mut ch.strip));
    c.params.mics_mut().for_each(|m| catalog::in_range(&catalog::VOICE, m));
}

/// A phone or tablet that was paired.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Only a hash: the file is no use to someone who reads it.
    token: String,
    pub view_only: bool,
    /// Seconds since 1970.
    pub seen: u64,
    /// Its own pages and look, made and read by the page.
    pub layout: Value,
}

/// A page that was kept as a layout, for every paired device to use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub id: u32,
    pub name: String,
    /// Its tiles, made and read by the page.
    pub page: Value,
}

pub const MAX_SAVED: usize = 24;

impl Saved {
    /// Whether a page could have made this: the largest takes about 6 KB.
    pub fn fits(page: &Value) -> bool {
        page.is_object() && page.to_string().len() <= 16 * 1024
    }

    /// Brings a list from somewhere else into order.
    pub fn clean(list: &mut Vec<Self>) {
        let mut seen = Vec::new();
        list.retain_mut(|l| {
            let ok = l.id < 1_000_000_000 && !seen.contains(&l.id) && Self::fits(&l.page);
            seen.push(l.id);
            l.name = protocol::tidy(&l.name, 24).unwrap_or_else(|| "Layout".into());
            ok
        });
        list.truncate(MAX_SAVED);
    }
}

const WAITING: &str = "dashboard-pages.json";
pub const MAX_DEVICES: usize = 32;
/// How long a code can be used, and how many wrong ones end it early.
pub const CODE_LIFE: Duration = Duration::from_secs(180);
const TRIES: u32 = 5;

struct Pairing {
    code: String,
    secret: String,
    until: Instant,
    tries: u32,
}

/// What the settings page shows while a code can be used.
#[derive(Clone, Debug)]
pub struct Offer {
    pub code: String,
    /// For the QR code: longer, so it can't be guessed at all.
    pub secret: String,
    pub left: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Wrong,
    /// No code is waiting: never asked for, used, too old or guessed at too often.
    Closed,
    Full,
}

#[derive(Default)]
struct Inner {
    devices: Vec<Device>,
    pairing: Option<Pairing>,
    report: Report,
    /// Open pages per device id.
    online: HashMap<String, usize>,
    /// Pages from an import, for devices that aren't paired here yet.
    waiting: Vec<Pages>,
    /// How often the pages of a device were changed from here.
    changed: HashMap<String, u32>,
}

pub struct Remote {
    inner: Mutex<Inner>,
    path: Option<PathBuf>,
    /// Asks for another look at the network and the firewall.
    pub recheck: AtomicBool,
    cache: Mutex<protocol::Cache>,
    /// What is held down on some page, by the number of its connection.
    holds: Mutex<Holds<(u64, Action)>>,
    lines: AtomicU64,
    /// One sound file comes in at a time.
    receiving: Mutex<()>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("Windows has random numbers");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Names come from the network, so nothing odd is let in.
pub fn clean_name(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.trim().is_empty() { "New device".into() } else { s.trim().into() }
}

impl Remote {
    pub fn new(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let devices = match text.as_deref().map(serde_json::from_str::<Vec<Device>>) {
            Some(Ok(d)) => d,
            Some(Err(_)) => {
                // Kept instead of overwritten.
                if let Some(p) = &path {
                    let _ = std::fs::rename(p, p.with_extension("broken.json"));
                }
                Vec::new()
            }
            None => Vec::new(),
        };
        let waiting = path.as_ref().and_then(|p| serde_json::from_slice(&std::fs::read(p.with_file_name(WAITING)).ok()?).ok()).unwrap_or_default();
        Self {
            inner: Mutex::new(Inner { devices, waiting, ..Default::default() }),
            path,
            recheck: AtomicBool::new(false),
            cache: Mutex::default(),
            holds: Mutex::default(),
            lines: AtomicU64::new(0),
            receiving: Mutex::new(()),
        }
    }

    fn change<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.inner.lock().unwrap();
        let before = g.devices.clone();
        let r = f(&mut g);
        if g.devices != before {
            if let (Some(p), Ok(text)) = (&self.path, serde_json::to_string_pretty(&g.devices)) {
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let tmp = p.with_extension("tmp");
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(tmp, p);
                }
            }
        }
        r
    }

    /// What every paired device made for itself.
    pub fn pages(&self) -> Vec<Pages> {
        self.inner.lock().unwrap().devices.iter().map(|d| Pages { id: d.id.clone(), name: d.name.clone(), layout: d.layout.clone() }).collect()
    }

    pub fn waiting(&self) -> Vec<Pages> {
        self.inner.lock().unwrap().waiting.clone()
    }

    fn keep_waiting(&self, list: Vec<Pages>) {
        if let Some(p) = self.path.as_ref().map(|p| p.with_file_name(WAITING)) {
            if list.is_empty() {
                let _ = std::fs::remove_file(p);
            } else if let Ok(text) = serde_json::to_vec(&list) {
                let _ = std::fs::write(p, text);
            }
        }
        self.inner.lock().unwrap().waiting = list;
    }

    /// Gives paired devices these pages. Their open pages load again.
    pub fn set_pages(&self, list: &[Pages], waiting: Vec<Pages>) {
        self.change(|g| {
            for p in list {
                if let Some(d) = g.devices.iter_mut().find(|d| d.id == p.id && d.layout != p.layout) {
                    d.layout = p.layout.clone();
                    *g.changed.entry(d.id.clone()).or_default() += 1;
                }
            }
        });
        self.keep_waiting(waiting);
    }

    /// The same from another PC's file: devices are known by their number or
    /// their name. Tells how many have to be paired first.
    pub fn bring_pages(&self, list: &[Pages]) -> usize {
        let here = self.pages();
        let (mut found, mut waiting) = (Vec::<Pages>::new(), Vec::new());
        for p in list {
            let mut same = here.iter().filter(|h| h.name == p.name);
            let one = same.next().filter(|_| same.next().is_none());
            match here.iter().find(|h| h.id == p.id).or(one) {
                Some(h) if found.iter().all(|f| f.id != h.id) => found.push(Pages { id: h.id.clone(), ..p.clone() }),
                _ => waiting.push(p.clone()),
            }
        }
        let n = waiting.len();
        self.set_pages(&found, waiting);
        n
    }

    fn changed(&self, id: &str) -> u32 {
        self.inner.lock().unwrap().changed.get(id).copied().unwrap_or(0)
    }

    pub fn report(&self) -> Report {
        self.inner.lock().unwrap().report.clone()
    }

    fn set_report(&self, r: Report) {
        let mut g = self.inner.lock().unwrap();
        if g.report != r {
            note!("Dashboard: {}", match &r {
                Report::Off => "off".into(),
                Report::Starting => "starting".into(),
                Report::Open(a) => format!("open on {}", a.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")),
                Report::Waiting(why) => format!("waiting ({why:?})"),
                Report::Failed(e) => format!("couldn't open: {e}"),
            });
            g.report = r;
        }
    }

    /// Every paired device, and whether its page is open.
    pub fn devices(&self) -> Vec<(Device, bool)> {
        let g = self.inner.lock().unwrap();
        g.devices.iter().map(|d| (d.clone(), g.online.contains_key(&d.id))).collect()
    }

    pub fn rename(&self, id: &str, name: &str) {
        self.with(id, |d| d.name = clean_name(name));
    }

    pub fn set_view_only(&self, id: &str, on: bool) {
        self.with(id, |d| d.view_only = on);
    }

    /// Its pages close by themselves right after.
    pub fn remove(&self, id: &str) {
        self.change(|g| g.devices.retain(|d| d.id != id));
        note!("Dashboard: a device was removed");
    }

    fn with(&self, id: &str, f: impl FnOnce(&mut Device)) {
        self.change(|g| {
            if let Some(d) = g.devices.iter_mut().find(|d| d.id == id) {
                f(d);
            }
        });
    }

    fn device(&self, id: &str) -> Option<Device> {
        self.inner.lock().unwrap().devices.iter().find(|d| d.id == id).cloned()
    }

    fn device_with(&self, token: &str) -> Option<Device> {
        let h = hash(token);
        self.inner.lock().unwrap().devices.iter().find(|d| d.token == h).cloned()
    }

    /// Counts an open page for as long as the result lives.
    fn arrive(&self, id: &str) -> Online<'_> {
        self.with(id, |d| d.seen = now());
        *self.inner.lock().unwrap().online.entry(id.into()).or_default() += 1;
        Online(self, id.into())
    }

    /// Makes a new code; an earlier one stops working.
    pub fn offer(&self) {
        let code = format!("{:06}", u32::from_le_bytes(random()) % 1_000_000);
        let p = Pairing { code, secret: hex(&random::<16>()), until: Instant::now() + CODE_LIFE, tries: 0 };
        self.inner.lock().unwrap().pairing = Some(p);
    }

    pub fn take_back_offer(&self) {
        self.inner.lock().unwrap().pairing = None;
    }

    pub fn offered(&self) -> Option<Offer> {
        let mut g = self.inner.lock().unwrap();
        g.pairing.take_if(|p| Instant::now() >= p.until);
        g.pairing.as_ref().map(|p| Offer { code: p.code.clone(), secret: p.secret.clone(), left: p.until - Instant::now() })
    }

    /// Exchanges a code for a token that this device keeps from now on.
    fn pair(&self, given: &str, name: &str) -> Result<String, Refused> {
        let (token, rest) = self.pair_up(given, name)?;
        if let Some(rest) = rest {
            self.keep_waiting(rest);
        }
        Ok(token)
    }

    /// Also which imported pages still wait, if this device took some.
    #[allow(clippy::type_complexity)]
    fn pair_up(&self, given: &str, name: &str) -> Result<(String, Option<Vec<Pages>>), Refused> {
        self.change(|g| {
            g.pairing.take_if(|p| Instant::now() >= p.until);
            let p = g.pairing.as_mut().ok_or(Refused::Closed)?;
            // Compared by hash, so that the time it takes gives nothing away.
            let given = hash(given);
            if given != hash(&p.code) && given != hash(&p.secret) {
                p.tries += 1;
                if p.tries >= TRIES {
                    g.pairing = None;
                    note!("Dashboard: too many wrong codes, so the code was withdrawn");
                }
                return Err(Refused::Wrong);
            }
            if g.devices.len() >= MAX_DEVICES {
                return Err(Refused::Full);
            }
            g.pairing = None;
            let token = hex(&random::<32>());
            let name = clean_name(name);
            note!("Dashboard: paired {name}");
            let own = g.waiting.iter().position(|p| p.name == name).map(|i| g.waiting.remove(i));
            let rest = own.is_some().then(|| g.waiting.clone());
            let layout = own.map_or_else(|| serde_json::json!({ "mode": "basic" }), |p| p.layout);
            g.devices.push(Device { id: hex(&random::<8>()), name, token: hash(&token), seen: now(), layout, ..Default::default() });
            Ok((token, rest))
        })
    }

    /// Made-up devices and an address, for pictures of the settings page.
    pub fn pretend(&self, report: Report) {
        let mut g = self.inner.lock().unwrap();
        g.report = report;
        g.devices = [("Galaxy S25", false, 0), ("Kitchen tablet", true, 7300)].into_iter().map(|(name, view_only, past)| Device { id: name.into(), name: name.into(), view_only, seen: now() - past, ..Default::default() }).collect();
        g.online.insert("Galaxy S25".into(), 1);
    }

    #[cfg(test)]
    fn age_offer(&self) {
        self.inner.lock().unwrap().pairing.as_mut().unwrap().until = Instant::now();
    }
}

struct Online<'a>(&'a Remote, String);

impl Drop for Online<'_> {
    fn drop(&mut self) {
        let mut g = self.0.inner.lock().unwrap();
        if let Some(n) = g.online.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                g.online.remove(&self.1);
            }
        }
    }
}

/// "3 minutes ago"
pub fn ago(then: u64) -> String {
    let s = now().saturating_sub(then);
    let (n, unit) = match s {
        0..60 => return "just now".into(),
        60..3600 => (s / 60, "minute"),
        3600..86_400 => (s / 3600, "hour"),
        _ => (s / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests;

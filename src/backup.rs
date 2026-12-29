//! All settings in one file, to keep or to take to another PC, and back in.
//!
//! The file starts with `MARK`, the length of the description and its SHA-256.
//! Then comes the description as JSON, and after it the sound files, one behind
//! the other and just as they are. Nothing is packed, so nothing can swell up,
//! and no name in it is ever used as a path. Whoever made it isn't trusted.
use crate::config::*;
use crate::disguises::{self, DisguiseId, OWN};
use crate::params::*;
use crate::presets;
use crate::sounds::{decode, pcm, plain, Route, Sound, SoundId, MAX_SOUNDS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ENDING: &str = "siraudio";
const MARK: &[u8; 16] = b"SiRAudioSettings";
/// Of this file, not of the settings in it.
const FORMAT: u32 = 1;
const HEAD: usize = 16 + 4 + 32;
const MOST_TEXT: usize = 16 * 1024 * 1024;
const MOST_PRESETS: usize = 500;
const MOST_RULES: usize = 5000;
const MOST_PAGES: usize = 64;
/// Ids beyond this only come from someone who wants to see what happens.
const MOST_ID: u32 = 1_000_000_000;

/// What can be brought in by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Mixer,
    Apps,
    Presets,
    Voices,
    Sounds,
    Keys,
    Looks,
    Devices,
    Pages,
    General,
}

impl Part {
    pub const ALL: [Self; 10] = [Self::Mixer, Self::Apps, Self::Presets, Self::Voices, Self::Sounds, Self::Keys, Self::Looks, Self::Devices, Self::Pages, Self::General];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mixer => "Channels, mics and effects",
            Self::Apps => "Which app plays where",
            Self::Presets => "My equalizer presets",
            Self::Voices => "My voices",
            Self::Sounds => "Soundboard",
            Self::Keys => "Keyboard shortcuts",
            Self::Looks => "Appearance and volume display",
            Self::Devices => "Headphones, mic and SiR devices",
            Self::Pages => "Pages and layouts of the web dashboard",
            Self::General => "General settings",
        }
    }
}

/// What the user picked in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub parts: Vec<Part>,
    /// Keep the voices and sounds that are here, and add those of the file.
    pub add_voices: bool,
    pub add_sounds: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self { parts: Part::ALL.to_vec(), add_voices: false, add_sounds: false }
    }
}

impl Choice {
    pub fn has(&self, p: Part) -> bool {
        self.parts.contains(&p)
    }
}

/// The pages that one phone or tablet made for itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pages {
    pub id: String,
    pub name: String,
    pub layout: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    name: String,
    size: u64,
    sha: String,
    /// It is in this file, and not just named.
    here: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Head {
    format: u32,
    version: String,
    made: u64,
    config: Value,
    autostart: bool,
    pages: Vec<Pages>,
    files: Vec<Entry>,
}

/// A file that was read, before anything is done with it.
#[derive(Clone, Debug)]
pub struct Found {
    path: PathBuf,
    pub version: String,
    /// Seconds since 1970.
    pub made: u64,
    pub config: Config,
    pub autostart: bool,
    pub pages: Vec<Pages>,
    /// With where they are in the file.
    files: Vec<(Entry, u64)>,
}

/// What the window shows while something is going on.
#[derive(Clone, Debug, Default)]
pub enum Stage {
    #[default]
    Idle,
    Busy(String),
    /// Waits for the user's choice.
    Ready(Box<Found>),
    /// With what should be known about it.
    Done(Vec<String>),
    Failed(String),
}

#[derive(Default)]
pub struct Desk {
    stage: Mutex<Stage>,
    stop: AtomicBool,
}

impl Desk {
    pub fn stage(&self) -> Stage {
        self.stage.lock().unwrap().clone()
    }

    pub fn set(&self, s: Stage) {
        *self.stage.lock().unwrap() = s;
    }

    fn say(&self, s: impl Into<String>) {
        self.set(Stage::Busy(s.into()));
    }

    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }

    fn go_on(&self) -> Result<(), String> {
        if self.stop.load(Relaxed) { Err("Cancelled. Nothing was changed.".into()) } else { Ok(()) }
    }
}

/// How things were before the last import.
#[derive(Clone, Serialize, Deserialize)]
struct Before {
    made: u64,
    /// The import was undone, so this is how it was with it.
    undone: bool,
    config: Config,
    autostart: bool,
    pages: Vec<Pages>,
    waiting: Vec<Pages>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Stands for the Windows id of a device: enough to know it again on the same
/// PC, and nothing that tells one PC from another.
fn cover(id: &str) -> String {
    format!("#{}", &hex(&Sha256::digest(id.as_bytes()))[..16])
}

/// "1.4 MB"
pub fn size(n: u64) -> String {
    match n {
        0..100_000 => format!("{} KB", n.div_ceil(1000)),
        100_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}

/// Every reference to a device in there.
fn devices(c: &mut Config) -> impl Iterator<Item = &mut DeviceRef> {
    let d = &mut c.devices;
    let own = [&mut d.output, &mut d.mic, &mut d.mic_out, &mut d.stream_out, &mut d.spare].into_iter().flatten();
    own.chain(c.params.voices.iter_mut().flat_map(|v| &mut v.feeds).filter_map(|f| if let Source::Device(d) = &mut f.from { Some(d) } else { None }))
}

/// Settings without what belongs only to this PC or this moment.
fn travelling(mut c: Config) -> Config {
    let usual = Config::default();
    (c.undo, c.moved, c.running, c.guessed, c.lost_keys) = (None, usual.moved, false, false, Vec::new());
    (c.cards.plugged, c.cards.defaults, c.cards.chosen) = (Vec::new(), None, Default::default());
    c.sounds.gone.clear();
    c.dashboard.on = false;
    c.popup.screen = c.popup.screen.map(|s| cover(&s));
    devices(&mut c).for_each(|d| d.id = cover(&d.id));
    c
}

/// The sound files that are used, each once.
fn used(c: &Config) -> Vec<String> {
    let mut all: Vec<String> = c.sounds.sounds().map(|s| s.file.clone()).filter(|f| plain(f)).collect();
    all.sort();
    all.dedup();
    all
}

fn fingerprint(mut f: impl Read) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut b = vec![0; 256 * 1024];
    loop {
        match f.read(&mut b)? {
            0 => return Ok(hex(&h.finalize())),
            n => h.update(&b[..n]),
        }
    }
}

/// How many sound files there are, and how large they are together.
pub fn audio(state: &State) -> (usize, u64) {
    let files = state.peek(used);
    let sizes = files.iter().filter_map(|f| Some(std::fs::metadata(state.sounds.folder()?.join(f)).ok()?.len()));
    sizes.fold((0, 0), |(n, sum), s| (n + 1, sum + s))
}

/// Writes everything to a file. Tells how large it became.
pub fn export(state: &State, to: &Path, with_audio: bool, autostart: bool) -> Result<u64, String> {
    let config = state.get();
    let folder = state.sounds.folder();
    let mut files = Vec::new();
    for name in used(&config) {
        state.moving.go_on()?;
        // One that is gone is left out; its sound stays, so that nothing is lost.
        let Some(f) = folder.and_then(|d| File::open(d.join(&name)).ok()) else { continue };
        let size = f.metadata().map_or(0, |m| m.len());
        let Ok(sha) = fingerprint(f) else { continue };
        files.push(Entry { name, size, sha, here: with_audio });
    }
    let pages = state.remote.pages();
    let mut config = travelling(config);
    config.stow_keys();
    let head = Head { format: FORMAT, version: env!("CARGO_PKG_VERSION").into(), made: now(), config: serde_json::to_value(&config).map_err(|e| e.to_string())?, autostart, pages, files };
    let text = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = to.with_file_name(name);
    let write = || -> Result<u64, String> {
        let bad = |e: std::io::Error| format!("The file couldn't be written. {}", reason(&e));
        let mut f = File::create(&part).map_err(bad)?;
        for b in [&MARK[..], &(text.len() as u32).to_le_bytes(), &Sha256::digest(&text), &text] {
            f.write_all(b).map_err(bad)?;
        }
        let mut sum = (HEAD + text.len()) as u64;
        let list: Vec<_> = head.files.iter().filter(|e| e.here).collect();
        for (i, e) in list.iter().enumerate() {
            state.moving.go_on()?;
            state.moving.say(format!("Saving sound {} of {}\u{2026}", i + 1, list.len()));
            let from = folder.and_then(|d| File::open(d.join(&e.name)).ok()).ok_or("A sound file was removed meanwhile. Try again.")?;
            let n = std::io::copy(&mut from.take(e.size), &mut f).map_err(bad)?;
            if n != e.size {
                return Err("A sound file was changed meanwhile. Try again.".into());
            }
            sum += n;
        }
        f.sync_all().map_err(bad)?;
        drop(f);
        std::fs::rename(&part, to).map_err(bad)?;
        Ok(sum)
    };
    let r = write();
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

fn reason(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match e.kind() {
        StorageFull | QuotaExceeded => "The disk is full.",
        PermissionDenied | ReadOnlyFilesystem => "Windows doesn't allow it there.",
        NotFound => "That folder is gone.",
        _ => "Is the disk still connected?",
    }
}

const NOT_OURS: &str = "That isn't a file with SiR Audio's settings.";
const BROKEN: &str = "The file is damaged, so nothing was changed.";
const NEWER: &str = "The file was made by a newer version of SiR Audio. Update this one first.";

/// Reads what is in a file. Changes nothing.
pub fn look(path: &Path) -> Result<Found, String> {
    let mut f = File::open(path).map_err(|_| "The file can't be opened.")?;
    let len = f.metadata().map_err(|_| "The file can't be opened.")?.len();
    let mut start = [0; HEAD];
    f.read_exact(&mut start).map_err(|_| NOT_OURS)?;
    if start[..16] != MARK[..] {
        return Err(NOT_OURS.into());
    }
    let n = u32::from_le_bytes(start[16..20].try_into().unwrap()) as usize;
    if n > MOST_TEXT || (HEAD + n) as u64 > len {
        return Err(BROKEN.into());
    }
    let mut text = vec![0; n];
    f.read_exact(&mut text).map_err(|_| BROKEN)?;
    if Sha256::digest(&text)[..] != start[20..] {
        return Err(BROKEN.into());
    }
    let v: Value = serde_json::from_slice(&text).map_err(|_| BROKEN)?;
    if v["format"].as_u64().is_none_or(|n| n > FORMAT as u64) || v["config"]["format"].as_u64().is_some_and(|n| n > crate::config::FORMAT as u64) {
        return Err(NEWER.into());
    }
    let head: Head = serde_json::from_value(v).map_err(|_| BROKEN)?;
    if !head.config.is_object() {
        return Err(BROKEN.into());
    }
    let (mut config, _) = Config::read(&head.config.to_string()).map_err(|_| BROKEN)?;
    clean(&mut config);
    if head.files.len() > MAX_SOUNDS || head.pages.len() > MOST_PAGES {
        return Err(BROKEN.into());
    }
    let mut at = (HEAD + n) as u64;
    let mut files: Vec<(Entry, u64)> = Vec::new();
    for e in head.files {
        let known = files.iter().any(|f| f.0.name == e.name);
        if e.size > decode::MOST_BYTES || known || !plain(&e.name) || e.sha.len() != 64 {
            return Err(BROKEN.into());
        }
        let here = at;
        if e.here {
            at += e.size;
        }
        files.push((e, here));
    }
    // Cut short, or with something hidden behind it.
    if at != len {
        return Err(BROKEN.into());
    }
    let pages = head.pages.into_iter().filter(|p| p.layout.is_object() && p.layout.to_string().len() <= 64 * 1024).map(|p| Pages { name: crate::remote::clean_name(&p.name), ..p }).collect();
    let version = head.version.chars().filter(|c| c.is_ascii_alphanumeric() || ".-".contains(*c)).take(20).collect();
    Ok(Found { path: path.into(), version, made: head.made.min(now()), config, autostart: head.autostart, pages, files })
}

fn line(s: &mut String, or: &str) {
    let t: String = s.chars().filter(|c| !c.is_control()).take(60).collect();
    *s = if t.trim().is_empty() { or.into() } else { t };
}

fn within(v: &mut f32, r: std::ops::RangeInclusive<f32>, or: f32) {
    *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { or };
}

fn clean_eq(e: &mut Eq) {
    let usual = Eq::default();
    let wide = wide_flat();
    let bands = e.bands.iter_mut().zip(usual.bands);
    for (b, u) in bands.chain(e.wide.iter_mut().flat_map(|w| w.iter_mut()).zip(wide.iter().copied())) {
        within(&mut b.freq, range::WIDE_FREQ, u.freq);
        within(&mut b.gain, range::BAND, 0.0);
        within(&mut b.q, 0.1..=20.0, u.q);
    }
    for v in [&mut e.bass, &mut e.voice, &mut e.treble] {
        within(v, range::QUICK, 0.0);
    }
    e.advanced &= e.wide.is_some();
    line(&mut e.preset, "Custom");
    line(&mut e.other_preset, "Custom");
}

/// Brings everything into the range that the window would allow.
fn clean(c: &mut Config) {
    crate::remote::in_range(c);
    let p = &mut c.params;
    for f in [&mut p.master, &mut p.stream_master] {
        within(&mut f.level, range::PART, 1.0);
    }
    within(&mut p.chatmix, -1.0..=1.0, 0.0);
    let mut seen = Vec::new();
    let mut fresh = |id: ChannelId| {
        let ok = id < MOST_ID && !seen.contains(&id);
        seen.push(id);
        ok
    };
    p.channels.retain(|ch| fresh(ch.id));
    p.channels.truncate(MAX_CHANNELS);
    p.voices.retain(|v| fresh(v.id));
    p.next_id = p.next_id.min(MOST_ID);
    for ch in &mut p.channels {
        line(&mut ch.name, "Channel");
        within(&mut ch.strip.monitor.level, range::PART, 1.0);
        within(&mut ch.strip.stream.level, range::PART, 1.0);
        clean_eq(&mut ch.strip.eq);
    }
    for v in &mut p.voices {
        line(&mut v.name, "Mic");
        v.feeds.iter_mut().for_each(|f| within(&mut f.level.level, range::PART, 1.0));
    }
    for m in p.mics_mut() {
        within(&mut m.out.level, range::PART, 1.0);
        within(&mut m.stream.level, range::PART, 1.0);
        clean_eq(&mut m.eq);
    }
    p.disguises.retain(|d| d.id < MOST_ID);
    p.tidy();
    devices(c).for_each(|d| line(&mut d.name, "Unknown device"));
    c.presets = std::mem::take(&mut c.presets).into_iter().take(MOST_PRESETS).filter_map(|p| presets::from_text(&presets::to_text(&p), p.kind)).collect();
    while c.rules.len() > MOST_RULES {
        c.rules.pop_last();
    }
    c.rules.retain(|exe, _| exe.len() <= 260 && plain(exe));
    let mut keys = std::mem::take(&mut c.hotkeys);
    keys.retain(|k| k.1.allowed() && (1..=0xFE).contains(&k.1.key));
    keys.truncate(2000);
    keys.into_iter().for_each(|(a, k)| c.bind(a, Some(k)));
    c.lost_keys.clear();
    let b = &mut c.sounds;
    b.boards.retain(|b| b.id < MOST_ID);
    b.next_id = b.next_id.min(MOST_ID);
    b.tidy();
    for b in &mut b.boards {
        line(&mut b.name, "Sounds");
        b.sounds.retain(|s| s.id < MOST_ID);
        b.sounds.iter_mut().for_each(|s| line(&mut s.name, "Sound"));
    }
    if let Spot::Own(x, y) = &mut c.popup.spot {
        within(x, range::PART, 0.5);
        within(y, range::PART, 0.5);
    }
    if let Spot::At(x, y) = &mut c.popup.spot {
        (*x, *y) = ((*x).min(2), (*y).min(2));
    }
    crate::remote::Saved::clean(&mut c.layouts);
    if c.dashboard.port < 1024 {
        c.dashboard.port = crate::remote::Settings::default().port;
    }
    c.cards.formats.truncate(200);
}

/// Numbers that mean the same thing here and there.
#[derive(Clone, Default)]
struct Link(Option<HashMap<u32, u32>>);

impl Link {
    /// The very same list on both sides.
    const SAME: Self = Self(None);

    /// By number where the name fits too, or else by name.
    fn by_name(from: &[(u32, String)], to: &[(u32, String)]) -> Self {
        let found = from.iter().filter_map(|(id, name)| {
            let same = to.iter().find(|t| t.0 == *id && t.1 == *name).or_else(|| to.iter().find(|t| t.1.eq_ignore_ascii_case(name)))
                // The four that come with the app are the same under any name.
                .or_else(|| to.iter().find(|t| t.0 == *id && *id <= AUX && name.starts_with('c') && t.1.starts_with('c')));
            Some((*id, same?.0))
        });
        Self(Some(found.collect()))
    }

    fn get(&self, id: u32) -> Option<u32> {
        match &self.0 {
            None => Some(id),
            Some(m) => m.get(&id).copied(),
        }
    }
}

/// Channels and added mics, which count together.
fn strips(p: &Params) -> Vec<(u32, String)> {
    p.channels.iter().map(|c| (c.id, format!("c{}", c.name))).chain(p.voices.iter().map(|v| (v.id, format!("m{}", v.name)))).collect()
}

fn own_voices(p: &Params) -> Vec<(u32, String)> {
    p.disguises.iter().map(|d| (d.id, d.name.clone())).collect()
}

fn sound_names(c: &Config) -> Vec<(u32, String)> {
    c.sounds.sounds().map(|s| (s.id, s.name.clone())).collect()
}

struct Links {
    strips: Link,
    voices: Link,
    sounds: Link,
}

impl Links {
    fn voice(&self, id: DisguiseId) -> Option<DisguiseId> {
        if id < OWN { Some(id) } else { self.voices.get(id) }
    }

    fn target(&self, t: Target) -> Option<Target> {
        Some(match t {
            Target::Channel(id) => Target::Channel(self.strips.get(id)?),
            Target::Voice(id) => Target::Voice(self.strips.get(id)?),
            t => t,
        })
    }

    fn action(&self, a: Action) -> Option<Action> {
        Some(match a {
            Action::Mute(t) => Action::Mute(self.target(t)?),
            Action::Up(t) => Action::Up(self.target(t)?),
            Action::Down(t) => Action::Down(self.target(t)?),
            Action::Disguise(t) => Action::Disguise(self.target(t)?),
            Action::Play(id) => Action::Play(self.sounds.get(id)?),
            Action::Wear(id) => Action::Wear(self.voice(id)?),
            Action::WearHeld(id) => Action::WearHeld(self.voice(id)?),
            a => a,
        })
    }

    fn route(&self, r: &mut Route) {
        r.mics = r.mics.iter().filter_map(|id| self.strips.get(*id)).collect();
    }

    fn sound(&self, s: &mut Sound) {
        if let Some(r) = &mut s.to {
            self.route(r);
        }
    }
}

/// What this PC has.
#[derive(Clone, Default)]
pub struct Here {
    pub outputs: Vec<DeviceRef>,
    pub inputs: Vec<DeviceRef>,
    pub screens: Vec<(String, String)>,
    pub default_output: Option<String>,
    pub autostart: bool,
}

impl Here {
    pub fn of(state: &State, autostart: bool) -> Self {
        let s = state.status.lock().unwrap();
        Self { outputs: s.outputs.clone(), inputs: s.inputs.clone(), screens: s.screens.clone(), default_output: s.default_output.clone(), autostart }
    }
}

/// The same device among those that are here, if there is no doubt.
fn find(d: &DeviceRef, list: &[DeviceRef]) -> Option<DeviceRef> {
    if let Some(same) = list.iter().find(|l| l.id == d.id || cover(&l.id) == d.id) {
        return Some(same.clone());
    }
    let name = plain_name(&d.name);
    let mut same = list.iter().filter(|l| plain_name(&l.name) == name);
    match (same.next(), same.next()) {
        (Some(d), None) => Some(d.clone()),
        _ => None,
    }
}

/// The settings as they are after the import, and what to know about it.
/// `files`: where each sound file of the import is kept here, with its length
/// and loudness if it was looked at.
fn blend(mine: &Config, found: &Found, choice: &Choice, here: &Here, files: &HashMap<String, (String, Option<pcm::Facts>)>) -> (Config, Vec<String>) {
    let (mut c, from) = (mine.clone(), &found.config);
    let mut notes = Vec::new();
    // Where the numbers of the file, and of what is here, lead afterwards.
    let mut theirs = Links { strips: Link::SAME, voices: Link::SAME, sounds: Link::SAME };
    let mut ours = Links { strips: Link::SAME, voices: Link::SAME, sounds: Link::SAME };

    if choice.has(Part::Mixer) {
        let own = c.params.disguises.clone();
        c.params = from.params.clone();
        c.params.disguises = own;
        (c.cards.format, c.cards.formats) = (from.cards.format, from.cards.formats.clone());
        ours.strips = Link::by_name(&strips(&mine.params), &strips(&from.params));
    } else {
        theirs.strips = Link::by_name(&strips(&from.params), &strips(&mine.params));
    }

    match (choice.has(Part::Voices), choice.add_voices) {
        (true, false) => {
            c.params.disguises = from.params.disguises.clone();
            ours.voices = Link::by_name(&own_voices(&mine.params), &own_voices(&from.params));
        }
        (true, true) => {
            let mut map = HashMap::new();
            let mut left = 0;
            for d in from.params.disguises.iter() {
                let same = c.params.disguises.iter().find(|o| (&o.name, &o.fx) == (&d.name, &d.fx)).map(|o| o.id);
                match same.or_else(|| c.params.add_disguise(d.clone())) {
                    Some(id) => _ = map.insert(d.id, id),
                    None => left += 1,
                }
            }
            if left > 0 {
                notes.push(format!("There was no room for {left} of the voices. {} is the most.", disguises::MAX_OWN));
            }
            theirs.voices = Link(Some(map));
        }
        _ => theirs.voices = Link::by_name(&own_voices(&from.params), &own_voices(&mine.params)),
    }
    let worn = if choice.has(Part::Mixer) { &theirs } else { &ours };
    for m in c.params.mics_mut() {
        match worn.voice(m.worn.id) {
            Some(id) => m.worn.id = id,
            None => m.worn = Default::default(),
        }
    }

    if choice.has(Part::Sounds) {
        let mut b = from.sounds.clone();
        let mut lost = 0;
        for board in &mut b.boards {
            theirs.route(&mut board.to);
            board.sounds.retain_mut(|s| {
                let Some((name, facts)) = files.get(&s.file) else {
                    lost += 1;
                    return false;
                };
                s.file = name.clone();
                if let Some(f) = facts {
                    (s.ms, s.loudness) = (f.ms, f.loudness);
                }
                theirs.sound(s);
                true
            });
        }
        if lost > 0 {
            notes.push(format!("{} left out, because {} audio isn't in the file or can't be played.", many(lost, "sound is", "sounds are"), if lost == 1 { "its" } else { "their" }));
        }
        if choice.add_sounds {
            let (mut map, mut left) = (HashMap::new(), 0);
            for board in &b.boards {
                if board.sounds.is_empty() {
                    continue;
                }
                let at = c.sounds.boards.iter().find(|o| o.name == board.name).map(|o| o.id).or_else(|| {
                    let id = c.sounds.add_board(&board.name)?;
                    c.sounds.board_mut(id)?.to = board.to.clone();
                    Some(id)
                });
                for s in &board.sounds {
                    let bare = |s: &Sound| Sound { id: 0, ..s.clone() };
                    let same = c.sounds.sounds().find(|o| bare(o) == bare(s)).map(|o| o.id);
                    match same.or_else(|| c.sounds.add(at?, s.clone())) {
                        Some(id) => _ = map.insert(s.id, id),
                        None => left += 1,
                    }
                }
            }
            if left > 0 {
                notes.push(format!("There was no room for {left} of the sounds."));
            }
            theirs.sounds = Link(Some(map));
        } else {
            let gone = std::mem::take(&mut c.sounds.gone);
            c.sounds = b;
            c.sounds.gone = gone;
            ours.sounds = Link::by_name(&sound_names(mine), &sound_names(&c));
        }
    } else {
        theirs.sounds = Link::by_name(&sound_names(from), &sound_names(mine));
    }
    // Sounds that were here before still go to the right mics.
    if choice.has(Part::Mixer) && (!choice.has(Part::Sounds) || choice.add_sounds) {
        let old: Vec<SoundId> = mine.sounds.sounds().map(|s| s.id).collect();
        for b in &mut c.sounds.boards {
            if mine.sounds.board(b.id).is_some() {
                ours.route(&mut b.to);
            }
            b.sounds.iter_mut().filter(|s| old.contains(&s.id)).for_each(|s| ours.sound(s));
        }
    }

    let (rules, all, links) = if choice.has(Part::Apps) { (&from.rules, from.catch_all, &theirs) } else { (&mine.rules, mine.catch_all, &ours) };
    c.rules = rules.iter().filter_map(|(exe, to)| Some((exe.clone(), match to { None => None, Some(id) => Some(links.strips.get(*id)?) }))).collect();
    c.catch_all = all.and_then(|id| links.strips.get(id).or(c.params.channels.first().map(|c| c.id)));

    let (keys, links) = if choice.has(Part::Keys) { (&from.hotkeys, &theirs) } else { (&mine.hotkeys, &ours) };
    c.hotkeys.clear();
    for (a, k) in keys {
        if let Some(a) = links.action(*a) {
            c.bind(a, Some(*k));
        }
    }
    let there = |t: Option<Target>, p: &Params| match t {
        Some(Target::Channel(id)) => p.channel(id).is_some(),
        Some(Target::Voice(id)) => p.voice(id).is_some(),
        _ => true,
    };
    c.hotkeys.retain(|(a, _)| there(a.target(), &c.params));
    c.tidy_keys();
    let lost = keys.len() - c.hotkeys.len();
    if lost > 0 {
        notes.push(format!("{} left out, because what {} for isn't here.", many(lost, "shortcut is", "shortcuts are"), if lost == 1 { "it is" } else { "they are" }));
    }

    if choice.has(Part::Presets) {
        c.presets = from.presets.clone();
    }
    if choice.has(Part::Looks) {
        (c.looks, c.show_volume, c.popup) = (from.looks, from.show_volume, from.popup.clone());
        if let Some(s) = &from.popup.screen {
            c.popup.screen = here.screens.iter().find(|h| cover(&h.0) == *s || h.0 == *s).map(|h| h.0.clone());
            if c.popup.screen.is_none() {
                notes.push("The volume display was on a screen that isn't here, so it follows the window you use.".into());
            }
        }
    }
    if choice.has(Part::Mixer) {
        for f in c.params.voices.iter_mut().flat_map(|v| &mut v.feeds) {
            if let Source::Device(d) = &mut f.from {
                match find(d, &here.inputs) {
                    Some(same) => *d = same,
                    None => notes.push(format!("The microphone \u{201c}{}\u{201d} isn't here. An added mic waits for it until you choose another.", d.name)),
                }
            }
        }
    }
    if choice.has(Part::Devices) {
        let d = &from.devices;
        let mut take = |want: &Option<DeviceRef>, old: &Option<DeviceRef>, list: &[DeviceRef], what: &str| {
            let Some(w) = want else { return None };
            find(w, list).or_else(|| {
                let instead = old.as_ref().map_or("Nothing is chosen for it now.".into(), |o| format!("{} stays in use.", o.name));
                notes.push(format!("{what} \u{201c}{}\u{201d} isn't here. {instead}", w.name));
                old.clone()
            })
        };
        let mut own = mine.devices.clone();
        suggest(&mut own, &here.outputs, &here.inputs, here.default_output.as_deref());
        c.devices = Devices {
            output: take(&d.output, &own.output, &here.outputs, "Your headphones or speakers"),
            mic: take(&d.mic, &own.mic, &here.inputs, "Your microphone"),
            mic_out: take(&d.mic_out, &mine.devices.mic_out, &here.outputs, "The virtual cable for your mic"),
            stream_out: take(&d.stream_out, &mine.devices.stream_out, &here.outputs, "The output for the stream mix"),
            spare: d.spare.as_ref().and_then(|s| find(s, &here.outputs)).or(own.spare),
        };
        // One device can't do two of these jobs.
        let d = &mut c.devices;
        let same = |a: &Option<DeviceRef>, b: &Option<DeviceRef>| a.is_some() && a.as_ref().map(|d| &d.id) == b.as_ref().map(|d| &d.id);
        if same(&d.spare, &d.output) {
            d.spare = None;
        }
        if same(&d.mic_out, &d.output) || same(&d.mic_out, &d.spare) {
            d.mic_out = None;
        }
        if same(&d.stream_out, &d.output) || same(&d.stream_out, &d.spare) || same(&d.stream_out, &d.mic_out) {
            d.stream_out = None;
        }
        c.guessed = true;
        (c.cards.on, c.cards.mic, c.cards.stream, c.cards.take_defaults) = (from.cards.on, from.cards.mic, from.cards.stream, from.cards.take_defaults);
    }
    // Files from before there were any leave those that are here.
    if choice.has(Part::Pages) && !from.layouts.is_empty() {
        c.layouts = from.layouts.clone();
    }
    if choice.has(Part::General) {
        (c.check_updates, c.close_to_tray, c.minimize_to_tray, c.start_minimized) = (from.check_updates, from.close_to_tray, from.minimize_to_tray, from.start_minimized);
        (c.logging, c.keep_voice, c.dashboard.port) = (from.logging, from.keep_voice, from.dashboard.port);
    }
    if choice.has(Part::Mixer) && !c.keep_voice {
        c.params.mics_mut().for_each(|m| m.worn.on = false);
    }
    c.params.tidy();
    c.sounds.tidy();
    (c, notes)
}

fn many(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

impl Found {
    /// What is in there of each kind.
    pub fn count(&self, p: Part) -> String {
        let c = &self.config;
        match p {
            Part::Mixer => format!("{}, {}", many(c.params.channels.len(), "channel", "channels"), many(1 + c.params.voices.len(), "mic", "mics")),
            Part::Apps => many(c.rules.len(), "app", "apps"),
            Part::Presets => many(c.presets.len(), "preset", "presets"),
            Part::Voices => many(c.params.disguises.len(), "voice", "voices"),
            Part::Sounds => {
                let n = c.sounds.sounds().count();
                let here: u64 = self.files.iter().filter(|f| f.0.here).map(|f| f.0.size).sum();
                format!("{}{}", many(n, "sound", "sounds"), if n == 0 { String::new() } else if here > 0 { format!(", {}", size(here)) } else { ", without audio".into() })
            }
            Part::Keys => many(c.hotkeys.len(), "shortcut", "shortcuts"),
            Part::Looks => c.looks.theme.label().into(),
            Part::Devices => c.devices.output.as_ref().map_or("None chosen".into(), |d| d.name.clone()),
            Part::Pages => {
                let n = c.layouts.len();
                format!("{}{}", many(self.pages.len(), "device", "devices"), if n == 0 { String::new() } else { format!(", {}", many(n, "layout", "layouts")) })
            }
            Part::General => String::new(),
        }
    }

    /// Before anything is done: what will be different in Windows, and what
    /// doesn't fit this PC.
    pub fn outlook(&self, mine: &Config, choice: &Choice, here: &Here) -> (Vec<String>, Vec<String>) {
        // Audio that is only named may still be here; that turns out later.
        let files = self.files.iter().map(|(e, _)| (e.name.clone(), (e.name.clone(), None))).collect();
        let (c, notes) = blend(mine, self, choice, here, &files);
        let mut windows = Vec::new();
        if choice.has(Part::General) && self.autostart != here.autostart {
            windows.push(if self.autostart { "SiR Audio starts with Windows." } else { "SiR Audio no longer starts with Windows." }.into());
        }
        let (a, b) = (&mine.cards, &c.cards);
        if a.on != b.on {
            windows.push(if b.on { "SiR Audio's own sound devices are turned on." } else { "SiR Audio's own sound devices are turned off." }.into());
        } else if b.on && a.take_defaults != b.take_defaults {
            windows.push(if b.take_defaults { "SiR devices become the Windows defaults while the mixer is on." } else { "SiR devices are no longer the Windows defaults." }.into());
        }
        if b.on {
            let names = |c: &Config| c.wanted_cards().into_iter().map(|w| w.1).collect::<Vec<_>>();
            let (old, new) = (if a.on { names(mine) } else { Vec::new() }, names(&c));
            for (list, other, what) in [(&new, &old, "New in Windows"), (&old, &new, "Gone from Windows")] {
                let some: Vec<_> = list.iter().filter(|n| !other.contains(n)).cloned().collect();
                if !some.is_empty() {
                    let more = if some.len() > 6 { format!(" and {} more", some.len() - 6) } else { String::new() };
                    windows.push(format!("{what}: {}{more}.", some[..some.len().min(6)].join(", ")));
                }
            }
        }
        (windows, notes)
    }
}

/// The new settings in place of the ones in use, except for what the running
/// mixer keeps there for itself.
fn put(cur: &mut Config, mut new: Config) {
    new.undo = cur.undo.take();
    new.moved = std::mem::take(&mut cur.moved);
    new.cards.plugged = std::mem::take(&mut cur.cards.plugged);
    new.cards.defaults = cur.cards.defaults.take();
    new.cards.chosen = std::mem::take(&mut cur.cards.chosen);
    (new.running, new.format) = (cur.running, cur.format);
    *cur = new;
}

fn before_path(state: &State) -> Option<PathBuf> {
    Some(state.folder()?.join("before-import.json"))
}

fn read_before(state: &State) -> Option<Before> {
    let v: Value = serde_json::from_slice(&std::fs::read(before_path(state)?).ok()?).ok()?;
    let config = Config::read(&v["config"].to_string()).ok()?.0;
    let mut b: Before = serde_json::from_value(v).ok()?;
    b.config = config;
    Some(b)
}

fn write_before(state: &State, b: &Before) -> Result<(), String> {
    let Some(p) = before_path(state) else { return Ok(()) };
    let mut b = b.clone();
    b.config.stow_keys();
    let text = serde_json::to_vec(&b).map_err(|e| e.to_string())?;
    let part = p.with_extension("part");
    let r = std::fs::create_dir_all(p.parent().unwrap_or(&p)).and_then(|_| std::fs::write(&part, text)).and_then(|_| std::fs::rename(&part, &p));
    r.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Your settings couldn't be backed up, so nothing was changed. {}", reason(&e))
    })
}

fn snapshot(state: &State, autostart: bool, undone: bool) -> Before {
    Before { made: now(), undone, config: state.get(), autostart, pages: state.remote.pages(), waiting: state.remote.waiting() }
}

/// When the last import was, and whether it was undone meanwhile.
pub fn earlier(state: &State) -> Option<(u64, bool)> {
    read_before(state).map(|b| (b.made, b.undone))
}

/// Sound files that going back would need.
pub fn needed(state: &State) -> Vec<String> {
    read_before(state).map(|b| used(&b.config)).unwrap_or_default()
}

/// Files that only the older settings used go when the app next starts.
fn let_go(state: &State, old: Option<Before>) {
    let Some(old) = old else { return };
    let kept = needed(state);
    state.edit(|c| {
        let now = used(c);
        for f in used(&old.config) {
            if !now.contains(&f) && !kept.contains(&f) && !c.sounds.gone.contains(&f) {
                c.sounds.gone.push(f);
            }
        }
    });
}

/// Forgets how it was before.
pub fn forget(state: &State) {
    let old = read_before(state);
    if let Some(p) = before_path(state) {
        let _ = std::fs::remove_file(p);
    }
    let_go(state, old);
}

/// Back to how it was before the import, or forth again.
pub fn swap(state: &State, autostart: bool) -> Result<bool, String> {
    let old = read_before(state).ok_or("The settings from before the import can't be read any more.")?;
    let here = snapshot(state, autostart, !old.undone);
    write_before(state, &here)?;
    state.edit(|c| put(c, old.config.clone()));
    if !state.save(true) {
        state.edit(|c| put(c, here.config.clone()));
        let _ = write_before(state, &old);
        return Err("The settings couldn't be saved, so nothing was changed.".into());
    }
    if old.autostart != autostart {
        state.asks.lock().unwrap().push(Ask::Autostart(old.autostart));
    }
    state.remote.set_pages(&old.pages, old.waiting);
    always!("Settings: {} the last import", if here.undone { "undid" } else { "redid" });
    Ok(here.undone)
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Brings in what was chosen: all of it, or nothing if anything goes wrong.
pub fn apply(state: &State, found: &Found, choice: &Choice, here: &Here) -> Result<Vec<String>, String> {
    let mut files: HashMap<String, (String, Option<pcm::Facts>)> = HashMap::new();
    // Not in the folder of the sounds until all are known to be good.
    let mut fresh: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut staging = None;
    if let (true, Some(folder)) = (choice.has(Part::Sounds), state.sounds.folder()) {
        let bad = |e: std::io::Error| format!("The sounds couldn't be copied, so nothing was changed. {}", reason(&e));
        let temp = folder.with_file_name(format!("import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).map_err(bad)?;
        let temp = &staging.insert(Staging(temp)).0;
        std::fs::create_dir_all(folder).map_err(bad)?;
        let mut from = File::open(&found.path).map_err(|_| "The file can't be opened any more.")?;
        for (i, (e, at)) in found.files.iter().enumerate() {
            state.moving.go_on()?;
            state.moving.say(format!("Checking sound {} of {}\u{2026}", i + 1, found.files.len()));
            // The very same file may be here already.
            let own = folder.join(&e.name);
            if std::fs::metadata(&own).is_ok_and(|m| m.is_file() && m.len() == e.size) && File::open(&own).and_then(fingerprint).is_ok_and(|s| s == e.sha) {
                files.insert(e.name.clone(), (e.name.clone(), None));
                continue;
            }
            if !e.here {
                continue;
            }
            // Under a name of our own.
            let copy = temp.join(i.to_string());
            from.seek(SeekFrom::Start(*at)).map_err(|_| BROKEN)?;
            let mut to = File::create(&copy).map_err(bad)?;
            std::io::copy(&mut (&mut from).take(e.size), &mut to).map_err(bad)?;
            drop(to);
            if File::open(&copy).and_then(fingerprint).map_err(bad)? != e.sha {
                return Err(BROKEN.into());
            }
            // One that can't be played here, such as an M4A in a Windows without
            // its decoder, doesn't keep the rest out.
            let Ok(facts) = pcm::examine(&copy) else { continue };
            let taken: Vec<_> = fresh.iter().map(|f| f.1.clone()).collect();
            let to = state.sounds.free_for(folder, &e.name, &taken);
            files.insert(e.name.clone(), (to.file_name().unwrap_or_default().to_string_lossy().into_owned(), Some(facts)));
            fresh.push((copy, to));
        }
    }
    state.moving.go_on()?;
    state.moving.say("Saving\u{2026}");
    let older = read_before(state);
    let before = snapshot(state, here.autostart, false);
    write_before(state, &before)?;
    let back = |moved: &[(PathBuf, PathBuf)]| {
        moved.iter().for_each(|f| _ = std::fs::remove_file(&f.1));
        match (&older, before_path(state)) {
            (Some(o), _) => _ = write_before(state, o),
            (None, Some(p)) => _ = std::fs::remove_file(p),
            _ => {}
        }
    };
    for (i, (copy, to)) in fresh.iter().enumerate() {
        if let Err(e) = std::fs::rename(copy, to) {
            back(&fresh[..i]);
            return Err(format!("The sounds couldn't be copied, so nothing was changed. {}", reason(&e)));
        }
    }
    let mut notes = state.edit(|c| {
        let (new, notes) = blend(c, found, choice, here, &files);
        put(c, new);
        notes
    });
    if !state.save(true) {
        state.edit(|c| put(c, before.config.clone()));
        back(&fresh);
        return Err("The settings couldn't be saved, so nothing was changed. Is the disk full?".into());
    }
    if choice.has(Part::Pages) && !found.pages.is_empty() {
        let n = state.remote.bring_pages(&found.pages);
        if n > 0 {
            notes.push(format!("The pages of {} wait here: pair the device again, and it gets them back.", many(n, "device", "devices")));
        }
    }
    if choice.has(Part::General) && found.autostart != here.autostart {
        state.asks.lock().unwrap().push(Ask::Autostart(found.autostart));
    }
    let_go(state, older);
    let _ = drop(staging);
    always!("Settings: imported {:?} from a file made by {}", choice.parts, found.version);
    Ok(notes)
}

/// For pictures: a file that was just read.
pub fn pretend(state: &State) {
    let mut config = travelling(state.get());
    config.devices.output = Some(DeviceRef { id: "#".into(), name: "Headset (Other PC)".into() });
    let files = used(&config).into_iter().map(|name| (Entry { name, size: 1_400_000, sha: String::new(), here: true }, 0)).collect();
    let pages = vec![Pages { name: "Kitchen tablet".into(), ..Default::default() }];
    state.moving.set(Stage::Ready(Box::new(Found { path: PathBuf::new(), version: env!("CARGO_PKG_VERSION").into(), made: now() - 7300, config, autostart: true, pages, files })));
}

/// Does something in the background and shows how it went.
fn work(state: &Arc<State>, first: &str, f: impl FnOnce(&State) -> Stage + Send + 'static) {
    state.moving.stop.store(false, Relaxed);
    state.moving.say(first);
    let state = state.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&state)));
        state.moving.set(r.unwrap_or(Stage::Failed("Something went wrong.".into())));
        #[cfg(windows)]
        crate::win::system::repaint();
    });
}

pub fn start_export(state: &Arc<State>, to: PathBuf, with_audio: bool, autostart: bool) {
    work(state, "Saving\u{2026}", move |s| match export(s, &to, with_audio, autostart) {
        Ok(n) => {
            s.tell(true, format!("Saved all settings: {}.", size(n)));
            Stage::Idle
        }
        Err(e) => Stage::Failed(e),
    });
}

pub fn start_look(state: &Arc<State>, path: PathBuf) {
    work(state, "Reading\u{2026}", move |_| look(&path).map_or_else(Stage::Failed, |f| Stage::Ready(Box::new(f))));
}

pub fn start_apply(state: &Arc<State>, found: Box<Found>, choice: Choice, here: Here) {
    work(state, "Checking\u{2026}", move |s| apply(s, &found, &choice, &here).map_or_else(Stage::Failed, Stage::Done));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disguises::Disguise;
    use crate::sounds::starter_wav;

    struct Pc {
        folder: PathBuf,
        state: Arc<State>,
    }

    impl Drop for Pc {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn dev(id: &str, name: &str) -> DeviceRef {
        DeviceRef { id: id.into(), name: name.into() }
    }

    fn pc(name: &str, config: Config) -> Pc {
        let folder = std::env::temp_dir().join(format!("sir-backup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("sounds")).unwrap();
        let state = State::new(config, Some(folder.join("config.json")));
        Pc { folder, state }
    }

    impl Pc {
        /// A sound with a file of its own.
        fn sound(&self, name: &str, tail: usize) -> SoundId {
            let mut wav = starter_wav();
            // Different at the end, so that no two are the same.
            let n = wav.len();
            wav[n - 2..].copy_from_slice(&(tail as u16).to_le_bytes());
            let p = self.folder.join("in.wav");
            std::fs::write(&p, wav).unwrap();
            let board = self.state.peek(|c| c.sounds.boards[0].id);
            self.state.import_one(&p, &format!("{name}.wav"), board).unwrap()
        }

        fn file(&self) -> PathBuf {
            self.folder.join("all.siraudio")
        }

        fn sounds(&self) -> Vec<String> {
            let mut l: Vec<_> = std::fs::read_dir(self.folder.join("sounds")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            l.sort();
            l
        }

        fn here(&self) -> Here {
            Here::of(&self.state, false)
        }

        fn devices(&self, outputs: Vec<DeviceRef>, inputs: Vec<DeviceRef>) {
            let mut s = self.state.status.lock().unwrap();
            (s.outputs, s.inputs) = (outputs, inputs);
        }
    }

    const OUT: &str = "{0.0.0.00000000}.{secret-out}";
    const IN: &str = "{0.0.1.00000000}.{secret-in}";

    /// Everything different from a fresh start.
    fn full(name: &str) -> Pc {
        let p = pc(name, Config::default());
        p.devices(vec![dev(OUT, "Headset (USB)"), dev("spare", "TV (HDMI)")], vec![dev(IN, "Microphone (USB)")]);
        p.state.status.lock().unwrap().screens = vec![("screen-secret".into(), "Big one".into())];
        let sounds: Vec<_> = (0..3).map(|i| p.sound(&format!("Sound {i}"), i)).collect();
        p.state.edit(|c| {
            let band = c.params.add_channel().unwrap();
            c.params.channel_mut(band).unwrap().name = "Band".into();
            c.params.channels[0].strip.eq.choose(true);
            c.params.channels[0].strip.eq.active_mut()[4].gain = 7.3;
            c.params.channels[1].strip.monitor.level = 0.37;
            let v = c.params.add_voice("Friend", Source::Device(dev(IN, "Microphone (USB)"))).unwrap();
            c.params.mic.denoise.voice = 0.61;
            let own = c.params.add_disguise(Disguise { name: "Grandpa".into(), fx: crate::disguises::Fx { pitch: -3.3, ..Default::default() }, ..Default::default() }).unwrap();
            c.params.mic.worn.id = own;
            c.params.move_strip(Target::Master, 0);
            c.rules = [("game.exe".to_string(), Some(band)), ("vpn.exe".to_string(), None)].into();
            c.catch_all = Some(MEDIA);
            c.presets = vec![presets::built_in(presets::Kind::Game).remove(1)];
            let key = |key| Some(Hotkey { ctrl: true, alt: true, shift: false, key });
            c.bind(Action::Mute(Target::Channel(band)), key(65));
            c.bind(Action::Up(Target::Voice(v)), key(66));
            c.bind(Action::Play(sounds[1]), key(67));
            c.bind(Action::Wear(own), key(68));
            c.sounds.boards[0].to.mics = vec![v];
            c.sounds.sound_mut(sounds[2]).unwrap().gain_db = 2.5;
            c.looks.theme = crate::looks::Theme::Plum;
            c.popup = VolumePopup { spot: Spot::Own(0.2, 0.7), screen: Some("screen-secret".into()), seconds: 3.0 };
            c.devices = Devices { output: Some(dev(OUT, "Headset (USB)")), mic: Some(dev(IN, "Microphone (USB)")), spare: Some(dev("spare", "TV (HDMI)")), ..Default::default() };
            c.guessed = true;
            c.cards.set_format(crate::cards::Key::Channel(band), Some(crate::cards::Format { bits: 16, ..Default::default() }));
            c.keep_voice = true;
            c.minimize_to_tray = true;
            c.layouts = vec![crate::remote::Saved { id: 3, name: "Couch".into(), page: serde_json::json!({ "tiles": [] }) }].into();
            c.dashboard = crate::remote::Settings { on: true, port: 50_000 };
            c.moved = [(r"C:\Users\Secret\game.exe".to_string(), Default::default())].into();
        });
        p
    }

    /// Without what stays on its PC.
    fn bare(p: &Pc) -> Config {
        let mut c = travelling(p.state.get());
        c.dashboard.on = false;
        c
    }

    #[test]
    fn everything_comes_back_as_it_was() {
        let a = full("round-a");
        a.state.remote.set_pages(&[], vec![Pages { id: "x".into(), name: "Tablet".into(), layout: serde_json::json!({}) }]);
        let n = export(&a.state, &a.file(), true, true).unwrap();
        assert_eq!(n, std::fs::metadata(a.file()).unwrap().len());
        assert!(!a.folder.join("all.siraudio.part").exists());
        // Nothing in it tells whose PC it was.
        let bytes = std::fs::read(a.file()).unwrap();
        for secret in ["secret", "Secret", "token", "Users"] {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret}");
        }

        // A fresh copy of the app on the same PC.
        let b = pc("round-b", Config::default());
        *b.state.status.lock().unwrap() = a.state.status.lock().unwrap().clone();
        b.state.edit(|c| c.running = true);
        let found = look(&a.file()).unwrap();
        assert!(found.autostart && found.count(Part::Mixer) == "5 channels, 2 mics" && found.count(Part::Keys) == "4 shortcuts", "{}", found.count(Part::Mixer));
        let (windows, notes) = found.outlook(&b.state.get(), &Choice::default(), &b.here());
        assert!(windows[0].contains("starts with Windows") && windows.iter().any(|w| w.contains("SiR Band")), "{windows:?}");
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(apply(&b.state, &found, &Choice::default(), &b.here()).unwrap(), Vec::<String>::new());
        assert_eq!(bare(&b), bare(&a));
        assert_eq!(b.sounds(), a.sounds());
        let c = b.state.get();
        assert!(c.running && !c.dashboard.on && c.dashboard.port == 50_000 && c.moved.is_empty());
        assert_eq!((c.devices, c.popup.screen), (a.state.get().devices, Some("screen-secret".into())));
        assert_eq!(b.state.asks.lock().unwrap()[..], [Ask::Autostart(true)]);
        // And it is on disk that way.
        let saved = Config::read(&std::fs::read_to_string(b.folder.join("config.json")).unwrap()).unwrap().0;
        assert_eq!(saved, b.state.get());

        // Over itself, nothing is copied twice and the dashboard stays on.
        let before = a.state.get();
        apply(&a.state, &found, &Choice::default(), &a.here()).unwrap();
        assert_eq!(a.state.get(), before);
        assert_eq!(a.sounds().len(), 3);
    }

    #[test]
    fn an_import_can_be_undone_and_done_again() {
        let a = full("undo-a");
        export(&a.state, &a.file(), true, false).unwrap();
        let b = pc("undo-b", Config::default());
        b.devices(vec![dev("o", "Box")], vec![]);
        let mine = b.sound("Mine", 900);
        b.state.edit(|c| c.params.master.level = 0.4);
        let old = b.state.get();
        let found = look(&a.file()).unwrap();
        apply(&b.state, &found, &Choice::default(), &b.here()).unwrap();
        let new = b.state.get();
        assert!(new.sounds.sounds().count() == 3 && b.sounds().len() == 4, "the old sound is kept for going back");
        // Even over a restart, after the imported sounds were removed.
        assert_eq!(earlier(&b.state).unwrap().1, false);
        let keep = needed(&b.state);
        let mut board = b.state.get().sounds;
        board.gone = old.sounds.sounds().map(|s| s.file.clone()).collect();
        b.state.sounds.clean_up(&mut board, &keep);
        assert_eq!(b.sounds().len(), 4);
        // The mixer noted something for itself meanwhile, which has to stay.
        b.state.edit(|c| c.undo = Some(Undo { spare_id: "x".into(), spare_was_muted: true }));
        assert!(swap(&b.state, false).unwrap());
        assert_eq!(b.state.get(), Config { undo: b.state.get().undo, ..old.clone() });
        assert!(b.state.peek(|c| c.undo.is_some() && c.sounds.sound(mine).is_some()));
        assert!(!swap(&b.state, false).unwrap());
        assert_eq!(b.state.get().params, new.params);
        // Once that isn't wanted any more, its files may go.
        forget(&b.state);
        assert!(earlier(&b.state).is_none());
        assert_eq!(b.state.peek(|c| c.sounds.gone.clone()), old.sounds.sounds().map(|s| s.file.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn parts_come_alone_and_still_fit_together() {
        let a = full("part-a");
        export(&a.state, &a.file(), true, false).unwrap();
        let found = look(&a.file()).unwrap();
        let only = |parts: &[Part]| Choice { parts: parts.to_vec(), add_voices: true, add_sounds: true };
        for p in Part::ALL {
            let b = pc("part-b", Config::default());
            let before = b.state.get();
            apply(&b.state, &found, &only(&[p]), &b.here()).unwrap();
            let c = b.state.get();
            assert_eq!(c.params.channels.len() == 5, p == Part::Mixer, "{p:?}");
            assert_eq!(c.params.disguises.len() == 1, p == Part::Voices, "{p:?}");
            assert_eq!(c.sounds.sounds().count() == 3, p == Part::Sounds, "{p:?}");
            assert_eq!(c.presets.len() == 1, p == Part::Presets, "{p:?}");
            assert_eq!(c.looks != before.looks, p == Part::Looks, "{p:?}");
            assert_eq!(c.minimize_to_tray, p == Part::General, "{p:?}");
            // What they are for isn't here.
            assert!(c.hotkeys.is_empty() && !c.rules.contains_key("game.exe"), "{p:?}");
            assert_eq!(c.rules.contains_key("vpn.exe"), p == Part::Apps);
        }
        // Next to things of one's own, whose numbers mean something else.
        let b = pc("part-c", Config::default());
        let mine = b.sound("Mine", 77);
        let (own, band) = b.state.edit(|c| {
            c.params.add_channel().unwrap();
            let band = c.params.add_channel().unwrap();
            c.params.channel_mut(band).unwrap().name = "Band".into();
            c.rules = [("mine.exe".to_string(), Some(band))].into();
            c.bind(Action::Play(mine), Some(Hotkey { ctrl: true, alt: true, shift: false, key: 90 }));
            (c.params.add_disguise(Disguise { name: "Mine".into(), ..Default::default() }).unwrap(), band)
        });
        apply(&b.state, &found, &only(&[Part::Voices, Part::Sounds, Part::Keys, Part::Apps]), &b.here()).unwrap();
        let c = b.state.get();
        assert_eq!(c.sounds.sounds().count(), 4);
        assert!(c.params.disguise(own).unwrap().name == "Mine" && c.params.disguises.len() == 2);
        assert_eq!(c.rules["game.exe"], Some(band));
        for (a, _) in &c.hotkeys {
            match a {
                Action::Play(id) => assert_eq!(c.sounds.sound(*id).unwrap().name, "Sound 1"),
                Action::Wear(id) => assert_eq!(c.params.disguise(*id).unwrap().name, "Grandpa"),
                Action::Mute(t) => assert_eq!(*t, Target::Channel(band)),
                a => panic!("{a:?}"),
            }
        }
        assert_eq!(c.hotkeys.len(), 3);
        // Once more adds nothing.
        apply(&b.state, &found, &only(&[Part::Voices, Part::Sounds]), &b.here()).unwrap();
        assert_eq!(b.state.peek(|c| (c.sounds.sounds().count(), c.params.disguises.len())), (4, 2));
        // The channels alone: apps and sounds from before find theirs by name.
        apply(&b.state, &found, &only(&[Part::Mixer]), &b.here()).unwrap();
        let c = b.state.get();
        assert_eq!(c.params.channel(c.rules["game.exe"].unwrap()).unwrap().name, "Band");
        assert_eq!(c.params.disguise(c.params.mic.worn.id).unwrap().name, "Grandpa");
    }

    #[test]
    fn another_pc_keeps_its_own_devices() {
        let a = full("pc-a");
        a.state.edit(|c| c.devices.mic_out = Some(dev("cable", "Cable")));
        export(&a.state, &a.file(), false, false).unwrap();
        let found = look(&a.file()).unwrap();
        let b = pc("pc-b", Config::default());
        b.devices(vec![dev("b-out", "Speakers (Realtek)"), dev("b-2", "TV (HDMI)")], vec![dev("b-in", "Microphone (Webcam)")]);
        b.state.edit(|c| c.devices.output = Some(dev("b-out", "Speakers (Realtek)")));
        let notes = apply(&b.state, &found, &Choice::default(), &b.here()).unwrap();
        let c = b.state.get();
        assert_eq!(c.devices.output, Some(dev("b-out", "Speakers (Realtek)")));
        assert_eq!(c.devices.mic, Some(dev("b-in", "Microphone (Webcam)")));
        assert_eq!(c.devices.spare, Some(dev("b-2", "TV (HDMI)")), "found by its name");
        assert!(c.devices.mic_out.is_none() && c.popup.screen.is_none() && c.cards.on);
        assert!(c.device_problem(true).is_none() && c.device_problem(false).is_none());
        for what in ["Headset (USB)", "Microphone (USB)", "Cable", "screen", "3 sounds are left out"] {
            assert!(notes.iter().any(|n| n.contains(what)), "{what}: {notes:?}");
        }
        // The same headset on another PC has another number, and is found.
        let d = pc("pc-d", Config::default());
        d.devices(vec![dev("d-1", "Headset (2- USB)")], vec![dev("d-2", "Microphone (USB)")]);
        apply(&d.state, &found, &Choice::default(), &d.here()).unwrap();
        assert_eq!(d.state.peek(|c| c.devices.output.clone().unwrap().id), "d-1");
        // Without audio in the file, those that are here already still work.
        apply(&a.state, &found, &Choice::default(), &a.here()).unwrap();
        assert_eq!(a.state.peek(|c| c.sounds.sounds().count()), 3);
    }

    /// Writes a file as somebody else might.
    fn forge(p: &Path, head: &Value, rest: &[u8]) {
        let text = serde_json::to_vec(head).unwrap();
        std::fs::write(p, [&MARK[..], &(text.len() as u32).to_le_bytes(), &Sha256::digest(&text), &text, rest].concat()).unwrap();
    }

    fn head_of(p: &Path) -> (Value, Vec<u8>) {
        let b = std::fs::read(p).unwrap();
        let n = u32::from_le_bytes(b[16..20].try_into().unwrap()) as usize;
        (serde_json::from_slice(&b[HEAD..HEAD + n]).unwrap(), b[HEAD + n..].to_vec())
    }

    #[test]
    fn damaged_files_change_nothing() {
        let a = full("bad-a");
        export(&a.state, &a.file(), true, false).unwrap();
        let good = std::fs::read(a.file()).unwrap();
        let b = pc("bad-b", Config::default());
        let before = b.state.get();
        let bad = b.folder.join("bad");
        let mut dice = 12345u32;
        let mut roll = |n: usize| { dice ^= dice << 13; dice ^= dice >> 17; dice ^= dice << 5; dice as usize % n };
        for round in 0..120 {
            let mut x = good.clone();
            match round % 4 {
                0 => x.truncate(roll(good.len())),
                1 => { let i = roll(good.len()); x[i] ^= 1 << roll(8) }
                2 => { let i = roll(4000.min(good.len())); x[i] = !x[i] }
                _ => x.extend([0; 7]),
            }
            std::fs::write(&bad, &x).unwrap();
            let r = look(&bad).and_then(|f| apply(&b.state, &f, &Choice::default(), &b.here()));
            assert!(r.is_err(), "round {round}");
            assert_eq!(b.state.get(), before);
            assert!(b.sounds().is_empty() && earlier(&b.state).is_none(), "round {round}");
        }
        for junk in [&b""[..], b"hello", b"SiRAudioSettings", &[0; 100]] {
            std::fs::write(&bad, junk).unwrap();
            assert_eq!(look(&bad).unwrap_err(), NOT_OURS);
        }
        // Nothing of it stays behind.
        let left: Vec<_> = std::fs::read_dir(&b.folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with("import")).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn hostile_files_are_refused_or_tamed() {
        let a = full("evil-a");
        export(&a.state, &a.file(), true, false).unwrap();
        let (head, rest) = head_of(&a.file());
        let evil = a.folder.join("evil");
        let with = |f: &dyn Fn(&mut Value)| {
            let mut h = head.clone();
            f(&mut h);
            forge(&evil, &h, &rest);
            look(&evil)
        };
        assert_eq!(with(&|h| h["format"] = 2.into()).unwrap_err(), NEWER);
        assert_eq!(with(&|h| h["config"]["format"] = 99.into()).unwrap_err(), NEWER);
        for name in ["../../evil.exe", r"..\..\evil.exe", r"C:\Windows\x.wav", "a/b.wav", "", ".hidden", "x:stream"] {
            assert_eq!(with(&|h| h["files"][0]["name"] = name.into()).unwrap_err(), BROKEN, "{name}");
        }
        assert_eq!(with(&|h| h["files"][0]["size"] = u64::MAX.into()).unwrap_err(), BROKEN);
        assert_eq!(with(&|h| h["files"][1] = h["files"][0].clone()).unwrap_err(), BROKEN);
        assert_eq!(with(&|h| h["config"] = 7.into()).unwrap_err(), BROKEN);
        assert_eq!(with(&|h| h["files"] = vec![serde_json::json!({ "name": "a", "size": 0 }); 600].into()).unwrap_err(), BROKEN);
        // A length that isn't there, without taking the memory for it.
        let mut b = std::fs::read(a.file()).unwrap();
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&evil, b).unwrap();
        assert_eq!(look(&evil).unwrap_err(), BROKEN);

        // Numbers nobody could set.
        let f = with(&|h| {
            let c = &mut h["config"];
            for v in [1e30, -1e30] {
                let i = (v < 0.0) as usize;
                let s = &mut c["params"]["channels"][i];
                s["strip"]["monitor"]["level"] = v.into();
                s["strip"]["boost_db"] = v.into();
                s["strip"]["gate"]["attack_ms"] = v.into();
                s["strip"]["eq"]["bands"][3]["freq"] = v.into();
                s["strip"]["eq"]["bands"][3]["gain"] = 1e300.into();
                s["strip"]["smart"]["mode"] = 200.into();
            }
            c["params"]["channels"][2]["name"] = "a\nb".repeat(500).into();
            c["params"]["channels"][3]["id"] = u32::MAX.into();
            c["params"]["mic"]["gain_db"] = 900.into();
            c["params"]["chatmix"] = 55.into();
            c["popup"]["seconds"] = 1e9.into();
            c["dashboard"]["port"] = 22.into();
            c["dashboard"]["on"] = true.into();
            c["sounds"]["boards"][0]["sounds"][0]["id"] = (u32::MAX - 5).into();
            c["undo"] = serde_json::json!({ "spare_id": "x", "spare_was_muted": true });
        }).unwrap();
        let c = &f.config;
        for ch in &c.params.channels {
            let s = &ch.strip;
            assert!(range::PART.contains(&s.monitor.level) && range::BOOST.contains(&s.boost_db) && range::ATTACK.contains(&s.gate.attack_ms), "{s:?}");
            assert!(s.eq.bands.iter().all(|b| range::WIDE_FREQ.contains(&b.freq) && range::BAND.contains(&b.gain)) && s.smart.mode < 3);
            assert!(ch.name.chars().count() <= 60 && !ch.name.contains('\n') && ch.id < MOST_ID);
        }
        assert!(c.params.channels.len() == 4 && c.params.mic.gain_db == 20.0 && c.params.chatmix == 1.0 && c.popup.seconds == 10.0 && c.dashboard.port == 47800);
        assert_eq!(c.sounds.sounds().count(), 2);
        let b = pc("evil-b", Config::default());
        apply(&b.state, &f, &Choice::default(), &b.here()).unwrap();
        assert!(b.state.peek(|c| c.undo.is_none() && !c.dashboard.on));

        // A sound that is none: the rest comes in without it.
        let junk = vec![7u8; 5000];
        let mut h = head.clone();
        h["files"][0]["size"] = junk.len().into();
        h["files"][0]["sha"] = hex(&Sha256::digest(&junk)).into();
        let first = head["files"][0]["size"].as_u64().unwrap() as usize;
        forge(&evil, &h, &[&junk, &rest[first..]].concat());
        let b = pc("evil-c", Config::default());
        let notes = apply(&b.state, &look(&evil).unwrap(), &Choice::default(), &b.here()).unwrap();
        assert!(notes.iter().any(|n| n.starts_with("1 sound is left out")), "{notes:?}");
        assert_eq!((b.sounds().len(), b.state.peek(|c| c.sounds.sounds().count())), (2, 2));
    }

    #[test]
    fn a_failed_import_leaves_everything_as_it_was() {
        let a = full("fail-a");
        export(&a.state, &a.file(), true, false).unwrap();
        let found = look(&a.file()).unwrap();
        let b = pc("fail-b", Config::default());
        let mine = b.sound("Mine", 5);
        let before = b.state.get();
        let same = |b: &Pc| b.state.get() == before && b.sounds().len() == 1 && b.state.asks.lock().unwrap().is_empty();
        // The settings can't be written: a folder is in the way.
        std::fs::create_dir(b.folder.join("config.tmp")).unwrap();
        assert!(apply(&b.state, &found, &Choice::default(), &b.here()).unwrap_err().contains("nothing was changed"));
        assert!(same(&b) && earlier(&b.state).is_none());
        std::fs::remove_dir(b.folder.join("config.tmp")).unwrap();
        // The backup can't be written.
        std::fs::create_dir(b.folder.join("before-import.part")).unwrap();
        assert!(apply(&b.state, &found, &Choice::default(), &b.here()).is_err());
        assert!(same(&b));
        std::fs::remove_dir(b.folder.join("before-import.part")).unwrap();
        // Cancelled.
        b.state.moving.cancel();
        assert!(apply(&b.state, &found, &Choice::default(), &b.here()).unwrap_err().starts_with("Cancelled"));
        assert!(same(&b));
        b.state.moving.stop.store(false, Relaxed);
        apply(&b.state, &found, &Choice::default(), &b.here()).unwrap();
        assert!(b.state.peek(|c| c.sounds.sound(mine).is_none_or(|s| s.name != "Mine")));
    }

    #[test]
    fn a_full_soundboard_travels() {
        let a = pc("large-a", Config::default());
        let first = a.sound("One", 0);
        let wav = std::fs::read(a.folder.join("sounds").join(&a.sounds()[0])).unwrap();
        a.state.edit(|c| {
            let s = c.sounds.sound(first).unwrap().clone();
            for i in 1..MAX_SOUNDS {
                let file = format!("many-{i}.wav");
                let mut w = wav.clone();
                let n = w.len();
                w[n - 2..].copy_from_slice(&(i as u16).to_le_bytes());
                std::fs::write(a.folder.join("sounds").join(&file), w).unwrap();
                c.sounds.add(1, Sound { file, name: format!("Sound {i}"), ..s.clone() }).unwrap();
            }
        });
        assert_eq!(audio(&a.state), (MAX_SOUNDS, (wav.len() * MAX_SOUNDS) as u64));
        let t = std::time::Instant::now();
        export(&a.state, &a.file(), true, false).unwrap();
        let b = pc("large-b", Config::default());
        apply(&b.state, &look(&a.file()).unwrap(), &Choice::default(), &b.here()).unwrap();
        println!("{} sounds, {}: {:.1} s", MAX_SOUNDS, size(audio(&b.state).1), t.elapsed().as_secs_f32());
        assert_eq!(b.sounds().len(), MAX_SOUNDS);
        let (x, y) = (a.state.get(), b.state.get());
        for (s, o) in x.sounds.sounds().zip(y.sounds.sounds()) {
            assert_eq!((&s.name, s.ms), (&o.name, o.ms));
            assert!(std::fs::read(a.folder.join("sounds").join(&s.file)).unwrap() == std::fs::read(b.folder.join("sounds").join(&o.file)).unwrap());
        }
    }

    #[test]
    fn older_settings_are_brought_up_to_date() {
        let a = pc("old-a", Config::default());
        let old = serde_json::json!({ "params": { "strips": [{ "boost_db": 4.0 }] }, "hotkeys": { "MuteMic": { "ctrl": true, "alt": false, "shift": false, "key": 77 } } });
        forge(&a.file(), &serde_json::json!({ "format": 1, "version": "0.1.0", "config": old }), b"");
        let c = look(&a.file()).unwrap().config;
        assert_eq!((c.params.channels.len(), c.params.channels[0].strip.boost_db, c.hotkeys[0].0), (4, 4.0, Action::Mute(Target::Mic)));
    }
}

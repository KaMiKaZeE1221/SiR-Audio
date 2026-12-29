//! The files of the soundboard: bringing them in, keeping those in memory that
//! are used, and playing them.
use super::decode::{Trouble, RATE};
use super::pcm::{examine, Pcm};
use super::player::{Cue, Order, Sends};
use super::*;
use crate::config::State;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// How much sound stays in memory, and how much is put there ahead of time.
const MOST: usize = 256 * 1024 * 1024;
const AHEAD: usize = 64 * 1024 * 1024;
/// Longer ones are read when they are first played.
const AHEAD_MS: u32 = 30_000;
const ENDINGS: [&str; 12] = ["mp3", "m4a", "m4r", "mp4", "aac", "ogg", "oga", "opus", "wav", "wave", "flac", "mpga"];

/// What came of bringing files in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub added: Vec<SoundId>,
    pub failed: Vec<(String, &'static str)>,
}

impl News {
    pub fn words(&self) -> String {
        let n = self.added.len();
        let mut s = match n {
            0 => String::new(),
            1 => "Added 1 sound. ".into(),
            n => format!("Added {n} sounds. "),
        };
        if let Some((name, why)) = self.failed.first() {
            s += &format!("{name}: {why}");
            if self.failed.len() > 1 {
                s += &format!(" {} more couldn't be added.", self.failed.len() - 1);
            }
        }
        s.trim().into()
    }
}

struct Held {
    pcm: Arc<Pcm>,
    used: Instant,
}

#[derive(Default)]
pub struct Store {
    folder: Option<PathBuf>,
    cache: Mutex<HashMap<String, Held>>,
    news: Mutex<Vec<News>>,
    /// Files on their way in.
    coming: AtomicUsize,
    warmed: AtomicBool,
}

/// Whether this is just the name of a file, and not a way out of our folder.
pub fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && !name.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c))
}

/// A name for people, from that of a file.
fn title(stem: &str) -> String {
    let s: String = stem.chars().map(|c| if c == '_' || c.is_control() { ' ' } else { c }).collect();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    if s.is_empty() { "Sound".into() } else { s }
}

impl Store {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self { folder, ..Default::default() }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn coming(&self) -> usize {
        self.coming.load(Relaxed)
    }

    pub fn take_news(&self) -> Vec<News> {
        std::mem::take(&mut self.news.lock().unwrap())
    }

    /// Deletes our copies of sounds that were removed before the last exit.
    /// Those in `keep` have to wait.
    pub fn clean_up(&self, b: &mut Soundboard, keep: &[String]) {
        let Some(folder) = &self.folder else { return };
        for f in std::mem::take(&mut b.gone) {
            if keep.contains(&f) {
                b.gone.push(f);
            } else if plain(&f) && b.sounds().all(|s| s.file != f) {
                let _ = std::fs::remove_file(folder.join(f));
            }
        }
    }

    /// The sound of a file, at once. If it isn't in memory yet, it arrives there
    /// while it plays.
    fn load(&self, file: &str, ms: u32) -> Arc<Pcm> {
        let mut c = self.cache.lock().unwrap();
        if let Some(h) = c.get_mut(file) {
            if !h.pcm.failed() {
                h.used = Instant::now();
                return h.pcm.clone();
            }
        }
        let pcm = Arc::new(Pcm::new((ms as usize * RATE).div_ceil(1000)));
        c.insert(file.into(), Held { pcm: pcm.clone(), used: Instant::now() });
        let mut sum: usize = c.values().map(|h| h.pcm.bytes()).sum();
        while sum > MOST {
            // Those that play, or are looked at, stay.
            let Some(old) = c.iter().filter(|h| Arc::strong_count(&h.1.pcm) == 1).min_by_key(|h| h.1.used).map(|h| h.0.clone()) else { break };
            sum -= c.remove(&old).map_or(0, |h| h.pcm.bytes());
        }
        drop(c);
        let path = self.folder.as_ref().filter(|_| plain(file)).map(|f| f.join(file)).unwrap_or_default();
        let (to, name) = (pcm.clone(), file.to_string());
        std::thread::spawn(move || {
            if let Err(e) = to.read(&path) {
                note!("Soundboard: {name} can't be played. {}", e.words());
            }
        });
        pcm
    }

    /// For pictures: a sound without a file.
    pub fn pretend(&self, file: &str, sound: &[[f32; 2]]) {
        self.cache.lock().unwrap().insert(file.into(), Held { pcm: Arc::new(Pcm::of(sound)), used: Instant::now() });
    }

    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.cache.lock().unwrap().values().map(|h| h.pcm.bytes()).sum()
    }

    /// A free name in our folder.
    fn free(&self, folder: &Path, stem: &str, ending: &str) -> PathBuf {
        let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).take(60).collect();
        let stem = if stem.trim().is_empty() { "sound" } else { stem.trim() };
        // Windows has devices called "con" and "nul".
        (1..).map(|n| folder.join(format!("{stem}-{n}.{ending}"))).find(|p| !p.exists()).unwrap_or_default()
    }

    /// A free name for a file that was called `name` somewhere else.
    pub(crate) fn free_for(&self, folder: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
        let p = Path::new(name);
        let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| ENDINGS.contains(&e.as_str())).unwrap_or("sound".into());
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // Ours end in a number already.
        let base = stem.rsplit_once('-').filter(|(a, n)| !a.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map_or(stem.as_str(), |s| s.0);
        let first = self.free(folder, base, &ending);
        if !taken.contains(&first) {
            return first;
        }
        (1..).map(|n| self.free(folder, &format!("{base}-{n}"), &ending)).find(|p| !taken.contains(p)).unwrap_or_default()
    }

    /// Copies one file into our folder and looks at the copy.
    fn bring(&self, from: &Path, name: &str) -> Result<Sound, Trouble> {
        let folder = self.folder.as_ref().ok_or(Trouble::Disk)?;
        let meta = std::fs::metadata(from).map_err(|_| Trouble::Missing)?;
        if !meta.is_file() {
            return Err(Trouble::Unknown);
        }
        if meta.len() > decode::MOST_BYTES {
            return Err(Trouble::Large);
        }
        // Before copying anything: is it a sound at all?
        examine_start(from)?;
        std::fs::create_dir_all(folder).map_err(|_| Trouble::Disk)?;
        let p = Path::new(name);
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| ENDINGS.contains(&e.as_str())).unwrap_or("sound".into());
        let to = self.free(folder, &stem, &ending);
        std::fs::copy(from, &to).map_err(|_| {
            let _ = std::fs::remove_file(&to);
            Trouble::Disk
        })?;
        let facts = examine(&to).inspect_err(|_| {
            let _ = std::fs::remove_file(&to);
        })?;
        let file = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Sound { name: title(&stem), file, ms: facts.ms, loudness: facts.loudness, ..Default::default() })
    }
}

fn examine_start(path: &Path) -> Result<(), Trouble> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode::open(path).map(drop))).unwrap_or(Err(Trouble::Damaged))
}

/// Folders stand for the sound files in them.
fn unfold(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let known = |p: &PathBuf| p.extension().is_some_and(|e| ENDINGS.contains(&e.to_string_lossy().to_lowercase().as_str()));
    let mut all = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut inside: Vec<_> = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && known(p)).collect();
            inside.sort();
            all.extend(inside);
        } else {
            all.push(p);
        }
    }
    all.truncate(MAX_SOUNDS);
    all
}

impl State {
    fn cue(&self, s: &Sound, to: Sends) -> Cue {
        let frames = |ms: u32| ms as usize * (RATE / 1000);
        let (a, b) = s.part();
        // An untouched end is that of the file, whatever its length was said to be.
        let end = if s.end.is_none() { usize::MAX } else { frames(b) };
        Cue { id: s.id, pcm: self.sounds.load(&s.file, s.ms), start: frames(a), end, fade_in: frames(s.fade_in), fade_out: frames(s.fade_out), repeat: s.repeat, how: s.how, to }
    }

    /// A press on a sound's button. What it does depends on the sound.
    pub fn press_sound(&self, id: SoundId) -> Result<(), &'static str> {
        let Some((s, to)) = self.peek(|c| Some((c.sounds.sound(id)?.clone(), c.sounds.sends(id, &c.params)))) else { return Err("That sound is gone.") };
        if !self.status.lock().unwrap().live {
            return Err("Turn the mixer on to play sounds.");
        }
        if self.sounds.folder.as_ref().is_some_and(|f| !f.join(&s.file).exists()) {
            return Err("The file of this sound is gone.");
        }
        self.shared.deck.post(Order::Press(self.cue(&s, to)));
        Ok(())
    }

    pub fn release_sound(&self, id: SoundId) {
        self.shared.deck.post(Order::Release(id));
    }

    pub fn stop_sound(&self, id: SoundId) {
        self.shared.deck.post(Order::Stop(id));
    }

    pub fn stop_sounds(&self) {
        self.shared.deck.post(Order::StopAll);
    }

    /// Plays a sound only to the user, from `from` milliseconds on.
    pub fn try_sound(&self, s: &Sound, from: Option<u32>) -> Result<(), &'static str> {
        if !self.status.lock().unwrap().live {
            return Err("Turn the mixer on to listen to it.");
        }
        let me = self.peek(|c| c.sounds.gain(s) * c.sounds.me * c.sounds.me);
        let mut cue = self.cue(s, Sends { me, ..Sends::NONE });
        cue.how = Play::Restart;
        if let Some(ms) = from {
            cue.start = ms as usize * (RATE / 1000);
            cue.fade_in = 0;
        }
        self.shared.deck.post(Order::Press(cue));
        Ok(())
    }

    /// The sound itself, for drawing it.
    pub fn sound_data(&self, s: &Sound) -> Arc<Pcm> {
        self.sounds.load(&s.file, s.ms)
    }

    /// Lets what plays right now follow changed settings.
    pub(crate) fn adjust_sounds(&self, b: &Soundboard, p: &Params) {
        self.shared.duck.store(b.duck_gain().to_bits(), Relaxed);
        for (id, _) in self.shared.deck.playing() {
            self.shared.deck.post(if b.sound(id).is_some() { Order::Adjust(id, b.sends(id, p)) } else { Order::Stop(id) });
        }
    }

    /// Brings one file in under this name, and waits for it.
    pub fn import_one(&self, path: &Path, name: &str, board: u32) -> Result<SoundId, &'static str> {
        let mut s = self.sounds.bring(path, name).map_err(Trouble::words)?;
        let file = s.file.clone();
        self.edit(|c| {
            s.color = COLORS[c.sounds.sounds().count() % COLORS.len()];
            c.sounds.add(board, s)
        }).ok_or_else(|| {
            if let Some(f) = &self.sounds.folder {
                let _ = std::fs::remove_file(f.join(file));
            }
            "The soundboard is full."
        })
    }

    /// Brings files in, each under the name given with it, in the background.
    pub fn import_named(self: &Arc<Self>, files: Vec<(PathBuf, String)>, board: u32, after: impl FnOnce() + Send + 'static) {
        self.sounds.coming.fetch_add(files.len().max(1), Relaxed);
        let state = self.clone();
        std::thread::spawn(move || {
            let mut news = News::default();
            let count = files.len();
            for (path, name) in files {
                match state.import_one(&path, &name, board) {
                    Ok(id) => news.added.push(id),
                    Err(why) => news.failed.push((name, why)),
                }
                state.sounds.coming.fetch_sub(1, Relaxed);
            }
            if count == 0 {
                state.sounds.coming.fetch_sub(1, Relaxed);
            }
            note!("Soundboard: {} files added, {} refused", news.added.len(), news.failed.len());
            state.sounds.news.lock().unwrap().push(news);
            state.sounds.warmed.store(false, Relaxed);
            after();
        });
    }

    pub fn import_sounds(self: &Arc<Self>, paths: Vec<PathBuf>, board: u32) {
        let files = unfold(paths).into_iter().map(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (p, n)
        }).collect();
        self.import_named(files, board, || {});
    }

    /// A few sounds made by this app, on a board of their own.
    pub fn add_starter_sounds(self: &Arc<Self>) -> Option<u32> {
        self.sounds.folder.as_ref()?;
        let board = self.edit(|c| {
            // An empty first board is as good as a new one.
            match &c.sounds.boards[..] {
                [b] if b.sounds.is_empty() => Some(b.id),
                _ => c.sounds.add_board("Starter sounds"),
            }
        })?;
        self.sounds.coming.fetch_add(1, Relaxed);
        let state = self.clone();
        std::thread::spawn(move || {
            let mut news = News::default();
            let folder = state.sounds.folder.clone().unwrap_or_default();
            let _ = std::fs::create_dir_all(&folder);
            for (i, m) in starter::ALL.iter().enumerate() {
                let path = state.sounds.free(&folder, m.name, "wav");
                let facts = std::fs::write(&path, starter::wav(&(m.make)())).map_err(|_| Trouble::Disk).and_then(|_| examine(&path));
                let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                match facts {
                    Ok(f) => {
                        let s = Sound { name: m.name.into(), icon: m.icon.into(), color: COLORS[i % COLORS.len()], file, ms: f.ms, loudness: f.loudness, ..Default::default() };
                        news.added.extend(state.edit(|c| c.sounds.add(board, s)));
                    }
                    Err(e) => news.failed.push((m.name.into(), e.words())),
                }
            }
            state.sounds.news.lock().unwrap().push(news);
            state.sounds.coming.fetch_sub(1, Relaxed);
            state.sounds.warmed.store(false, Relaxed);
        });
        Some(board)
    }

    /// Reads short sounds before anyone presses them. Does nothing while there
    /// is nothing new, or no mixer to play them.
    pub fn warm_sounds(self: &Arc<Self>) {
        if self.sounds.warmed.load(Relaxed) || !self.status.lock().unwrap().live {
            return;
        }
        self.sounds.warmed.store(true, Relaxed);
        if self.peek(|c| c.sounds.sounds().next().is_some()) {
            let state = self.clone();
            std::thread::spawn(move || state.warm());
        }
    }

    fn warm(&self) {
        let mut left = AHEAD;
        for (file, ms) in self.peek(|c| c.sounds.sounds().filter(|s| s.ms <= AHEAD_MS).map(|s| (s.file.clone(), s.ms)).collect::<Vec<_>>()) {
            let size = ms as usize * RATE / 1000 * 4;
            if size > left {
                break;
            }
            left -= size;
            // One after the other: there is no hurry.
            let pcm = self.sounds.load(&file, ms);
            while !pcm.ready() && !pcm.failed() {
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        }
    }
}

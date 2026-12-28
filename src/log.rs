//! A log for finding out what went wrong. Names of devices and apps go in;
//! sound, key presses and folders never do.
use serde::{Deserialize, Serialize};
use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Off,
    /// Starts, stops, devices, routing and errors.
    #[default]
    Normal,
    /// Also every look at apps and devices that led to a decision.
    Advanced,
}

/// One full file, and how many of them are kept.
const SIZE: u64 = 1_000_000;
const KEEP: u32 = 5;
const NAME: &str = "sir-audio";

struct Out {
    dir: PathBuf,
    file: File,
    size: u64,
    limit: u64,
    last: String,
    repeats: u32,
}

static LEVEL: AtomicU8 = AtomicU8::new(0);
static OUT: Mutex<Option<Out>> = Mutex::new(None);

fn path(dir: &Path, n: u32) -> PathBuf {
    dir.join(if n == 0 { format!("{NAME}.log") } else { format!("{NAME}.{n}.log") })
}

impl Out {
    fn open(dir: &Path, limit: u64) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = OpenOptions::new().create(true).append(true).open(path(dir, 0))?;
        let size = file.metadata()?.len();
        Ok(Self { dir: dir.into(), file, size, limit, last: String::new(), repeats: 0 })
    }

    fn line(&mut self, text: &str) {
        // The same thing over and over takes one line, not a full disk.
        if text == self.last {
            self.repeats += 1;
            return;
        }
        if self.repeats > 0 {
            let n = std::mem::take(&mut self.repeats);
            self.put(&format!("(the same again, {n} times)"));
        }
        self.last = text.into();
        self.put(text);
    }

    fn put(&mut self, text: &str) {
        if self.size > self.limit {
            for n in (0..KEEP - 1).rev() {
                let _ = std::fs::rename(path(&self.dir, n), path(&self.dir, n + 1));
            }
            let Ok(fresh) = Self::open(&self.dir, self.limit) else { return };
            (self.file, self.size) = (fresh.file, fresh.size);
        }
        let line = format!("{}  {}\r\n", stamp(), text.replace(['\r', '\n'], " "));
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.size += line.len() as u64;
        }
    }
}

#[cfg(windows)]
fn stamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

#[cfg(not(windows))]
fn stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}.{:03}", t.as_secs(), t.subsec_millis())
}

/// Starts writing into `dir`. Without this nothing is ever written.
pub fn start(dir: &Path, level: Level) {
    *OUT.lock().unwrap() = Out::open(dir, SIZE).ok();
    set_level(level);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|l| format!("{}:{}", l.file().rsplit(['/', '\\']).next().unwrap_or(""), l.line())).unwrap_or_default();
        let why = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        write(Level::Normal, format_args!("CRASH at {place}: {why}"));
        before(info);
    }));
}

pub fn set_level(level: Level) {
    let old = LEVEL.swap(level as u8, Relaxed);
    if old != level as u8 && level != Level::Off {
        write(Level::Normal, format_args!("Logging: {level:?}"));
    }
}

pub fn write(level: Level, text: Arguments) {
    if LEVEL.load(Relaxed) < level as u8 {
        return;
    }
    // Also after a crash on another thread.
    let mut out = OUT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = &mut *out {
        o.line(&text.to_string());
    }
}

/// For the normal log.
#[macro_export]
macro_rules! note {
    ($($t:tt)*) => { $crate::log::write($crate::log::Level::Normal, format_args!($($t)*)) };
}

/// For the advanced log only.
#[macro_export]
macro_rules! detail {
    ($($t:tt)*) => { $crate::log::write($crate::log::Level::Advanced, format_args!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_stay_small_and_repeats_take_one_line() {
        let dir = std::env::temp_dir().join(format!("sir-audio-log-{}", std::process::id()));
        let mut o = Out::open(&dir, 2000).unwrap();
        for i in 0..2000 {
            o.line(&format!("line {i}"));
        }
        let sizes: Vec<_> = (0..KEEP + 2).map(|n| std::fs::metadata(path(&dir, n)).map(|m| m.len())).collect();
        assert!(sizes[..KEEP as usize].iter().all(|s| s.as_ref().is_ok_and(|s| *s < 2100)), "{sizes:?}");
        assert!(sizes[KEEP as usize..].iter().all(Result::is_err));
        (0..500).for_each(|_| o.line("no\r\nluck"));
        o.line("done");
        let text = std::fs::read_to_string(path(&dir, 0)).unwrap();
        assert!(text.contains("  no  luck\r\n") && text.contains("(the same again, 499 times)"), "{text}");
        drop(o);
        for n in 0..KEEP {
            let _ = std::fs::remove_file(path(&dir, n));
        }
        let _ = std::fs::remove_dir(&dir);
    }
}

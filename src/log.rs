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
/// The open file, for a crash note that can't wait for anything.
#[cfg(windows)]
static HANDLE: std::sync::atomic::AtomicPtr<std::ffi::c_void> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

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

    #[cfg(windows)]
    fn remember(&self) {
        use std::os::windows::io::AsRawHandle;
        HANDLE.store(self.file.as_raw_handle(), Relaxed);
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
            #[cfg(windows)]
            self.remember();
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

/// A crash inside Windows or a driver, which Rust knows nothing about: writes
/// what kind and where, then lets Windows make its own report. The program is
/// broken by now, so this takes no memory and waits for nothing.
#[cfg(windows)]
unsafe extern "system" fn last_words(info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use std::fmt::Write;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE as Handle, HMODULE};
    use windows::Win32::Storage::FileSystem::WriteFile;
    use windows::Win32::System::LibraryLoader::*;
    struct Text([u8; 400], usize);
    impl Write for Text {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            let n = s.len().min(self.0.len() - self.1);
            self.0[self.1..][..n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            Ok(())
        }
    }
    let file = HANDLE.load(Relaxed);
    if file.is_null() || info.is_null() || (*info).ExceptionRecord.is_null() {
        return 0;
    }
    let record = &*(*info).ExceptionRecord;
    let at = record.ExceptionAddress as usize;
    let mut module = HMODULE::default();
    let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR(at as *const u16), &mut module);
    let mut path = [0u16; 260];
    let path = if module.is_invalid() { &path[..0] } else { let n = GetModuleFileNameW(Some(module), &mut path) as usize; &path[..n] };
    let name = path.iter().rposition(|c| *c == b'\\' as u16).map_or(path, |i| &path[i + 1..]);
    let t = windows::Win32::System::SystemInformation::GetLocalTime();
    let mut text = Text([0; 400], 0);
    let _ = write!(text, "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  CRASH {:#010x} in ", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, record.ExceptionCode.0);
    for c in char::decode_utf16(name.iter().copied()) {
        let _ = text.write_char(c.unwrap_or('?'));
    }
    let _ = write!(text, "+{:#x}\r\n", at.wrapping_sub(module.0 as usize));
    let _ = WriteFile(Handle(file), Some(&text.0[..text.1]), None, None);
    0
}

/// Starts writing into `dir`. Without this nothing is ever written.
pub fn start(dir: &Path, level: Level) {
    let out = Out::open(dir, SIZE).ok();
    #[cfg(windows)]
    {
        out.iter().for_each(Out::remember);
        unsafe { windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(last_words)) };
    }
    *OUT.lock().unwrap() = out;
    set_level(level);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|l| format!("{}:{}", l.file().rsplit(['/', '\\']).next().unwrap_or(""), l.line())).unwrap_or_default();
        let why = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        // Also with the log switched off.
        put(format_args!("CRASH at {place}: {why}"));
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
    put(text);
}

/// Writes at any level. See `always!`.
pub fn put(text: Arguments) {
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

/// Also with the log switched off: rare things that are worth finding later.
#[macro_export]
macro_rules! always {
    ($($t:tt)*) => { $crate::log::put(format_args!($($t)*)) };
}

/// For the advanced log only.
#[macro_export]
macro_rules! detail {
    ($($t:tt)*) => { $crate::log::write($crate::log::Level::Advanced, format_args!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs itself again and crashes there, once in Rust and once below it,
    /// with the log switched off.
    #[test]
    #[cfg(windows)]
    fn a_crash_leaves_its_reason() {
        const DIR: &str = "SIR_AUDIO_CRASH_TEST";
        if let Ok(dir) = std::env::var(DIR) {
            start(Path::new(&dir), Level::Off);
            let _ = std::thread::spawn(|| panic!("a broken promise")).join();
            unsafe {
                use windows::Win32::System::Diagnostics::Debug::*;
                // No report window or crash dump for this one.
                SetErrorMode(SEM_NOGPFAULTERRORBOX | SEM_FAILCRITICALERRORS);
                std::ptr::read_volatile(std::hint::black_box(8 as *const u32));
            }
        }
        let dir = std::env::temp_dir().join(format!("sir-audio-crash-{}", std::process::id()));
        let end = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "log::tests::a_crash_leaves_its_reason"]).env(DIR, &dir).output().unwrap();
        let text = std::fs::read_to_string(path(&dir, 0)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(end.status.code(), Some(0xC000_0005_u32 as i32));
        assert!(text.contains(": a broken promise\r\n") && text.contains("CRASH 0xc0000005 in sir_audio"), "{text}");
    }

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

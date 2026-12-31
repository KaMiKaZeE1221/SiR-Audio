//! New versions, from this app's releases on GitHub, the way the other SiR apps
//! do it: `latest.yml` on the newest release names the installer, its size and
//! its checksums. Nothing is downloaded or installed without a click.
use crate::config::State;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const REPOSITORY: &str = "KaMiKaZeE1221/SiR-Audio";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Far more than an installer needs, but not a full disk.
const MOST: u64 = 400 << 20;

/// What `latest.yml` says about the newest release.
#[derive(Clone, Debug, PartialEq)]
pub struct Latest {
    pub version: String,
    pub size: u64,
    sha256: [u8; 32],
}

/// The newest release, wherever that is by now. Nothing in it comes from the network.
pub fn newest_page() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

impl Latest {
    /// Not taken from the file, so that it can't name anything else.
    fn installer(&self) -> String {
        format!("SiR-Audio-Setup-{}.exe", self.version)
    }

    fn path(&self) -> String {
        format!("/{REPOSITORY}/releases/download/V{}_Release/{}", self.version, self.installer())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// This is the newest.
    Current,
    Found(Latest),
    /// How many bytes are here.
    Loading(Latest, u64),
    Ready(Latest, PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    phase: Mutex<Phase>,
    got: AtomicU64,
}

impl Updates {
    pub fn phase(&self) -> Phase {
        match &*self.phase.lock().unwrap() {
            Phase::Loading(l, _) => Phase::Loading(l.clone(), self.got.load(Relaxed)),
            p => p.clone(),
        }
    }

    pub fn set(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
    }

    /// For the small mark next to Settings.
    pub fn waiting(&self) -> bool {
        matches!(&*self.phase.lock().unwrap(), Phase::Found(_) | Phase::Loading(..) | Phase::Ready(..))
    }
}

/// `1.2.3`, nothing else: it becomes part of an address and a file name.
fn numbers(v: &str) -> Option<[u32; 3]> {
    let parts: Vec<&str> = v.split('.').collect();
    let mut out = [0; 3];
    if parts.len() != 3 {
        return None;
    }
    for (o, p) in out.iter_mut().zip(parts) {
        if p.is_empty() || p.len() > 6 || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        *o = p.parse().ok()?;
    }
    Some(out)
}

pub fn newer(than: &str, v: &str) -> bool {
    matches!((numbers(than), numbers(v)), (Some(a), Some(b)) if b > a)
}

/// Reads the few lines that matter. Anything odd means there is no update.
pub fn read(text: &str) -> Option<Latest> {
    let find = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.trim().trim_start_matches("- ").split_once(':')?;
            (k.trim() == key).then(|| v.trim().trim_matches(['\'', '"']).to_string())
        })
    };
    let version = find("version").filter(|v| numbers(v).is_some())?;
    let hex = find("sha256").filter(|h| h.len() == 64 && h.is_ascii())?;
    let mut sha256 = [0; 32];
    for (i, b) in sha256.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    let size = find("size")?.parse().ok().filter(|s| (1..=MOST).contains(s))?;
    let l = Latest { version, size, sha256 };
    (find("path")? == l.installer()).then_some(l)
}

/// Looks for a new version. Only a click makes failures worth mentioning.
pub fn check(state: &Arc<State>, asked: bool) {
    let u = &state.updates;
    {
        let mut p = u.phase.lock().unwrap();
        if matches!(*p, Phase::Checking | Phase::Loading(..) | Phase::Ready(..)) {
            return;
        }
        if asked {
            *p = Phase::Checking;
        }
    }
    let state = state.clone();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let got = web::get(&format!("/{REPOSITORY}/releases/latest/download/latest.yml"), 64 << 10, &mut |b| {
            text.extend_from_slice(b);
            Ok(())
        });
        let now = match got {
            Ok(()) => match read(&String::from_utf8_lossy(&text)) {
                Some(l) if newer(VERSION, &l.version) => Phase::Found(l),
                Some(_) => Phase::Current,
                None => Phase::Failed("The newest release can't be installed from here. Have a look at its page.".into()),
            },
            Err(web::Trouble::Status(404)) => Phase::Failed("There is no release to compare with yet.".into()),
            Err(e) => Phase::Failed(format!("Couldn't reach GitHub ({e}). Try again later.")),
        };
        match &now {
            Phase::Found(l) => note!("Update: {} is available", l.version),
            Phase::Failed(e) => note!("Update: {e}"),
            _ => {}
        }
        if asked || !matches!(now, Phase::Failed(_)) {
            state.updates.set(now);
        }
        redraw();
    });
}

/// Gets the installer and compares it with its checksum.
pub fn download(state: &Arc<State>, l: Latest) {
    state.updates.got.store(0, Relaxed);
    state.updates.set(Phase::Loading(l.clone(), 0));
    let state = state.clone();
    std::thread::spawn(move || {
        let folder = std::env::temp_dir().join("SiR-Audio-Update");
        let done = fetch(&l, &folder, &state.updates.got, |sink| web::get(&l.path(), l.size, sink).map_err(|e| format!("The download failed ({e}).")));
        note!("Update: {}", match &done {
            Ok(_) => format!("{} is downloaded and its checksum is right", l.version),
            Err(e) => e.clone(),
        });
        state.updates.set(match done {
            Ok(path) => Phase::Ready(l, path),
            Err(e) => Phase::Failed(e),
        });
        redraw();
    });
}

type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> std::io::Result<()>;

fn fetch(l: &Latest, folder: &std::path::Path, got: &AtomicU64, load: impl FnOnce(Sink) -> Result<(), String>) -> Result<PathBuf, String> {
    use std::io::Write;
    let disk = |e: std::io::Error| format!("The installer couldn't be saved ({e}).");
    std::fs::create_dir_all(folder).map_err(disk)?;
    let (target, part) = (folder.join(l.installer()), folder.join(format!("{}.part", l.installer())));
    let mut file = std::fs::File::create(&part).map_err(disk)?;
    let mut sum = Sha256::new();
    let mut size = 0;
    let loaded = load(&mut |b| {
        sum.update(b);
        size += b.len() as u64;
        got.store(size, Relaxed);
        file.write_all(b)
    });
    drop(file);
    let right = loaded.and_then(|()| {
        let same = size == l.size && sum.finalize()[..] == l.sha256;
        same.then_some(()).ok_or("The download doesn't match its published checksum, so it was deleted.".to_string())
    });
    if let Err(e) = right {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &target).map_err(disk)?;
    Ok(target)
}

/// Opens the installer, which closes this app when the user goes on with it.
/// Checks it once more, and nobody can change the file in between.
#[cfg(windows)]
pub fn install(l: &Latest, path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::core::{w, HSTRING};
    let gone = |_| "The downloaded installer is gone. Download it again.".to_string();
    // Others may read it, but not write or delete it.
    let mut file = std::fs::OpenOptions::new().read(true).share_mode(1).open(path).map_err(gone)?;
    let mut sum = Sha256::new();
    std::io::copy(&mut file, &mut sum).map_err(gone)?;
    if sum.finalize()[..] != l.sha256 {
        return Err("The downloaded installer was changed. Download it again.".into());
    }
    let r = unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(path), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    // The installer reads itself while it starts.
    std::thread::sleep(Duration::from_millis(500));
    if r.0 as isize > 32 { Ok(()) } else { Err(format!("Windows couldn't open the installer ({}).", r.0 as isize)) }
}

/// Opens a page of this project in the browser.
#[cfg(windows)]
pub fn open_page(url: &str) {
    use windows::core::{w, HSTRING};
    if url.starts_with("https://github.com/") {
        unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    }
}

fn redraw() {
    #[cfg(windows)]
    crate::win::system::repaint();
}

/// Looks shortly after the start and then once a day, if that is wanted.
pub fn start(state: Arc<State>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        loop {
            if state.peek(|c| c.check_updates) {
                check(&state, false);
                std::thread::sleep(Duration::from_secs(24 * 3600));
            } else {
                std::thread::sleep(Duration::from_secs(600));
            }
        }
    });
}

/// Windows' own HTTPS, with its proxy settings and certificate checks.
#[cfg(windows)]
mod web {
    use std::ffi::c_void;
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;

    #[derive(Debug)]
    pub enum Trouble {
        Status(u32),
        Other(String),
    }

    impl std::fmt::Display for Trouble {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            match self {
                Trouble::Status(s) => write!(f, "answer {s}"),
                Trouble::Other(e) => f.write_str(e),
            }
        }
    }

    impl From<windows::core::Error> for Trouble {
        fn from(e: windows::core::Error) -> Self {
            Trouble::Other(match e.code().0 as u32 & 0xffff {
                12007 | 12029 => "no connection".into(),
                12002 => "it took too long".into(),
                12175 => "the secure connection failed".into(),
                n => format!("error {n}"),
            })
        }
    }

    struct Handle(*mut c_void);

    impl Handle {
        fn new(h: *mut c_void) -> Result<Self, Trouble> {
            if h.is_null() { Err(windows::core::Error::from_thread().into()) } else { Ok(Self(h)) }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    /// Gets something from github.com, only over HTTPS, and says nothing about
    /// this PC but the app's name.
    pub fn get(path: &str, most: u64, sink: super::Sink) -> Result<(), Trouble> {
        unsafe {
            let session = Handle::new(WinHttpOpen(w!("SiR-Audio"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
            WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000)?;
            let server = Handle::new(WinHttpConnect(session.0, w!("github.com"), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
            let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
            let set = |option: u32, v: u32| WinHttpSetOption(Some(request.0), option, Some(&v.to_ne_bytes()));
            set(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION)?;
            // GitHub hands files over from another of its addresses: never without HTTPS.
            set(WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP)?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            let (mut status, mut len) = (0u32, 4u32);
            WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut _ as *mut _), &mut len, std::ptr::null_mut())?;
            if status != 200 {
                return Err(Trouble::Status(status));
            }
            let mut buf = vec![0u8; 128 << 10];
            let mut all = 0;
            loop {
                let mut n = 0;
                WinHttpReadData(request.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n)?;
                if n == 0 {
                    return Ok(());
                }
                all += n as u64;
                if all > most {
                    return Err(Trouble::Other("it is larger than it should be".into()));
                }
                sink(&buf[..n as usize]).map_err(|e| Trouble::Other(e.to_string()))?;
            }
        }
    }

    /// The same helper against another of our releases, to see it work for real.
    #[cfg(test)]
    mod tests {
        #[test]
        #[ignore = "uses the internet"]
        fn gets_a_file_through_githubs_redirect() {
            let mut text = Vec::new();
            super::get("/KaMiKaZeE1221/SiR-System-Suite/releases/latest/download/latest.yml", 64 << 10, &mut |b| {
                text.extend_from_slice(b);
                Ok(())
            })
            .unwrap();
            assert!(String::from_utf8(text).unwrap().starts_with("version: "));
            let missing = super::get("/KaMiKaZeE1221/SiR-System-Suite/releases/latest/download/nothing.yml", 100, &mut |_| Ok(()));
            assert!(matches!(missing, Err(super::Trouble::Status(404))));
            let large = super::get("/KaMiKaZeE1221/SiR-System-Suite/releases/latest/download/latest.yml", 10, &mut |_| Ok(()));
            assert!(large.is_err());
        }
    }
}

#[cfg(not(windows))]
mod web {
    pub use std::io::Error as Other;
    #[derive(Debug)]
    pub enum Trouble {
        Status(u32),
    }
    impl std::fmt::Display for Trouble {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("only on Windows")
        }
    }
    pub fn get(_: &str, _: u64, _: super::Sink) -> Result<(), Trouble> {
        Err(Trouble::Status(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn yml(version: &str, name: &str, size: usize, sum: &str) -> String {
        format!("version: {version}\nfiles:\n  - url: {name}\n    sha512: abc==\n    sha256: {sum}\n    size: {size}\npath: {name}\nsha512: abc==\nreleaseDate: '2026-12-29T00:00:00.000Z'\n")
    }

    #[test]
    fn only_a_sound_release_file_counts() {
        let sum = hex(&Sha256::digest(b"app"));
        let good = read(&yml("0.7.0", "SiR-Audio-Setup-0.7.0.exe", 3, &sum)).unwrap();
        assert_eq!((good.version.as_str(), good.size), ("0.7.0", 3));
        assert_eq!(newest_page(), "https://github.com/KaMiKaZeE1221/SiR-Audio/releases/latest");
        assert!(good.path().starts_with("/KaMiKaZeE1221/SiR-Audio/releases/download/V0.7.0_Release/"));
        assert!(read(&yml("0.7.0", "SiR-Audio-Setup-0.7.0.exe", 3, "")).is_none(), "no checksum");
        assert!(read(&yml("0.7.0", "SiR-Audio-Setup-0.7.0.exe", 3, &"é".repeat(32))).is_none());
        assert!(read(&yml("0.7.0", "../other.exe", 3, &sum)).is_none());
        assert!(read(&yml("0.7.0/../../x", "SiR-Audio-Setup-0.7.0/../../x.exe", 3, &sum)).is_none());
        assert!(read(&yml("0.7.0", "SiR-Audio-Setup-0.7.0.exe", usize::MAX, &sum)).is_none());
        assert!(read("").is_none() && read("<html>not found</html>").is_none());
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("0.6.0", "0.10.0") && newer("0.6.0", "1.0.0") && newer("0.6.0", "0.6.1"));
        assert!(!newer("0.6.0", "0.6.0") && !newer("0.6.0", "0.5.9") && !newer("0.6.0", "0.7") && !newer("0.6.0", "0.7.0-beta"));
    }

    #[test]
    fn a_wrong_download_is_deleted() {
        let folder = std::env::temp_dir().join(format!("sir-audio-update-test-{}", std::process::id()));
        let l = Latest { version: "9.9.9".into(), size: 3, sha256: Sha256::digest(b"app").into() };
        let got = AtomicU64::new(0);
        let with = |data: &'static [u8]| fetch(&l, &folder, &got, |sink| sink(data).map_err(|e| e.to_string()));
        for bad in [&b"apq"[..], b"ap", b"appp", b""] {
            assert!(with(bad).unwrap_err().contains("checksum"));
        }
        assert!(fetch(&l, &folder, &got, |_| Err("offline".into())).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        let path = with(b"app").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"app");
        // Swapped after the check: it isn't opened.
        #[cfg(windows)]
        {
            std::fs::write(&path, b"bad").unwrap();
            assert!(install(&l, &path).unwrap_err().contains("changed"));
            std::fs::remove_file(&path).unwrap();
            assert!(install(&l, &path).unwrap_err().contains("gone"));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

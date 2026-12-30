use crate::config::DefaultDevices;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{FILETIME, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Runs a call into Windows' sound service. Slow ones are in the advanced log,
/// and while devices come and go nearly all of them.
pub fn timed<T>(what: &str, call: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = call();
    let took = start.elapsed();
    if took >= Duration::from_millis(if settling() { 5 } else { 100 }) {
        detail!("Sound service: {what} took {} ms", took.as_millis());
    }
    result
}

unsafe fn take(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    if let Some(e) = KNOWN.with_borrow(|k| k.as_ref().map(|k| k.list.clone())) {
        return Ok(e);
    }
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Goes up whenever Windows says that something about its devices changed.
static CHANGES: AtomicU32 = AtomicU32::new(0);
/// Just in case a change goes by unannounced.
const TRUST: Duration = Duration::from_secs(2);

/// Answers that stay the same until Windows announces a change.
struct Known {
    list: IMMDeviceEnumerator,
    changes: u32,
    since: Instant,
    defaults: Option<DefaultDevices>,
    active: Option<Vec<String>>,
    /// Outputs, then inputs.
    managers: [Option<Vec<(String, IAudioSessionManager2)>>; 2],
}

thread_local! {
    static KNOWN: RefCell<Option<Known>> = const { RefCell::new(None) };
}

/// Where Windows writes down every sound device, whether it is there, and when
/// it was last made a default.
const LIST: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio");

/// When each device's entry was last written. Names and levels are kept further
/// down and don't count.
fn written(list: HKEY) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for flow in [w!("Render"), w!("Capture")] {
        let mut all = HKEY::default();
        if unsafe { RegOpenKeyExW(list, flow, None, KEY_READ, &mut all) }.is_err() {
            continue;
        }
        for i in 0.. {
            let mut name = [0u16; 128];
            let mut len = name.len() as u32;
            let mut time = FILETIME::default();
            if unsafe { RegEnumKeyExW(all, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, Some(&mut time)) }.is_err() {
                break;
            }
            out.push((String::from_utf16_lossy(&name[..len as usize]), (time.dwHighDateTime as i64) << 32 | time.dwLowDateTime as i64));
        }
        unsafe {
            let _ = RegCloseKey(all);
        }
    }
    out
}

/// Which devices are there according to that list, with the Windows id of the
/// device behind each. Never asks the sound service, so it can't be held up by it
/// or hold it up.
pub fn listed() -> Vec<(String, String)> {
    let mut found = Vec::new();
    unsafe {
        let mut list = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, LIST, None, KEY_READ | KEY_WOW64_64KEY, &mut list).is_err() {
            return found;
        }
        for (flow, prefix) in [("Render", "{0.0.0.00000000}."), ("Capture", "{0.0.1.00000000}.")] {
            let mut all = HKEY::default();
            if RegOpenKeyExW(list, &HSTRING::from(flow), None, KEY_READ, &mut all).is_err() {
                continue;
            }
            for i in 0.. {
                let mut name = [0u16; 128];
                let mut len = name.len() as u32;
                if RegEnumKeyExW(all, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                let name = String::from_utf16_lossy(&name[..len as usize]);
                let (mut state, mut size) = (0u32, 4u32);
                let entry = HSTRING::from(name.as_str());
                if RegGetValueW(all, &entry, w!("DeviceState"), RRF_RT_REG_DWORD, None, Some(&mut state as *mut u32 as *mut _), Some(&mut size)).is_err() || state != DEVICE_STATE_ACTIVE.0 {
                    continue;
                }
                let mut text = [0u16; 512];
                let mut size = size_of_val(&text) as u32;
                let details = HSTRING::from(format!(r"{name}\Properties"));
                if RegGetValueW(all, &details, w!("{b3f8fa53-0004-438e-9003-51a46e139bfc},2"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as *mut _), Some(&mut size)).is_err() {
                    continue;
                }
                let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
                let text = String::from_utf16_lossy(&text[..end]);
                found.push((format!("{prefix}{name}"), text.split_once('.').map_or(text.clone(), |t| t.1.to_string())));
            }
            let _ = RegCloseKey(all);
        }
        let _ = RegCloseKey(list);
    }
    found
}

/// Calls `ring` after every change below `root\path`, on a thread of its own
/// that stays for good.
fn watch(root: HKEY, path: PCWSTR, ring: impl Fn() + Send + 'static) -> Result<()> {
    let mut key = HKEY::default();
    let bell = unsafe {
        RegOpenKeyExW(root, path, None, KEY_READ | KEY_WOW64_64KEY, &mut key).ok()?;
        CreateEventW(None, false, false, None)?
    };
    let (key, bell) = (key.0 as usize, bell.0 as usize);
    std::thread::spawn(move || unsafe {
        let (key, bell) = (HKEY(key as *mut _), HANDLE(bell as *mut _));
        let mut before = written(key);
        // Asked for before looking, so nothing goes by in between.
        while RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(bell), true).is_ok() {
            let now = written(key);
            if now != before {
                before = now;
                ring();
            }
            WaitForSingleObject(bell, INFINITE);
            // Several values are written in a row.
            std::thread::sleep(Duration::from_millis(15));
        }
    });
    Ok(())
}

/// Starts noticing changes, once.
///
/// Not by asking Windows' sound service to call us, as 0.6.1 to 0.9.1 did. It
/// tells every program that asked about each new device before it goes on to the
/// next one, and since then a start of ours often took it 2 or 4 seconds for
/// each. Its own list says the same, and nobody has to wait for us.
fn listen() -> Result<()> {
    static LISTENING: Mutex<bool> = Mutex::new(false);
    let mut listening = LISTENING.lock().unwrap_or_else(|e| e.into_inner());
    if !*listening {
        // Keeps COM up when the thread that asked first has ended.
        unsafe { CoIncrementMTAUsage()? };
        watch(HKEY_LOCAL_MACHINE, LIST, changed)?;
        *listening = true;
    }
    Ok(())
}

/// When that was, in milliseconds since the first look.
static CHANGED_AT: AtomicU32 = AtomicU32::new(u32::MAX);

fn clock() -> u32 {
    static ZERO: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    ZERO.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// What was known about devices no longer counts.
pub fn changed() {
    CHANGED_AT.store(clock(), Relaxed);
    CHANGES.fetch_add(1, Relaxed);
}

/// Something changed a moment ago. Windows writes that down first and acts on
/// it later, so answers may still be old.
pub fn settling() -> bool {
    let at = CHANGED_AT.load(Relaxed);
    at != u32::MAX && clock().wrapping_sub(at) < 6000
}

pub fn changes() -> u32 {
    CHANGES.load(Relaxed)
}

/// For a thread that asks the same things over and over: from now on it only
/// asks again after a change. Others always get a fresh answer.
pub fn remember() {
    let start = || -> Result<Known> {
        listen()?;
        Ok(Known { list: enumerator()?, changes: changes(), since: Instant::now(), defaults: None, active: None, managers: [None, None] })
    };
    match start() {
        Ok(k) => KNOWN.with_borrow_mut(|known| *known = Some(k)),
        Err(e) => note!("Windows won't announce changes of devices ({e}); asking all the time instead"),
    }
}

/// The remembered answer, or a new one.
fn known<T: Clone>(slot: fn(&mut Known) -> &mut Option<T>, ask: impl FnOnce() -> T) -> T {
    let old = KNOWN.with_borrow_mut(|k| {
        let k = k.as_mut()?;
        let now = changes();
        if k.changes != now || k.since.elapsed() > if settling() { Duration::from_millis(150) } else { TRUST } {
            (k.changes, k.since) = (now, Instant::now());
            (k.defaults, k.active, k.managers) = (None, None, [None, None]);
        }
        slot(k).clone()
    });
    old.unwrap_or_else(|| {
        let new = ask();
        KNOWN.with_borrow_mut(|k| if let Some(k) = k { *slot(k) = Some(new.clone()) });
        new
    })
}

pub fn default_id(capture: bool) -> Option<String> {
    let flow = if capture { eCapture } else { eRender };
    unsafe { Some(take(enumerator().ok()?.GetDefaultAudioEndpoint(flow, eConsole).ok()?.GetId().ok()?)) }
}

/// Every connected output and input.
pub fn active_ids() -> Vec<String> {
    let list = |flow| -> Result<Vec<String>> {
        unsafe {
            let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            Ok((0..all.GetCount()?).filter_map(|i| Some(take(all.Item(i).ok()?.GetId().ok()?))).collect())
        }
    };
    known(|k| &mut k.active, || timed("listing devices", || [eRender, eCapture].into_iter().flat_map(|f| list(f).unwrap_or_default()).collect()))
}

/// Outputs and inputs that were turned off in Windows' settings.
pub fn turned_off() -> Vec<String> {
    let list = |flow| -> Result<Vec<String>> {
        unsafe {
            let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_DISABLED)?;
            Ok((0..all.GetCount()?).filter_map(|i| Some(take(all.Item(i).ok()?.GetId().ok()?))).collect())
        }
    };
    timed("listing devices that are off", || [eRender, eCapture].into_iter().flat_map(|f| list(f).unwrap_or_default()).collect())
}

/// For the log: a device's full name.
pub fn name(id: &str) -> String {
    super::stream::name_of(id).unwrap_or_else(|| "an unknown device".into())
}

/// Windows' default devices.
pub fn defaults() -> DefaultDevices {
    let read = |flow, role| unsafe { Some(take(enumerator().ok()?.GetDefaultAudioEndpoint(flow, role).ok()?.GetId().ok()?)) };
    known(|k| &mut k.defaults, || timed("reading the defaults", || [read(eRender, eConsole), read(eRender, eCommunications), read(eCapture, eConsole), read(eCapture, eCommunications)]))
}

fn endpoint_volume(id: &str) -> Result<IAudioEndpointVolume> {
    unsafe { enumerator()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None) }
}

pub fn endpoint_muted(id: &str) -> Result<bool> {
    unsafe { Ok(endpoint_volume(id)?.GetMute()?.as_bool()) }
}

pub fn set_endpoint_mute(id: &str, mute: bool) -> Result<()> {
    unsafe { endpoint_volume(id)?.SetMute(mute, std::ptr::null()) }
}

pub fn endpoint_level(id: &str) -> Result<f32> {
    unsafe { endpoint_volume(id)?.GetMasterVolumeLevelScalar() }
}

/// The first part of a device's name: "Speakers" in "Speakers (USB Audio)".
pub const MAIN_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };

pub fn main_name(id: &str) -> Result<String> {
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
    timed("reading a name", || unsafe {
        let mut value = enumerator()?.GetDevice(&HSTRING::from(id))?.OpenPropertyStore(STGM_READ)?.GetValue(&MAIN_NAME)?;
        let text = PropVariantToStringAlloc(&value).map(|p| take(p));
        let _ = PropVariantClear(&mut value);
        text
    })
}

/// Every active output or input, with the Windows id of the device behind it.
/// Reads properties only; nothing is opened.
pub fn hardware_ids(capture: bool) -> Vec<(String, String)> {
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
    /// "{1}." followed by the device id.
    const DEVICE: PROPERTYKEY =
        PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc), pid: 2 };
    let flow = if capture { eCapture } else { eRender };
    let read = |dev: &IMMDevice| -> Result<(String, String)> {
        unsafe {
            let id = take(dev.GetId()?);
            let mut value = dev.OpenPropertyStore(STGM_READ)?.GetValue(&DEVICE)?;
            let text = PropVariantToStringAlloc(&value).map(|p| take(p));
            let _ = PropVariantClear(&mut value);
            let text = text?;
            Ok((id, text.split_once('.').map_or(text.clone(), |t| t.1.to_string())))
        }
    };
    let list = || -> Result<Vec<_>> {
        unsafe {
            let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            Ok((0..all.GetCount()?).filter_map(|i| read(&all.Item(i).ok()?).ok()).collect())
        }
    };
    timed("reading what is behind each device", || list().unwrap_or_default())
}

pub fn set_endpoint_level(id: &str, level: f32) -> Result<()> {
    unsafe { endpoint_volume(id)?.SetMasterVolumeLevelScalar(level, std::ptr::null()) }
}

pub struct Session {
    pub pid: u32,
    pub active: bool,
    pub device: String,
    volume: ISimpleAudioVolume,
}

impl Session {
    pub fn set_volume(&self, v: f32) -> Result<()> {
        unsafe { self.volume.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null()) }
    }
    pub fn volume(&self) -> f32 {
        unsafe { self.volume.GetMasterVolume().unwrap_or(1.0) }
    }
    pub fn set_mute(&self, m: bool) -> Result<()> {
        unsafe { self.volume.SetMute(m, std::ptr::null()) }
    }
}

/// What lists the sessions of each active output, or of each mic.
fn managers(capture: bool) -> Result<Vec<(String, IAudioSessionManager2)>> {
    unsafe {
        let devices = enumerator()?.EnumAudioEndpoints(if capture { eCapture } else { eRender }, DEVICE_STATE_ACTIVE)?;
        let one = |i| -> Result<_> {
            let dev = devices.Item(i)?;
            Ok((take(dev.GetId()?), dev.Activate(CLSCTX_ALL, None)?))
        };
        Ok((0..devices.GetCount()?).filter_map(|i| one(i).ok()).collect())
    }
}

/// Every app audio session on every active output, or on every active mic.
/// Listing them opens nothing.
pub fn sessions(capture: bool) -> Result<Vec<Session>> {
    let mut out = Vec::new();
    let mut failed = Ok(());
    let slot: fn(&mut Known) -> &mut Option<Vec<(String, IAudioSessionManager2)>> = if capture { |k| &mut k.managers[1] } else { |k| &mut k.managers[0] };
    let all = known(slot, || timed("asking each device for its apps", || managers(capture)).unwrap_or_else(|e| {
        failed = Err(e);
        Vec::new()
    }));
    if failed.is_err() {
        changed();
    }
    failed?;
    for (id, mgr) in all {
        let read = unsafe {
            timed("listing the apps of a device", || -> Result<()> {
                let list = mgr.GetSessionEnumerator()?;
                for s in 0..list.GetCount()? {
                    let Ok(ctl) = list.GetSession(s) else { continue };
                    let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                    let pid = ctl2.GetProcessId().unwrap_or(0);
                    let state = ctl.GetState()?;
                    if pid == 0 || state == AudioSessionStateExpired {
                        continue;
                    }
                    out.push(Session { pid, active: state == AudioSessionStateActive, device: id.clone(), volume: ctl.cast()? });
                }
                Ok(())
            })
        };
        // Gone or restarted, so asked for anew next time.
        if read.is_err() {
            changed();
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a key of its own, laid out like Windows' list.
    #[test]
    fn a_change_in_the_list_is_noticed() {
        let path = HSTRING::from(format!(r"Software\SiR Audio Test {}", std::process::id()));
        let entry = HSTRING::from(format!(r"{}\Render\{{one}}", path.to_string_lossy()));
        let inner = HSTRING::from(format!(r"{}\Properties", entry.to_string_lossy()));
        let write = |key: &HSTRING, n: u32| unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("DeviceState"), REG_DWORD.0, Some(&n as *const u32 as *const _), 4) }.ok().unwrap();
        write(&entry, 4);
        write(&inner, 0);
        let rings = std::sync::Arc::new(AtomicU32::new(0));
        let r = rings.clone();
        watch(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), move || {
            r.fetch_add(1, Relaxed);
        }).unwrap();
        let wait = |n: u32| {
            let end = Instant::now() + Duration::from_secs(5);
            while rings.load(Relaxed) < n && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            rings.load(Relaxed)
        };
        std::thread::sleep(Duration::from_millis(100));
        for i in 1..=20 {
            write(&entry, i % 2);
            assert_eq!(wait(i), i, "a change went by unnoticed");
        }
        // A name or a level isn't worth looking at everything again.
        write(&inner, 1);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(rings.load(Relaxed), 20);
        write(&HSTRING::from(format!(r"{}\Capture\{{two}}", path.to_string_lossy())), 1);
        assert!(wait(21) >= 21, "a new device went by unnoticed");
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &path) }.ok().unwrap();
    }

    /// What is behind a device is read from the list exactly as Windows tells it.
    #[test]
    fn the_list_says_the_same_as_the_sound_service() {
        init_com();
        let sorted = |mut v: Vec<(String, String)>| {
            v.sort();
            v
        };
        let told = sorted([false, true].into_iter().flat_map(hardware_ids).collect());
        assert_eq!(sorted(listed()), told);
    }

    #[test]
    fn windows_lets_us_watch_its_list() {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, LIST, None, KEY_READ | KEY_WOW64_64KEY, &mut key) }.ok().unwrap();
        // On a PC without any sound device it is empty.
        let known = written(key);
        assert!(active_ids().iter().all(|id| known.iter().any(|k| id.to_lowercase().ends_with(&k.0.to_lowercase()))));
    }

    #[test]
    fn the_mixer_can_be_switched_off_and_on() {
        // As when the mixer is switched off and on.
        for _ in 0..3 {
            std::thread::spawn(|| {
                init_com();
                remember();
                assert!(KNOWN.with_borrow(Option::is_some), "not listening");
                assert_eq!(defaults(), defaults());
            }).join().unwrap();
        }
    }
}

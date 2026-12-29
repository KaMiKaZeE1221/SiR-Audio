use crate::config::DefaultDevices;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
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

#[implement(IMMNotificationClient)]
struct Bell;

/// Tells Windows, once, where to announce changes. Windows keeps the address of
/// the bell but does not keep the bell itself, so it must never go away: up to
/// 0.6.0 it did, and the app crashed inside Windows at the next change.
fn listen() -> Result<()> {
    static LISTENING: Mutex<bool> = Mutex::new(false);
    let mut listening = LISTENING.lock().unwrap_or_else(|e| e.into_inner());
    if !*listening {
        unsafe {
            // Keeps COM up when the thread that asked first has ended.
            CoIncrementMTAUsage()?;
            let list: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let bell: IMMNotificationClient = Bell.into();
            list.RegisterEndpointNotificationCallback(&bell)?;
            std::mem::forget((list, bell));
        }
        *listening = true;
    }
    Ok(())
}

impl IMMNotificationClient_Impl for Bell_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        changed();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        changed();
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        changed();
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        changed();
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        changed();
        Ok(())
    }
}

/// What was known about devices no longer counts.
pub fn changed() {
    CHANGES.fetch_add(1, Relaxed);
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
        if k.changes != now || k.since.elapsed() > TRUST {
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
    known(|k| &mut k.active, || [eRender, eCapture].into_iter().flat_map(|f| list(f).unwrap_or_default()).collect())
}

/// For the log: a device's full name.
pub fn name(id: &str) -> String {
    super::stream::name_of(id).unwrap_or_else(|| "an unknown device".into())
}

/// Windows' default devices.
pub fn defaults() -> DefaultDevices {
    let read = |flow, role| unsafe { Some(take(enumerator().ok()?.GetDefaultAudioEndpoint(flow, role).ok()?.GetId().ok()?)) };
    known(|k| &mut k.defaults, || [read(eRender, eConsole), read(eRender, eCommunications), read(eCapture, eConsole), read(eCapture, eCommunications)])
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
    unsafe {
        let mut value = enumerator()?.GetDevice(&HSTRING::from(id))?.OpenPropertyStore(STGM_READ)?.GetValue(&MAIN_NAME)?;
        let text = PropVariantToStringAlloc(&value).map(|p| take(p));
        let _ = PropVariantClear(&mut value);
        text
    }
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
    list().unwrap_or_default()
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
    let all = known(slot, || managers(capture).unwrap_or_else(|e| {
        failed = Err(e);
        Vec::new()
    }));
    if failed.is_err() {
        changed();
    }
    failed?;
    for (id, mgr) in all {
        let read = unsafe {
            (|| -> Result<()> {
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
            })()
        };
        // Gone or restarted, so asked for anew next time.
        if read.is_err() {
            changed();
        }
    }
    Ok(out)
}

#[cfg(test)]
static BELLS_GONE: AtomicU32 = AtomicU32::new(0);

#[cfg(test)]
impl Drop for Bell {
    fn drop(&mut self) {
        BELLS_GONE.fetch_add(1, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The crash of 0.6.0: Windows still had the address of a bell that was gone.
    #[test]
    fn what_windows_calls_is_never_freed() {
        // As when the mixer is switched off and on.
        for _ in 0..3 {
            std::thread::spawn(|| {
                init_com();
                remember();
                assert!(KNOWN.with_borrow(Option::is_some), "not listening");
                assert_eq!(defaults(), defaults());
            }).join().unwrap();
        }
        assert_eq!(BELLS_GONE.load(Relaxed), 0);
    }
}

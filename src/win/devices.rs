use crate::config::DefaultDevices;
use windows::core::{Interface, Result, HSTRING, PWSTR};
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
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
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
    [eRender, eCapture].into_iter().flat_map(|f| list(f).unwrap_or_default()).collect()
}

/// For the log: a device's full name.
pub fn name(id: &str) -> String {
    super::stream::name_of(id).unwrap_or_else(|| "an unknown device".into())
}

/// Windows' default devices.
pub fn defaults() -> DefaultDevices {
    let read = |flow, role| unsafe { Some(take(enumerator().ok()?.GetDefaultAudioEndpoint(flow, role).ok()?.GetId().ok()?)) };
    [read(eRender, eConsole), read(eRender, eCommunications), read(eCapture, eConsole), read(eCapture, eCommunications)]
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
    pub display_name: String,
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

/// Every app audio session on every active output, or on every active mic.
/// Listing them opens nothing.
pub fn sessions(capture: bool) -> Result<Vec<Session>> {
    let mut out = Vec::new();
    unsafe {
        let devices = enumerator()?.EnumAudioEndpoints(if capture { eCapture } else { eRender }, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let _ = (|| -> Result<()> {
                let dev = devices.Item(i)?;
                let id = take(dev.GetId()?);
                let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
                let list = mgr.GetSessionEnumerator()?;
                for s in 0..list.GetCount()? {
                    let Ok(ctl) = list.GetSession(s) else { continue };
                    let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                    let pid = ctl2.GetProcessId().unwrap_or(0);
                    let state = ctl.GetState()?;
                    if pid == 0 || state == AudioSessionStateExpired {
                        continue;
                    }
                    out.push(Session {
                        pid,
                        active: state == AudioSessionStateActive,
                        device: id.clone(),
                        display_name: ctl.GetDisplayName().map(|p| take(p)).unwrap_or_default(),
                        volume: ctl.cast()?,
                    });
                }
                Ok(())
            })();
        }
    }
    Ok(out)
}

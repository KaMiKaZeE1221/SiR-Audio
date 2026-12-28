use windows::core::{Interface, Result, HSTRING, PWSTR};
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

/// Loudspeakers, as opposed to headphones or a headset. Windows only knows what
/// the socket is meant for, so this can be wrong.
pub fn is_speakers(id: &str) -> bool {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt32};
    const FORM_FACTOR: PROPERTYKEY =
        PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
    let read = || -> Result<u32> {
        unsafe {
            let store = enumerator()?.GetDevice(&HSTRING::from(id))?.OpenPropertyStore(STGM_READ)?;
            let mut value = store.GetValue(&FORM_FACTOR)?;
            let kind = PropVariantToUInt32(&value);
            let _ = PropVariantClear(&mut value);
            kind
        }
    };
    read().is_ok_and(|kind| kind == Speakers.0 as u32)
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

/// Every app audio session on every active output.
pub fn sessions() -> Result<Vec<Session>> {
    let mut out = Vec::new();
    unsafe {
        let devices = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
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

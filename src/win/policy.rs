//! Per-app output selection: the same (undocumented) interface behind the
//! "App volume and device preferences" page in Windows Settings.
//!
//! Windows remembers the choice per exe after the app closes. It can only be
//! changed while the app runs: a process that has exited is refused, and the
//! audio service ignores edits to its registry records until it restarts.
use std::ffi::c_void;
use crate::config::AppChoice;
use windows::core::{GUID, HRESULT, HSTRING, PCWSTR};

#[link(name = "combase.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn RoGetActivationFactory(class: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT;
}

/// IInspectable has 6 slots, followed by 19 methods we never call.
#[repr(C)]
struct Vtbl {
    query: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    skipped: [usize; 22],
    set: unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut c_void) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut *mut c_void) -> HRESULT,
}

const IID_21H2: GUID = GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324);
const IID_DOWNLEVEL: GUID = GUID::from_u128(0x2a59116d_6c4f_45e0_a74f_707e3fef9258);
const PREFIX: &str = r"\\?\SWD#MMDEVAPI#";
const RENDER_SUFFIX: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";
const RENDER: i32 = 0;
const CONSOLE: i32 = 0;
const MULTIMEDIA: i32 = 1;
const COMMUNICATIONS: i32 = 2;
const ROLES: [i32; 3] = [CONSOLE, MULTIMEDIA, COMMUNICATIONS];

pub struct AppRouting {
    raw: *mut c_void,
    pub variant: &'static str,
}

impl Drop for AppRouting {
    fn drop(&mut self) {
        unsafe { (self.vtbl().release)(self.raw) };
    }
}

fn hstring_ptr(h: &HSTRING) -> *mut c_void {
    // HSTRING is a transparent handle; the empty string is a null handle.
    unsafe { std::mem::transmute_copy(h) }
}

impl AppRouting {
    pub fn new() -> Result<Self, HRESULT> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        let mut last = HRESULT(0);
        for (iid, variant) in [(IID_21H2, "21H2+"), (IID_DOWNLEVEL, "downlevel")] {
            let mut raw = std::ptr::null_mut();
            last = unsafe { RoGetActivationFactory(hstring_ptr(&class), &iid, &mut raw) };
            if last.is_ok() && !raw.is_null() {
                return Ok(Self { raw, variant });
            }
        }
        Err(last)
    }

    fn vtbl(&self) -> &Vtbl {
        unsafe { &**(self.raw as *mut *mut Vtbl) }
    }

    /// Send a process to `device_id`, or back to the Windows default with `None`.
    /// Windows answers E_INVALIDARG until the process has opened an audio session.
    pub fn set(&self, pid: u32, device_id: Option<&str>) -> HRESULT {
        self.set_roles(pid, [device_id; 3])
    }

    fn set_roles(&self, pid: u32, devices: [Option<&str>; 3]) -> HRESULT {
        let mut result = HRESULT(0);
        for (role, device) in ROLES.into_iter().zip(devices) {
            let id = device.map_or(HSTRING::new(), |d| HSTRING::from(format!("{PREFIX}{d}{RENDER_SUFFIX}")));
            let hr = super::devices::timed("moving an app", || unsafe { (self.vtbl().set)(self.raw, pid, RENDER, role, hstring_ptr(&id)) });
            // Voice apps ask for this role; older Windows versions may refuse it.
            if hr.is_err() && role != COMMUNICATIONS {
                result = hr;
            }
        }
        result
    }

    /// What is chosen for a process now, to hand to `restore` later.
    pub fn choice(&self, pid: u32) -> Result<AppChoice, HRESULT> {
        Ok([self.get(pid, CONSOLE)?, self.get(pid, MULTIMEDIA)?, self.get(pid, COMMUNICATIONS).unwrap_or(None)])
    }

    /// Put back an earlier choice, or the Windows default if that output is gone.
    /// False if Windows refuses, which it does for a process without sound.
    pub fn restore(&self, pid: u32, choice: &AppChoice) -> bool {
        self.set_roles(pid, choice.each_ref().map(|d| d.as_deref())).is_ok() || self.set(pid, None).is_ok()
    }

    /// The endpoint id chosen for a process, if any.
    fn get(&self, pid: u32, role: i32) -> Result<Option<String>, HRESULT> {
        let mut out = HSTRING::new();
        let hr = super::devices::timed("asking where an app plays", || unsafe {
            (self.vtbl().get)(self.raw, pid, RENDER, role, &mut out as *mut _ as *mut *mut c_void)
        });
        if hr.is_err() {
            return Err(hr);
        }
        let s = out.to_string_lossy();
        let s = s.strip_prefix(PREFIX).unwrap_or(&s);
        let s = s.strip_suffix(RENDER_SUFFIX).unwrap_or(s);
        Ok((!s.is_empty()).then(|| s.to_string()))
    }
}

/// Make an output the Windows default for every kind of sound.
pub fn set_default_output(id: &str) -> windows::core::Result<()> {
    set_default(id, &ROLES)
}

/// Make a device the Windows default again, only for calls or only for the rest.
pub fn restore_default(id: &str, calls: bool) -> windows::core::Result<()> {
    set_default(id, if calls { &[COMMUNICATIONS] } else { &[CONSOLE, MULTIMEDIA] })
}

/// The interface behind Windows' own Sound window, and its list of methods.
unsafe fn policy_config() -> windows::core::Result<(windows::core::IUnknown, *const usize)> {
    use windows::core::{IUnknown, Interface};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    const CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    super::devices::init_com();
    let unknown: IUnknown = CoCreateInstance(&CLIENT, None, CLSCTX_ALL)?;
    let mut raw = std::ptr::null_mut();
    unknown.query(&POLICY_CONFIG, &mut raw).ok()?;
    let config = IUnknown::from_raw(raw);
    let slots = *(config.as_raw() as *const *const usize);
    Ok((config, slots))
}

/// A text value the way Windows' property functions take it.
#[repr(C)]
struct TextValue {
    kind: u16,
    unused: [u16; 3],
    text: *const u16,
    more: usize,
}

/// The quality Windows uses for a device: bits and rate.
pub fn device_format(id: &str) -> Option<crate::format::Format> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE};
    const GET_FORMAT_SLOT: usize = 4;
    let id = HSTRING::from(id);
    unsafe {
        let (config, slots) = policy_config().ok()?;
        let get: unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *mut *mut WAVEFORMATEX) -> HRESULT = std::mem::transmute(*slots.add(GET_FORMAT_SLOT));
        let mut found: *mut WAVEFORMATEX = std::ptr::null_mut();
        super::devices::timed("reading a quality", || get(config.as_raw(), PCWSTR(id.as_ptr()), 0, &mut found)).ok().ok()?;
        if found.is_null() {
            return None;
        }
        let w = std::ptr::read_unaligned(found);
        let bits = if w.wFormatTag == EXTENSIBLE && w.cbSize >= 22 { std::ptr::read_unaligned(found as *const WAVEFORMATEXTENSIBLE).Samples.wValidBitsPerSample } else { w.wBitsPerSample };
        windows::Win32::System::Com::CoTaskMemFree(Some(found as *const c_void));
        Some(crate::format::Format { bits: bits as u8, rate: w.nSamplesPerSec })
    }
}

const EXTENSIBLE: u16 = 0xFFFE;

/// Sets it, as the Advanced tab in the Sound window does. Only for our own
/// devices, when Windows held on to a quality that they no longer have.
pub fn set_device_format(id: &str, format: crate::format::Format) -> windows::core::Result<()> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
    const SET_FORMAT_SLOT: usize = 6;
    const PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    let wave = |container: u16, valid: u16, kind: GUID| WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: EXTENSIBLE,
            nChannels: 2,
            nSamplesPerSec: format.rate,
            nAvgBytesPerSec: format.rate * 2 * container as u32 / 8,
            nBlockAlign: 2 * container / 8,
            wBitsPerSample: container,
            cbSize: 22,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: valid },
        dwChannelMask: 3,
        SubFormat: kind,
    };
    let (device, mix) = (wave(if format.bits == 16 { 16 } else { 32 }, format.bits as u16, PCM), wave(32, 32, FLOAT));
    let id = HSTRING::from(id);
    unsafe {
        let (config, slots) = policy_config()?;
        let set: unsafe extern "system" fn(*mut c_void, PCWSTR, *const WAVEFORMATEXTENSIBLE, *const WAVEFORMATEXTENSIBLE) -> HRESULT = std::mem::transmute(*slots.add(SET_FORMAT_SLOT));
        super::devices::timed("setting a quality", || set(config.as_raw(), PCWSTR(id.as_ptr()), &device, &mix)).ok()
    }
}

/// Renames a device, as its Properties page in the Sound window does. Only for
/// our own devices.
pub fn set_name(id: &str, name: &str) -> windows::core::Result<()> {
    use windows::core::Interface;
    use windows::Win32::Foundation::PROPERTYKEY;
    const SET_PROPERTY_SLOT: usize = 12;
    const LPWSTR: u16 = 31;
    let (id, name) = (HSTRING::from(id), HSTRING::from(name));
    unsafe {
        let (config, slots) = policy_config()?;
        let set: unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *const PROPERTYKEY, *const TextValue) -> HRESULT = std::mem::transmute(*slots.add(SET_PROPERTY_SLOT));
        let value = TextValue { kind: LPWSTR, unused: [0; 3], text: name.as_ptr(), more: 0 };
        super::devices::timed("setting a name", || set(config.as_raw(), PCWSTR(id.as_ptr()), 0, &super::devices::MAIN_NAME, &value)).ok()
    }
}

fn set_default(id: &str, roles: &[i32]) -> windows::core::Result<()> {
    use windows::core::Interface;
    const SET_DEFAULT_SLOT: usize = 13;
    let id = HSTRING::from(id);
    unsafe {
        let (config, slots) = policy_config()?;
        let set: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT = std::mem::transmute(*slots.add(SET_DEFAULT_SLOT));
        for role in roles {
            super::devices::timed("setting a default", || set(config.as_raw(), PCWSTR(id.as_ptr()), *role)).ok()?;
        }
    }
    super::devices::changed();
    Ok(())
}

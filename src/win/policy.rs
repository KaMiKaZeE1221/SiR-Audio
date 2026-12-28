//! Per-app output selection: the same (undocumented) interface behind the
//! "App volume and device preferences" page in Windows Settings.
use std::ffi::c_void;
use windows::core::{GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Registry::*;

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
        let id = match device_id {
            Some(d) => HSTRING::from(format!("{PREFIX}{d}{RENDER_SUFFIX}")),
            None => HSTRING::new(),
        };
        let mut result = HRESULT(0);
        for role in [MULTIMEDIA, CONSOLE] {
            let hr = unsafe { (self.vtbl().set)(self.raw, pid, RENDER, role, hstring_ptr(&id)) };
            if hr.is_err() {
                result = hr;
            }
        }
        // Voice apps ask for this role; older Windows versions may refuse it.
        let _ = unsafe { (self.vtbl().set)(self.raw, pid, RENDER, COMMUNICATIONS, hstring_ptr(&id)) };
        result
    }

    /// The endpoint id chosen for a process, if any.
    pub fn get(&self, pid: u32) -> Result<Option<String>, HRESULT> {
        let mut out = HSTRING::new();
        let hr = unsafe {
            (self.vtbl().get)(self.raw, pid, RENDER, MULTIMEDIA, &mut out as *mut _ as *mut *mut c_void)
        };
        if hr.is_err() {
            return Err(hr);
        }
        let s = out.to_string_lossy();
        let s = s.strip_prefix(PREFIX).unwrap_or(&s);
        let s = s.strip_suffix(RENDER_SUFFIX).unwrap_or(s);
        Ok((!s.is_empty()).then(|| s.to_string()))
    }
}

/// Windows remembers each app's choice here, by exe path, after the app closes.
const STORE: &str = r"Software\Microsoft\Multimedia\Audio\DefaultEndpoint";

/// `C:\Games\a.exe` and `\Device\HarddiskVolume3\Games\a.exe` both become `games\a.exe`.
fn without_volume(path: &str) -> String {
    let p = path.to_lowercase();
    let rest = match p.strip_prefix(r"\device\harddiskvolume") {
        Some(r) => r.trim_start_matches(|c: char| c.is_ascii_digit()),
        None => p.get(2..).filter(|_| p.as_bytes().get(1) == Some(&b':')).unwrap_or(&p),
    };
    rest.trim_start_matches('\\').to_string()
}

unsafe fn read_string(key: HKEY, name: &HSTRING) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let mut len = buf.len() as u32;
    let ok = RegQueryValueExW(key, name, None, None, Some(buf.as_mut_ptr()), Some(&mut len));
    ok.is_ok().then(|| {
        let wide: Vec<u16> = buf[..len as usize].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        String::from_utf16_lossy(&wide).trim_end_matches('\0').to_string()
    })
}

/// Remove the remembered choice for these apps, but only where it points at
/// `device_id`. Works for apps that are closed. Returns how many were removed.
pub fn forget(exe_paths: &[String], device_id: &str) -> usize {
    let wanted: Vec<String> = exe_paths.iter().map(|p| without_volume(p)).collect();
    let device = device_id.to_lowercase();
    let mut removed = 0;
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(STORE), None, KEY_READ | KEY_WRITE, &mut root).is_err() {
            return 0;
        }
        let mut names = Vec::new();
        loop {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let index = names.len() as u32;
            if RegEnumKeyExW(root, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            names.push(HSTRING::from_wide(&buf[..len as usize]));
        }
        for name in names {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, &name, None, KEY_READ, &mut key).is_err() {
                continue;
            }
            let app = read_string(key, &HSTRING::new()).map(|p| without_volume(&p));
            let ours = app.is_some_and(|a| wanted.contains(&a))
                && ["000_000", "001_000"].iter().any(|v| {
                    read_string(key, &HSTRING::from(*v)).is_some_and(|t| t.to_lowercase().contains(&device))
                });
            let _ = RegCloseKey(key);
            if ours && RegDeleteTreeW(root, PCWSTR(name.as_ptr())).is_ok() {
                removed += 1;
            }
        }
        let _ = RegCloseKey(root);
    }
    removed
}

/// Make an output the Windows default for every kind of sound.
pub fn set_default_output(id: &str) -> windows::core::Result<()> {
    use windows::core::{IUnknown, Interface};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    const CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    const SET_DEFAULT_SLOT: usize = 13;
    super::devices::init_com();
    let id = HSTRING::from(id);
    unsafe {
        let unknown: IUnknown = CoCreateInstance(&CLIENT, None, CLSCTX_ALL)?;
        let mut raw = std::ptr::null_mut();
        unknown.query(&POLICY_CONFIG, &mut raw).ok()?;
        let config = IUnknown::from_raw(raw);
        let slots = *(config.as_raw() as *const *const usize);
        let set: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT = std::mem::transmute(*slots.add(SET_DEFAULT_SLOT));
        for role in [CONSOLE, MULTIMEDIA, COMMUNICATIONS] {
            set(config.as_raw(), PCWSTR(id.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

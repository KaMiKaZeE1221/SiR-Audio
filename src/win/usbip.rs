//! The installed usbip-win2 driver: finding it, plugging our cards in and out,
//! and installing it.
use crate::cards::{parse_ports, version_is_enough, Driver, Key, Plugged};
use crate::config::DriverState;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};

/// SHA-256 of USBip-0.9.8.1-x64.exe, the one installer we will run.
const INSTALLER: &str = "38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a";

/// Runs the driver's own tool, without a console window flashing up.
fn run(exe: &Path, args: &[&str]) -> Result<String, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("The sound device driver didn't start: {e}"))?;
    let start = Instant::now();
    // Prints a few lines at most, so its pipes can't fill up.
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The sound device driver didn't answer.".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into());
    }
    let why = [out.stderr, out.stdout].map(|t| String::from_utf8_lossy(&t).trim().to_string());
    Err(why.into_iter().find(|t| !t.is_empty()).unwrap_or_else(|| format!("The driver answered {}.", out.status)))
}

/// Only where its installer puts it: a folder that needs admin rights to change.
fn tool() -> Option<PathBuf> {
    let base = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
    Some(PathBuf::from(base).join("USBip").join("usbip.exe")).filter(|p| p.is_file())
}

/// Changes when the driver is installed, updated or removed.
pub fn stamp() -> Option<std::time::SystemTime> {
    tool()?.metadata().ok()?.modified().ok()
}

pub fn state() -> DriverState {
    let Some(exe) = tool() else { return DriverState::Missing };
    match run(&exe, &["--version"]) {
        Ok(v) if version_is_enough(&v) => DriverState::Ready,
        Ok(v) => DriverState::Old(v.trim().into()),
        Err(_) => DriverState::Missing,
    }
}

pub struct Usbip(PathBuf);

impl Usbip {
    pub fn find() -> Option<Self> {
        tool().map(Self)
    }
}

impl Driver for Usbip {
    fn attach(&self, tcp: u16, bus: &str) -> Result<u32, String> {
        let tcp = tcp.to_string();
        let args = ["--tcp-port", &tcp, "attach", "--remote", "127.0.0.1", "--bus-id", bus, "--once", "--terse", "--receive-mode", "low-latency"];
        let out = run(&self.0, &args)?;
        out.trim().parse().map_err(|_| format!("The driver gave an unexpected answer: {}", out.trim()))
    }

    /// Always one port, never everything: other programs use this driver too.
    fn detach(&self, port: u32) -> Result<(), String> {
        run(&self.0, &["detach", "--port", &port.to_string()]).map(drop)
    }

    fn attached(&self) -> Result<Vec<Plugged>, String> {
        run(&self.0, &["port"]).map(|t| parse_ports(&t))
    }
}

/// Which of our cards a device belongs to, if any, from its Windows device id
/// or one of the devices it hangs off.
pub fn card_of(device: &str) -> Option<Key> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    unsafe {
        let mut node = 0;
        if CM_Locate_DevNodeW(&mut node, &HSTRING::from(device), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        for _ in 0..4 {
            let mut id = [0u16; 256];
            if CM_Get_Device_IDW(node, &mut id, 0) == CR_SUCCESS {
                let len = id.iter().position(|c| *c == 0).unwrap_or(id.len());
                if let Some(key) = Key::from_device_id(&String::from_utf16_lossy(&id[..len])) {
                    return Some(key);
                }
            }
            let mut parent = 0;
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
                break;
            }
            node = parent;
        }
    }
    None
}

fn sha256(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut sum = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut sum) }.is_ok().then(|| sum.iter().map(|b| format!("{b:02x}")).collect())
}

/// Opens the driver's installer, checks it is the reviewed one, and keeps it
/// from being swapped for another until the result is dropped.
fn checked(path: &Path) -> Result<std::fs::File, String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let mut f = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| e.to_string())?;
    match sha256(&data) {
        Some(sum) if sum == INSTALLER => Ok(f),
        _ => Err("not the expected file".into()),
    }
}

/// What `--install-driver` tells our own installer.
pub const DONE: i32 = 0;
pub const NEEDS_RESTART: i32 = 3010;
pub const DECLINED: i32 = 1223;
pub const WRONG_FILE: i32 = 2;
pub const FAILED: i32 = 1;

/// Installs the driver unless a good one is there. Windows asks for permission;
/// nothing restarts by itself.
pub fn install(path: &Path) -> i32 {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    if state() == DriverState::Ready {
        return DONE;
    }
    let Ok(_held) = checked(path) else { return WRONG_FILE };
    let file = HSTRING::from(path);
    let args = windows::core::w!("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RESTARTEXITCODE=3010 /SP- /COMPONENTS=main,client");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: args,
        nShow: 0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            return if GetLastError() == ERROR_CANCELLED { DECLINED } else { FAILED };
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0;
        let ok = GetExitCodeProcess(info.hProcess, &mut code).is_ok();
        let _ = CloseHandle(info.hProcess);
        match code as i32 {
            _ if !ok => FAILED,
            // The driver asks for a restart every time, needed or not.
            DONE | NEEDS_RESTART if state() == DriverState::Ready => code as i32,
            _ => FAILED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_like_everyone_else() {
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").unwrap(), want);
    }

    #[test]
    fn only_the_reviewed_installer_is_accepted() {
        let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("driver").join("USBip-0.9.8.1-x64.exe");
        if real.exists() {
            let held = checked(&real).unwrap();
            assert!(std::fs::OpenOptions::new().write(true).open(&real).is_err(), "could be swapped after the check");
            drop(held);
        }
        assert!(checked(&std::env::current_exe().unwrap()).is_err());
    }

    #[test]
    fn ordinary_devices_are_not_ours() {
        assert_eq!(card_of(r"HTREE\ROOT\0"), None);
        assert_eq!(card_of("nonsense"), None);
        crate::win::devices::init_com();
        for capture in [false, true] {
            for (id, device) in crate::win::devices::hardware_ids(capture) {
                assert!(device.contains('\\'), "{id}: no device id, got {device:?}");
                // Ours are there while SiR Audio runs on this PC.
                let device_id = device.to_uppercase();
                let marked = device_id.contains("VID_1209&PID_000A") || device_id.contains("VID_16C0&PID_27E0");
                assert_eq!(card_of(&device).is_some(), marked, "{device}");
            }
        }
    }

    #[test]
    fn a_command_that_fails_says_why() {
        let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        assert_eq!(run(&cmd, &["/c", "echo 7"]).unwrap().trim(), "7");
        assert_eq!(run(&cmd, &["/c", "echo no free port 1>&2 & exit 3"]).unwrap_err(), "no free port");
    }
}

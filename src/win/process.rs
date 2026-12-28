use std::collections::HashMap;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

/// An open handle keeps the process id valid, even after the process exits.
pub struct ProcessRef {
    handle: HANDLE,
    pub pid: u32,
}
unsafe impl Send for ProcessRef {}

impl Drop for ProcessRef {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

impl ProcessRef {
    pub fn open(pid: u32) -> Option<Self> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let handle = unsafe { OpenProcess(access, false, pid) }.ok()?;
        Some(Self { handle, pid })
    }

    pub fn path(&self) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(self.handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
        }
        .ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }

    pub fn created(&self) -> u64 {
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        if unsafe { GetProcessTimes(self.handle, a, b, c, d) }.is_err() {
            return 0;
        }
        (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64
    }

    pub fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) }.0 == 0x102
    }
}

fn each_process(mut f: impl FnMut(&PROCESSENTRY32W)) {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            f(&e);
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
}

/// child pid -> parent pid
pub fn parents() -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    each_process(|e| {
        map.insert(e.th32ProcessID, e.th32ParentProcessID);
    });
    map
}

pub fn is_running(exe: &str) -> bool {
    let mut found = false;
    each_process(|e| {
        let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
        found |= String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case(exe);
    });
    found
}

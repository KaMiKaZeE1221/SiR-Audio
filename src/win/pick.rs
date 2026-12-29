//! Windows' own window for choosing files. Never on the thread that draws, so
//! that everything goes on behind it.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::*};
use windows::core::{Result, HSTRING, PCWSTR};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

/// One at a time.
static OPEN: AtomicBool = AtomicBool::new(false);

pub struct Kind {
    pub name: &'static str,
    /// Such as "*.mp3;*.ogg".
    pub files: &'static str,
}

/// Lets the user choose files to open, and hands them over unless there are none.
pub fn open(title: &'static str, kind: Kind, many: bool, then: impl FnOnce(Vec<PathBuf>) + Send + 'static) {
    on_its_own(move || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let (name, files) = (HSTRING::from(kind.name), HSTRING::from(kind.files));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(files.as_ptr()) }])?;
        d.SetTitle(&HSTRING::from(title))?;
        let more = if many { FOS_ALLOWMULTISELECT } else { Default::default() };
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR | more)?;
        d.Show(super::system::window())?;
        let list = d.GetResults()?;
        let paths: Vec<_> = (0..list.GetCount()?).filter_map(|i| path(&list.GetItemAt(i).ok()?)).collect();
        if !paths.is_empty() {
            then(paths);
        }
        Ok(())
    });
}

/// Lets the user choose where to save something. Windows asks before anything is
/// overwritten.
pub fn save(title: &'static str, kind: Kind, name: String, ending: &'static str, then: impl FnOnce(PathBuf) + Send + 'static) {
    on_its_own(move || unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let (label, files) = (HSTRING::from(kind.name), HSTRING::from(kind.files));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(label.as_ptr()), pszSpec: PCWSTR(files.as_ptr()) }])?;
        d.SetTitle(&HSTRING::from(title))?;
        d.SetDefaultExtension(&HSTRING::from(ending))?;
        let name: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
        d.SetFileName(&HSTRING::from(name))?;
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_NOCHANGEDIR)?;
        d.Show(super::system::window())?;
        if let Some(p) = path(&d.GetResult()?) {
            then(p);
        }
        Ok(())
    });
}

fn path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn on_its_own(f: impl FnOnce() -> Result<()> + Send + 'static) {
    if OPEN.swap(true, AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok() {
                // Cancelling is an error too, and not worth a word.
                let _ = f();
                CoUninitialize();
            }
        }
        OPEN.store(false, Release);
        super::system::repaint();
    });
}

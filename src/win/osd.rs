//! The small volume display that appears for a moment when a shortcut is used.
//!
//! It must never take the focus away from a game: it can't be activated, lets
//! clicks through and is only ever shown without activation.
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

const SHOWN: Duration = Duration::from_millis(1300);
const SIZE: (i32, i32) = (320, 64);

#[derive(Clone, Default)]
pub struct Reading {
    pub icon: &'static str,
    pub name: String,
    pub value: String,
    /// 0 to 1.
    pub level: f32,
    /// Fill from the middle instead of from the left.
    pub centred: bool,
    pub color: [u8; 3],
    pub dimmed: bool,
    pub shades: Shades,
}

/// From the chosen theme.
#[derive(Clone, Copy)]
pub struct Shades {
    pub back: [u8; 3],
    pub text: [u8; 3],
    pub faint: [u8; 3],
    pub track: [u8; 3],
    pub font: &'static str,
}

impl Default for Shades {
    fn default() -> Self {
        Self { back: [21, 24, 30], text: [233, 236, 241], faint: [110, 119, 134], track: [48, 54, 66], font: "Phosphor-Fill" }
    }
}

thread_local! {
    static NOW: RefCell<(Reading, f32)> = RefCell::default();
}

pub struct Osd {
    window: HWND,
    until: Option<Instant>,
}

impl Osd {
    /// Has to live on the thread that calls this, which must handle messages.
    pub fn new() -> Option<Self> {
        unsafe {
            for font in [
                &include_bytes!("../../assets/Barlow-Medium.ttf")[..],
                &include_bytes!("../../assets/Barlow-SemiBold.ttf")[..],
                egui_phosphor::Variant::Fill.font_bytes(),
                egui_phosphor::Variant::Bold.font_bytes(),
                egui_phosphor::Variant::Light.font_bytes(),
            ] {
                let mut added = 0;
                AddFontMemResourceEx(font.as_ptr() as *const _, font.len() as u32, None, &mut added);
            }
            let instance = GetModuleHandleW(None).ok()?;
            let class = w!("SiRAudioVolume");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
            let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = CreateWindowExW(style, class, w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(instance.into()), None).ok()?;
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 242, LWA_ALPHA);
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const _, 4);
            Some(Self { window, until: None })
        }
    }

    /// Shows a reading, unless SiR Audio's own window is in front anyway.
    pub fn show(&mut self, reading: Reading) {
        unsafe {
            let front = GetForegroundWindow();
            let mut owner = 0;
            GetWindowThreadProcessId(front, Some(&mut owner));
            if owner == GetCurrentProcessId() {
                return;
            }
            let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            let (mut dpi, mut same) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            let zoom = dpi as f32 / 96.0;
            let size = |v: i32| (v as f32 * zoom) as i32;
            let r = info.rcMonitor;
            let x = (r.left + r.right - size(SIZE.0)) / 2;
            let y = r.bottom - (r.bottom - r.top) / 9 - size(SIZE.1);
            self.place(reading, zoom, x, y);
        }
    }

    unsafe fn place(&mut self, reading: Reading, zoom: f32, x: i32, y: i32) {
        NOW.with(|n| *n.borrow_mut() = (reading, zoom));
        let size = |v: i32| (v as f32 * zoom) as i32;
        let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), x, y, size(SIZE.0), size(SIZE.1), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(self.window), None, false);
        self.until = Some(Instant::now() + SHOWN);
    }

    /// Call now and then; hides the display once its time is up.
    pub fn tick(&mut self) {
        if self.until.take_if(|t| *t <= Instant::now()).is_some() {
            unsafe {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
    }
}

impl Drop for Osd {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(window, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(window, &mut r);
            // Drawn aside first, so that holding a key doesn't flicker.
            let side = CreateCompatibleDC(Some(dc));
            let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
            let before = SelectObject(side, bitmap.into());
            NOW.with(|n| {
                let n = n.borrow();
                paint(side, r, &n.0, n.1);
            });
            let _ = BitBlt(dc, 0, 0, r.right, r.bottom, Some(side), 0, 0, SRCCOPY);
            SelectObject(side, before);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(side);
            let _ = EndPaint(window, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(window, message, w, l),
    }
}

fn rgb(c: [u8; 3]) -> COLORREF {
    COLORREF(c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16)
}

unsafe fn fill(dc: HDC, r: RECT, color: [u8; 3]) {
    let brush = CreateSolidBrush(rgb(color));
    FillRect(dc, &r, brush);
    let _ = DeleteObject(brush.into());
}

unsafe fn write(dc: HDC, mut r: RECT, text: &str, font: PCWSTR, size: f32, color: [u8; 3], how: DRAW_TEXT_FORMAT) {
    // An empty slice has no valid address to hand over.
    if text.is_empty() {
        return;
    }
    let font = CreateFontW(
        -size as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, font,
    );
    let before = SelectObject(dc, font.into());
    SetTextColor(dc, rgb(color));
    let mut text = HSTRING::from(text).to_vec();
    DrawTextW(dc, &mut text, &mut r, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(dc, before);
    let _ = DeleteObject(font.into());
}

unsafe fn paint(dc: HDC, r: RECT, now: &Reading, zoom: f32) {
    let s = |v: f32| (v * zoom).round() as i32;
    let color = if now.dimmed { now.shades.faint } else { now.color };
    SetBkMode(dc, TRANSPARENT);
    fill(dc, r, now.shades.back);
    let ink = now.shades.text;
    let icon = RECT { left: s(14.0), top: 0, right: s(48.0), bottom: r.bottom };
    write(dc, icon, now.icon, PCWSTR(HSTRING::from(now.shades.font).as_ptr()), 26.0 * zoom, color, DT_CENTER);
    let top = RECT { left: s(60.0), top: s(10.0), right: r.right - s(18.0), bottom: s(36.0) };
    write(dc, RECT { left: top.right - s(76.0), ..top }, &now.value, w!("Barlow SemiBold"), 17.0 * zoom, ink, DT_RIGHT);
    write(dc, RECT { right: top.right - s(80.0), ..top }, &now.name, w!("Barlow SemiBold"), 17.0 * zoom, ink, DT_LEFT);
    let track = RECT { left: top.left, top: s(43.0), right: top.right, bottom: s(48.0) };
    fill(dc, track, now.shades.track);
    let at = track.left + ((track.right - track.left) as f32 * now.level.clamp(0.0, 1.0)) as i32;
    let from = if now.centred { (track.left + track.right) / 2 } else { track.left };
    fill(dc, RECT { left: at.min(from), right: at.max(from).max(at.min(from) + s(2.0)), ..track }, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

    /// Off the edge of the screen, so nobody sees it.
    #[test]
    fn showing_it_leaves_the_focus_alone() {
        unsafe {
            let mut osd = Osd::new().unwrap();
            for i in 0..5 {
                osd.place(Reading { name: "Game".into(), level: i as f32 / 5.0, ..Default::default() }, 1.0, -20_000, -20_000);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                assert!(IsWindowVisible(osd.window).as_bool());
                assert_ne!(GetForegroundWindow(), osd.window);
                assert_ne!(GetActiveWindow(), osd.window);
            }
            osd.until = Some(Instant::now());
            osd.tick();
            assert!(!IsWindowVisible(osd.window).as_bool());
        }
    }

    /// Run by hand with SIR_OSD_BMP=path to look at it.
    #[test]
    fn it_draws_something() {
        unsafe {
            let _osd = Osd::new().unwrap();
            let zoom = 2.0;
            let (wide, high) = ((SIZE.0 * 2), (SIZE.1 * 2));
            let header = BITMAPINFOHEADER { biSize: 40, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            SelectObject(dc, bitmap.into());
            let r = RECT { left: 0, top: 0, right: wide, bottom: high };
            let reading = Reading {
                icon: egui_phosphor::regular::GAME_CONTROLLER,
                name: "Game".into(),
                value: "65%".into(),
                level: 0.65,
                color: [255, 138, 76],
                ..Default::default()
            };
            paint(dc, r, &reading, zoom);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits as *const u8, (wide * high * 4) as usize);
            assert!(pixels.chunks(4).any(|p| p[..3] == [76, 138, 255]));
            if let Some(path) = std::env::var_os("SIR_OSD_BMP") {
                let mut file = b"BM".to_vec();
                file.extend((54 + pixels.len() as u32).to_le_bytes());
                file.extend([0; 4]);
                file.extend(54u32.to_le_bytes());
                file.extend(std::slice::from_raw_parts(&header as *const _ as *const u8, 40));
                file.extend(pixels);
                std::fs::write(path, file).unwrap();
            }
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap.into());
        }
    }
}

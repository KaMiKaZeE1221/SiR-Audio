//! The small volume display that appears for a moment when a shortcut is used.
//!
//! It must never take the focus away from a game: it can't be activated, lets
//! clicks through and is only ever shown without activation. While the user is
//! choosing its place it can be dragged, still without being activated.
use crate::config::{Spot, State, VolumePopup};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: (i32, i32) = (320, 64);
/// From the edges of the screen.
const EDGE: i32 = 24;
/// So a forgotten one doesn't stay in the way for good.
const PLACING: Duration = Duration::from_secs(60);

/// Asked for by the settings page, done by the thread the display lives on.
static ASKED: AtomicU8 = AtomicU8::new(0);
/// It can be dragged right now.
static LOOSE: AtomicBool = AtomicBool::new(false);
/// Screens were added, removed or changed.
static MOVED: AtomicBool = AtomicBool::new(false);

/// Shows an example, also over SiR Audio's own window.
pub fn preview() {
    ASKED.store(1, Relaxed);
}

/// Lets the user drag it to its place, or ends that.
pub fn let_drag(on: bool) {
    ASKED.store(if on { 2 } else { 3 }, Relaxed);
}

pub fn being_placed() -> bool {
    LOOSE.load(Relaxed)
}

/// A screen that is connected right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Stays the same when screens are plugged in and out.
    pub id: String,
    pub label: String,
    whole: RECT,
    /// Without the taskbar.
    free: RECT,
    handle: isize,
}

pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> windows::core::BOOL {
        (*(out.0 as *mut Vec<HMONITOR>)).push(m);
        true.into()
    }
    let mut all: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut all as *mut _ as isize));
        all.iter().enumerate().filter_map(|(i, m)| describe(*m, i + 1)).collect()
    }
}

unsafe fn describe(m: HMONITOR, number: usize) -> Option<Screen> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(m, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
        return None;
    }
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // 1: as a path that belongs to the screen itself.
    let named = EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut d, 1).as_bool();
    let words = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
    let id = if named && d.DeviceID[0] != 0 { words(&d.DeviceID) } else { words(&info.szDevice) };
    let r = info.monitorInfo.rcMonitor;
    let main = if info.monitorInfo.dwFlags & 1 != 0 { ", main" } else { "" };
    let label = format!("Screen {number}: {} × {}{main}", r.right - r.left, r.bottom - r.top);
    Some(Screen { id, label, whole: r, free: info.monitorInfo.rcWork, handle: m.0 as isize })
}

/// The top left corner for a display of this size. Always completely on that screen.
fn spot(p: Spot, whole: RECT, free: RECT, size: (i32, i32), edge: i32) -> (i32, i32) {
    let along = |a: i32, b: i32, len: i32, part: f32| a + ((b - a - len).max(0) as f32 * part.clamp(0.0, 1.0)).round() as i32;
    match p {
        Spot::Own(x, y) => (along(whole.left, whole.right, size.0, x), along(whole.top, whole.bottom, size.1, y)),
        // Up a bit, where it has been from the start.
        Spot::At(1, 2) => (along(whole.left, whole.right, size.0, 0.5), whole.bottom - (whole.bottom - whole.top) / 9 - size.1),
        Spot::At(x, y) => (
            along(free.left + edge, free.right - edge, size.0, x as f32 / 2.0),
            along(free.top + edge, free.bottom - edge, size.1, y as f32 / 2.0),
        ),
    }
}

/// The other way round, for where it was let go.
fn part(at: (i32, i32), whole: RECT, size: (i32, i32)) -> Spot {
    let along = |v: i32, a: i32, b: i32, len: i32| ((v - a) as f32 / (b - a - len).max(1) as f32).clamp(0.0, 1.0);
    Spot::Own(along(at.0, whole.left, whole.right, size.0), along(at.1, whole.top, whole.bottom, size.1))
}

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
    /// Where in the display the mouse took hold of it.
    static GRIP: Cell<Option<POINT>> = const { Cell::new(None) };
    static LET_GO: Cell<bool> = const { Cell::new(false) };
}

pub struct Osd {
    window: HWND,
    until: Option<Instant>,
    popup: VolumePopup,
    /// The screen it is on, by handle.
    on: isize,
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
            Some(Self { window, until: None, popup: VolumePopup::default(), on: 0 })
        }
    }

    /// Shows a reading, unless SiR Audio's own window is in front anyway.
    pub fn show(&mut self, reading: Reading, popup: &VolumePopup) {
        unsafe {
            let mut owner = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner));
            if owner != GetCurrentProcessId() && !LOOSE.load(Relaxed) {
                self.put(reading, popup);
            }
        }
    }

    unsafe fn put(&mut self, reading: Reading, popup: &VolumePopup) {
        self.popup = popup.clone();
        let all = screens();
        let front = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY).0 as isize;
        // A screen that isn't there right now: the one in use.
        let chosen = popup.screen.as_ref().and_then(|id| all.iter().find(|s| s.id == *id));
        let Some(s) = chosen.or(all.iter().find(|s| s.handle == front)).or(all.first()) else { return };
        let zoom = zoom(s.handle);
        let (x, y) = spot(popup.spot, s.whole, s.free, sized(zoom), (EDGE as f32 * zoom) as i32);
        self.on = s.handle;
        self.place(reading, zoom, x, y);
    }

    unsafe fn place(&mut self, reading: Reading, zoom: f32, x: i32, y: i32) {
        NOW.with(|n| *n.borrow_mut() = (reading, zoom));
        let size = sized(zoom);
        let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), x, y, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(self.window), None, false);
        self.until = Some(Instant::now() + Duration::from_secs_f32(self.popup.seconds.clamp(0.5, 10.0)));
    }

    /// Does what the settings page asked for, and notices where it was dragged to.
    pub fn serve(&mut self, state: &State) {
        let popup = || state.peek(|c| c.popup.clone());
        let example = |name: &str, value: &str| Reading {
            icon: crate::ui::icons::SOUND,
            name: name.into(),
            value: value.into(),
            level: 0.65,
            color: crate::ui::theme::pal().accent.to_array()[..3].try_into().unwrap(),
            shades: crate::ui::theme::shades(),
            ..Default::default()
        };
        unsafe {
            match ASKED.swap(0, Relaxed) {
                1 if !LOOSE.load(Relaxed) => self.put(example("Example", "65%"), &popup()),
                2 => {
                    self.loosen(true);
                    self.put(example("Drag me", ""), &popup());
                    self.until = Some(Instant::now() + PLACING);
                }
                3 => self.until = Some(Instant::now()),
                _ => {}
            }
            if LET_GO.take() {
                self.dropped(state);
            }
            if MOVED.swap(false, Relaxed) && self.until.is_some() {
                let (now, until) = (NOW.with(|n| n.borrow().0.clone()), self.until);
                self.put(now, &popup());
                self.until = until;
            }
        }
    }

    unsafe fn dropped(&mut self, state: &State) {
        let mut r = RECT::default();
        let _ = GetWindowRect(self.window, &mut r);
        let handle = MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST).0 as isize;
        let Some(s) = screens().into_iter().find(|s| s.handle == handle) else { return };
        let popup = state.edit(|c| {
            c.popup.spot = part((r.left, r.top), s.whole, (r.right - r.left, r.bottom - r.top));
            // Taken to another screen: it was meant to go there.
            if c.popup.screen.is_some() || handle != self.on {
                c.popup.screen = Some(s.id.clone());
            }
            c.popup.clone()
        });
        // Other screens can have another scale, and no part may stick out.
        let now = NOW.with(|n| n.borrow().0.clone());
        self.put(now, &popup);
        self.until = Some(Instant::now() + PLACING);
        if let Some(ctx) = crate::win::system::view() {
            ctx.request_repaint();
        }
    }

    unsafe fn loosen(&mut self, on: bool) {
        LOOSE.store(on, Relaxed);
        let style = GetWindowLongW(self.window, GWL_EXSTYLE);
        let glass = WS_EX_TRANSPARENT.0 as i32;
        SetWindowLongW(self.window, GWL_EXSTYLE, if on { style & !glass } else { style | glass });
        if !on {
            GRIP.set(None);
            let _ = ReleaseCapture();
        }
    }

    /// Call now and then; hides the display once its time is up.
    pub fn tick(&mut self) {
        if self.until.take_if(|t| *t <= Instant::now()).is_some() {
            unsafe {
                let _ = ShowWindow(self.window, SW_HIDE);
                if LOOSE.load(Relaxed) {
                    self.loosen(false);
                    if let Some(ctx) = crate::win::system::view() {
                        ctx.request_repaint();
                    }
                }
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

fn sized(zoom: f32) -> (i32, i32) {
    ((SIZE.0 as f32 * zoom) as i32, (SIZE.1 as f32 * zoom) as i32)
}

unsafe fn zoom(monitor: isize) -> f32 {
    let (mut dpi, mut same) = (96, 96);
    let _ = GetDpiForMonitor(HMONITOR(monitor as *mut _), MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    dpi as f32 / 96.0
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE => {
            MOVED.store(true, Relaxed);
            LRESULT(0)
        }
        WM_SETCURSOR if LOOSE.load(Relaxed) => {
            SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
            LRESULT(1)
        }
        WM_LBUTTONDOWN if LOOSE.load(Relaxed) => {
            GRIP.set(Some(POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 }));
            SetCapture(window);
            LRESULT(0)
        }
        WM_MOUSEMOVE if GRIP.get().is_some() => {
            let (mut p, g) = (POINT::default(), GRIP.get().unwrap());
            if GetCursorPos(&mut p).is_ok() {
                let _ = SetWindowPos(window, None, p.x - g.x, p.y - g.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if GRIP.take().is_some() => {
            let _ = ReleaseCapture();
            LET_GO.set(true);
            LRESULT(0)
        }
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

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn it_is_always_completely_on_the_screen() {
        // One left of and above the main screen, with a taskbar at the bottom.
        let (whole, free) = (rect(-2560, -300, 0, 1140), rect(-2560, -300, 0, 1092));
        let size = sized(1.5);
        let mut spots: Vec<Spot> = (0..9).map(|i| Spot::At(i % 3, i / 3)).collect();
        spots.extend([(0.0, 0.0), (1.0, 1.0), (0.3, 0.7), (-4.0, 9.0)].map(|(x, y)| Spot::Own(x, y)));
        for s in spots {
            let (x, y) = spot(s, whole, free, size, 36);
            assert!(x >= whole.left && y >= whole.top && x + size.0 <= whole.right && y + size.1 <= whole.bottom, "{s:?}");
        }
        assert_eq!(spot(Spot::At(0, 0), whole, free, size, 36), (-2524, -264));
        assert_eq!(spot(Spot::At(2, 2), whole, free, size, 36), (-36 - size.0, 1092 - 36 - size.1));
        // Where it is dropped is where it appears, and it stays put on a smaller screen.
        let at = (-1700, 200);
        let (x, y) = spot(part(at, whole, size), whole, free, size, 36);
        assert!((x - at.0).abs() <= 1 && (y - at.1).abs() <= 1);
        let small = rect(0, 0, 400, 80);
        let (x, y) = spot(part((99_999, 99_999), whole, size), small, small, (320, 64), 24);
        assert_eq!((x, y), (80, 16));
        // The usual place is where it was before there was a choice.
        let hd = rect(0, 0, 1920, 1080);
        assert_eq!(spot(Spot::default(), hd, hd, SIZE, EDGE), ((1920 - 320) / 2, 1080 - 1080 / 9 - 64));
    }

    /// Only looks.
    #[test]
    fn every_screen_has_a_name_of_its_own() {
        let all = screens();
        assert!(!all.is_empty());
        for (i, s) in all.iter().enumerate() {
            assert!(!s.id.is_empty() && all[..i].iter().all(|o| o.id != s.id));
        }
    }

    /// Off the edge of the screen. The messages are made up: the mouse stays alone.
    #[test]
    fn it_can_only_be_dragged_while_being_placed() {
        unsafe {
            let mut osd = Osd::new().unwrap();
            osd.place(Reading::default(), 1.0, -20_000, -20_000);
            let glass = |o: &Osd| GetWindowLongW(o.window, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            let press = |o: &Osd| SendMessageW(o.window, WM_LBUTTONDOWN, None, Some(LPARAM(0x0005_0005)));
            assert!(glass(&osd));
            press(&osd);
            assert!(GRIP.get().is_none());
            osd.loosen(true);
            assert!(!glass(&osd) && being_placed());
            press(&osd);
            assert!(GRIP.get().is_some());
            SendMessageW(osd.window, WM_LBUTTONUP, None, None);
            assert!(GRIP.get().is_none() && LET_GO.take());
            osd.until = Some(Instant::now());
            osd.tick();
            assert!(glass(&osd) && !being_placed());
            assert_ne!(GetForegroundWindow(), osd.window);
        }
    }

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

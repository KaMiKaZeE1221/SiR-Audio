//! App icons, as Explorer shows them.
use crate::config::AppIcon;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: i32 = 48;

/// The first icon in an exe.
pub fn of(path: &str) -> Option<AppIcon> {
    let mut name = [0u16; 260];
    for (i, c) in path.encode_utf16().enumerate() {
        // Longer paths can't be asked for; the last element stays zero.
        *name[..259].get_mut(i)? = c;
    }
    unsafe {
        let mut found = [HICON::default()];
        let n = PrivateExtractIconsW(&name, 0, SIZE, SIZE, Some(&mut found), None, 0);
        if n == 0 || n == u32::MAX || found[0].is_invalid() {
            return None;
        }
        let icon = draw(found[0]);
        let _ = DestroyIcon(found[0]);
        icon
    }
}

unsafe fn draw(icon: HICON) -> Option<AppIcon> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    let mut bits = std::ptr::null_mut();
    let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(dc);
        return None;
    };
    let before = SelectObject(dc, bitmap.into());
    let drawn = DrawIconEx(dc, 0, 0, icon, SIZE, SIZE, 0, None, DI_NORMAL).is_ok();
    let _ = GdiFlush();
    let mut rgba = std::slice::from_raw_parts(bits as *const u8, (SIZE * SIZE * 4) as usize).to_vec();
    SelectObject(dc, before);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(dc);
    // Icons from before Windows XP have no transparency of their own.
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 0);
    for p in rgba.chunks_exact_mut(4) {
        p.swap(0, 2);
        if opaque && p[..3] != [0, 0, 0] {
            p[3] = 255;
        }
    }
    (drawn && rgba.iter().any(|v| *v != 0)).then_some(AppIcon { size: SIZE as usize, rgba })
}

#[cfg(test)]
mod tests {
    #[test]
    fn explorer_has_an_icon_and_missing_files_do_not() {
        let icon = super::of(r"C:\Windows\explorer.exe").unwrap();
        assert_eq!(icon.rgba.len(), icon.size * icon.size * 4);
        // Premultiplied: no colour is brighter than its own opacity.
        assert!(icon.rgba.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
        assert!(super::of(r"C:\nothing\here.exe").is_none());
    }
}

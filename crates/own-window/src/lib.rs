//! For a plug-in that has a panel in FinalTools and a window of its own beside it, a process each: how the two find each
//! other ([`beside`]), the colours ([`theme`]) and the title bar.
//!
//! [`hosted`] is for a window that stands in the panel itself.

#![cfg(windows)]
#![deny(unsafe_code)]

#[allow(unsafe_code)]
pub mod beside;
#[allow(unsafe_code)]
pub mod hosted;
pub mod theme;

#[allow(unsafe_code)]
/// The window's `icon`, a PNG, and a title bar as dark as the rest: the system's own setting may be another than FinalTools'.
pub fn dress(window: &gpui::Window, dark: bool, icon: &[u8]) {
    use std::mem::size_of;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let handle = HasWindowHandle::window_handle(window);
    let Ok(RawWindowHandle::Win32(handle)) = handle.map(|h| h.as_raw()) else {
        return;
    };
    let window = HWND(handle.hwnd.get() as _);
    let dark = i32::from(dark);
    // SAFETY: the window is this thread's and lives; the picture and the number outlive the calls that read them. The
    // icon is made once for a window and ends with the process.
    unsafe {
        let value = (&raw const dark).cast();
        let size = size_of::<i32>() as u32;
        let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, value, size);
        let has = SendMessageW(window, WM_GETICON, Some(WPARAM(ICON_BIG as usize)), None);
        if has.0 == 0 {
            let icon = CreateIconFromResourceEx(icon, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR);
            if let Ok(icon) = icon {
                for which in [ICON_BIG, ICON_SMALL] {
                    let icon = LPARAM(icon.0 as isize);
                    SendMessageW(window, WM_SETICON, Some(WPARAM(which as usize)), Some(icon));
                }
            }
        }
    }
}

//! What is asked of Windows itself for the two windows.

use gpui::{point, px, Pixels, Point};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetCursorPos, SetForegroundWindow, ShowCursor,
};

/// Lets that process come to the front, as File Explorer let this one when something was chosen in its menu.
pub fn allow(process: u32) {
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(process) };
}

/// The screen the pointer is on, by GPUI's number for it, and where on it, in the points that are as large as that screen has
/// them.
pub fn pointer() -> Option<(u64, Point<Pixels>)> {
    let (mut at, mut dpi) = (POINT::default(), (96, 96));
    // SAFETY: all that is written to is there.
    let screen = unsafe {
        GetCursorPos(&mut at).ok()?;
        let screen = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi.0, &mut dpi.1);
        screen
    };
    let scale = dpi.0 as f32 / 96.;
    let at = point(px(at.x as f32 / scale), px(at.y as f32 / scale));
    Some((screen.0 as usize as u64, at))
}

/// With the keyboard, if Windows lets this process.
pub fn front(window: &gpui::Window) -> bool {
    let handle = HasWindowHandle::window_handle(window).map(|h| h.as_raw());
    let Ok(RawWindowHandle::Win32(handle)) = handle else {
        return false;
    };
    // SAFETY: the window is this thread's.
    unsafe { SetForegroundWindow(HWND(handle.hwnd.get() as _)) }.as_bool()
}

/// Windows counts how often it was shown and hidden: each is for one of the other.
pub fn show_pointer(shown: bool) {
    // SAFETY: takes no pointer.
    unsafe { ShowCursor(shown) };
}

/// Ends this process, its windows with it. In the usual way the libraries that draw now and then wait for each other for ever.
/// There is nothing to be kept.
pub fn end() -> ! {
    // SAFETY: it takes no pointers, and nothing comes after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::abort()
}

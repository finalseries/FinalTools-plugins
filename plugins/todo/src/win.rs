//! What is asked of Windows itself. This module contains the Windows calls that require `unsafe`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_POPUP,
};

use crate::day::{Day, Moment};
use crate::tasks::Now;

/// What the clock says.
pub fn now() -> Now {
    // SAFETY: takes nothing and has no conditions.
    let t = unsafe { GetLocalTime() };
    let day = Day::new(t.wYear.into(), t.wMonth.into(), t.wDay.into());
    let unix = SystemTime::now().duration_since(UNIX_EPOCH);
    Now {
        wall: Moment {
            day: day.unwrap_or(Day(0)),
            minute: t.wHour * 60 + t.wMinute,
        },
        unix: unix.map_or(0, |d| d.as_millis() as u64),
    }
}

pub fn to_next_minute() -> Duration {
    // SAFETY: as above.
    let t = unsafe { GetLocalTime() };
    let gone = u64::from(t.wSecond) * 1000 + u64::from(t.wMilliseconds);
    // A little into it, not just before.
    Duration::from_millis(60_000u64.saturating_sub(gone) + 20)
}

/// A number that nothing else has, as `6f9619ff-8b86-d011-b42d-00c04fc964ff`.
pub fn number() -> String {
    // SAFETY: takes nothing and has no conditions.
    let made = unsafe { CoCreateGuid() };
    // Without one the time has to do: nobody writes two lines in a millisecond.
    made.map_or_else(
        |_| format!("t-{}", now().unix),
        |id| format!("{id:?}").to_lowercase(),
    )
}

/// The sound Windows has for a reminder, or nothing where the person turned that off.
pub fn ring() {
    // SAFETY: the name is a constant, and nothing is waited for.
    unsafe {
        let how = SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
        let _ = PlaySoundW(w!("Notification.Reminder"), None, how);
    }
}

/// Without Windows' own frame: the cards have their own shape and shadow, and nothing is to be around them.
pub fn dress(window: isize, dark: bool) {
    let window = HWND(window as _);
    let set = |what: DWMWINDOWATTRIBUTE, value: i32| {
        let size = size_of::<i32>() as u32;
        // SAFETY: the window is this thread's, and the number outlives the call.
        let _ = unsafe { DwmSetWindowAttribute(window, what, (&raw const value).cast(), size) };
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark));
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
    // GPUI makes it without a style, which gives it a caption's frame: a line above the cards and a shadow around them.
    // SAFETY: the window is this thread's.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let style = style & !WS_CAPTION.0 | WS_POPUP.0;
        SetWindowLongPtrW(window, GWL_STYLE, style as isize);
        let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, same | SWP_FRAMECHANGED);
    }
}

/// Puts a window at the lower right corner of the first screen, over all others, and leaves the keyboard where it is. The size is
/// in the screen's own points; it is no higher than there is room.
pub fn corner(window: isize, width: i32, height: i32) {
    let window = HWND(window as _);
    // SAFETY: the window is this thread's, and `about` says how long it is.
    unsafe {
        let mut about = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(screen, &mut about).as_bool() {
            return;
        }
        let RECT {
            top, right, bottom, ..
        } = about.rcWork;
        let height = height.min(bottom - top);
        let (x, y) = (right - width, bottom - height);
        let over = Some(HWND_TOPMOST);
        let _ = SetWindowPos(window, over, x, y, width, height, SWP_NOACTIVATE);
    }
}

/// Ends this process, its windows with it. Not in the usual way: there the libraries that draw say goodbye to each other, and now and
/// then wait for each other for ever, with the windows still on the screen. There is nothing to be kept.
pub fn end() -> ! {
    // SAFETY: it takes no pointers, and nothing comes after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::abort()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_an_id_and_no_two_are_the_same() {
        let (a, b) = (number(), number());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert!(ft_plugin_guest::core::ui::is_id(&a), "{a}");
        assert!(now().wall.day > Day(20_000));
        assert!(to_next_minute() <= Duration::from_millis(60_020));
    }
}

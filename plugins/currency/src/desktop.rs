//! What the panel asks of Windows: the clipboard, the time, the currency of the person's region, and the window.

use std::mem::size_of;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ft_plugin_guest::Remote;
use windows::Win32::Foundation::{GlobalFree, FILETIME, HANDLE, HGLOBAL, SYSTEMTIME};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows_core::{w, Result, PCWSTR};

use crate::beside;
use crate::kept::Folder;
use crate::panel::Desktop;

pub struct Windows;

impl Desktop for Windows {
    fn copy(&self, text: &str) -> bool {
        copy(text).is_ok()
    }

    fn now(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        now.map_or(0, |n| n.as_secs() as i64)
    }

    fn currency(&self) -> Option<String> {
        // Three letters, as ISO 4217 has them, and the zero at the end. No name means the person's own region.
        let mut code = [0; 9];
        // SAFETY: the place for the code lives through the call, which is told its length.
        let length =
            unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SINTLSYMBOL, Some(&mut code)) };
        let length = usize::try_from(length).ok()?.checked_sub(1)?;
        String::from_utf16(&code[..length]).ok()
    }

    fn clock(&self, at: i64) -> String {
        clock(at, self.now())
    }

    fn leave(&self, folder: &Folder, remote: Remote, stay: Arc<AtomicBool>) -> bool {
        beside::leave(folder, remote, stay)
    }

    fn tell(&self, folder: &Folder) {
        beside::tell(folder);
    }
}

/// A time by the person's clock: `09:01`, and on another day than `now` `12-24 09:01`.
fn clock(at: i64, now: i64) -> String {
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let time = format!("{:02}:{:02}", at.wHour, at.wMinute);
    match (at.wYear, at.wMonth, at.wDay) == (now.wYear, now.wMonth, now.wDay) {
        true => time,
        false => format!("{:02}-{:02} {time}", at.wMonth, at.wDay),
    }
}

fn local(at: i64) -> Option<SYSTEMTIME> {
    // Tenths of a microsecond since 1601.
    let ticks = u64::try_from(at.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three live through the calls.
    unsafe {
        FileTimeToSystemTime(&time, &mut world).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &world, &mut here).ok()?;
    }
    Some(here)
}

/// The window's icon, and a title bar as dark as the rest: the system's own setting may be another than FinalTools'.
pub fn dress(window: &gpui::Window, dark: bool) {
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
            let png = include_bytes!("../icon.png");
            let icon = CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR);
            if let Ok(icon) = icon {
                for which in [ICON_BIG, ICON_SMALL] {
                    let icon = LPARAM(icon.0 as isize);
                    SendMessageW(window, WM_SETICON, Some(WPARAM(which as usize)), Some(icon));
                }
            }
        }
    }
}

const CF_UNICODETEXT: u32 = 13;

fn copy(text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as long as what is written to it, and locked while it is written. The clipboard takes it over
    // when `SetClipboardData` succeeds; otherwise it is freed here. The window, without which the clipboard takes nothing
    // after it was emptied, and the clipboard are let go once, on this thread.
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )?;
        let mut opened = OpenClipboard(Some(window));
        for _ in 0..10 {
            if opened.is_ok() {
                break;
            }
            // Another program has it, for a moment.
            std::thread::sleep(Duration::from_millis(20));
            opened = OpenClipboard(Some(window));
        }
        let put = |memory: HGLOBAL| {
            let to = GlobalLock(memory).cast::<u16>();
            if to.is_null() {
                return Err(windows_core::Error::from_thread());
            }
            to.copy_from_nonoverlapping(text.as_ptr(), text.len());
            let _ = GlobalUnlock(memory);
            EmptyClipboard()?;
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).map(|_| ())
        };
        let done = opened.and_then(|()| {
            let done =
                GlobalAlloc(GMEM_MOVEABLE, text.len() * size_of::<u16>()).and_then(|memory| {
                    put(memory).inspect_err(|_| {
                        let _ = GlobalFree(Some(memory));
                    })
                });
            let _ = CloseClipboard();
            done
        });
        let _ = DestroyWindow(window);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_another_day_has_its_day() {
        let at = 1_798_160_460;
        let (today, later) = (clock(at, at + 1), clock(at, at + 3 * 24 * 3600));
        // Not everywhere the hours are whole ones away.
        assert!(today.len() == 5 && &today[2..3] == ":", "{today}");
        assert!(
            later.starts_with("12-2") && later.ends_with(&today),
            "{later}"
        );
        assert_eq!(clock(i64::MAX, at), "");
    }
}

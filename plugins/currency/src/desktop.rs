//! What the panel asks of Windows: the clipboard, the time, and the currency of the person's region.

use std::mem::size_of;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows_core::{w, Result, PCWSTR};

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

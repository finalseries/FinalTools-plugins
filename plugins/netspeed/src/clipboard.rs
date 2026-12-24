//! Text for the clipboard.

use windows::core::{w, Result};
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

/// Another program may have it open for a moment.
const TRIES: u32 = 10;
const BETWEEN: std::time::Duration = std::time::Duration::from_millis(20);

/// Puts `text` there, in place of what it has.
pub fn put(text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: all of it on this thread. The window, which only has to be somebody's for Windows to take the text, is
    // destroyed and the clipboard closed again, each once and only when it was made or opened. The memory is as long as
    // what is written there; it is Windows' once `SetClipboardData` took it, and otherwise freed.
    unsafe {
        // The text first: what the clipboard has goes only when there is something to put in its place.
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
        let failed = |error| {
            let _ = GlobalFree(Some(memory));
            Err(error)
        };
        let to = GlobalLock(memory).cast::<u16>();
        if to.is_null() {
            return failed(windows::core::Error::from_thread());
        }
        to.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        // It says "not locked any more" as an error.
        let _ = GlobalUnlock(memory);
        let (class, none) = (w!("STATIC"), WINDOW_EX_STYLE(0));
        let style = WINDOW_STYLE(0);
        let parent = Some(HWND_MESSAGE);
        let owner = CreateWindowExW(
            none, class, None, style, 0, 0, 0, 0, parent, None, None, None,
        );
        let owner = match owner {
            Ok(owner) => owner,
            Err(error) => return failed(error),
        };
        let mut opened = OpenClipboard(Some(owner));
        for _ in 1..TRIES {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(BETWEEN);
            opened = OpenClipboard(Some(owner));
        }
        let put = opened.and_then(|()| {
            let put = EmptyClipboard().and_then(|()| {
                let kind = u32::from(CF_UNICODETEXT.0);
                SetClipboardData(kind, Some(HANDLE(memory.0))).map(drop)
            });
            let _ = CloseClipboard();
            put
        });
        let _ = DestroyWindow(owner);
        put.or_else(failed)
    }
}

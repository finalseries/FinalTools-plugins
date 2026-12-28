//! Text for the clipboard, whole or not at all.
#![allow(unsafe_code)]

use std::mem::size_of_val;
use std::time::Duration;

use windows::core::{w, Error, Owned, Result, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

const CF_UNICODETEXT: u32 = 13;

/// How a program says that Windows is neither to keep what it copied in the history nor to send it to other devices.
/// The first alone is enough for the one and the other; Windows' own programs set all three.
/// https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats
pub const PRIVATE: [PCWSTR; 3] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("CanIncludeInClipboardHistory"),
    w!("CanUploadToCloudClipboard"),
];

pub fn copy(text: &[u16]) -> Result<()> {
    put(text, false)
}

/// Letter by letter what it is, and only here: not in the history of the clipboard, and on no other device (SM-REQ-431,
/// 433).
pub fn copy_private(text: &[u16]) -> Result<()> {
    put(text, true)
}

fn put(text: &[u16], is_private: bool) -> Result<()> {
    // All there is to be before the clipboard is emptied: what is in it stays if there is no room for this.
    let mut all = Vec::new();
    if is_private {
        for name in PRIVATE {
            // SAFETY: the name is a constant that ends with 0.
            let format = unsafe { RegisterClipboardFormatW(name) };
            if format == 0 {
                return Err(Error::from_thread());
            }
            all.push((format, memory(&[0, 0])?));
        }
    }
    // The last: whoever hears of the text can see the others.
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    all.push((CF_UNICODETEXT, memory(&text)?));

    // SAFETY: calls by value on this thread; the window and the clipboard are let go once.
    unsafe {
        // Without a window the clipboard takes nothing after it was emptied.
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
        let done = opened.and_then(|()| {
            let done = fill(all);
            let _ = CloseClipboard();
            done
        });
        let _ = DestroyWindow(window);
        done
    }
}

/// All that can go wrong is done before: the formats are known, and the memory is there. If Windows should still refuse one
/// after it was emptied, what was in it is gone. It is not read beforehand to be put back. A program may have promised what
/// it copied and make it only when it is asked for, and if that one does not answer Windows waits 30 seconds for it, with
/// the clipboard closed to all others; it is to be said within 2 whether a copy was made (SM-EDGE-410). What is drawn cannot
/// be put back at all, and it is the person's, which nothing here has a reason to read.
///
/// SAFETY: the clipboard is open on this thread.
unsafe fn fill(all: Vec<(u32, Owned<HGLOBAL>)>) -> Result<()> {
    // SAFETY: by the above. The clipboard has the memory from when it took it.
    unsafe {
        EmptyClipboard()?;
        for (format, memory) in all {
            if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                // No text without what is said of it.
                let _ = EmptyClipboard();
                return Err(e);
            }
            std::mem::forget(memory);
        }
    }
    Ok(())
}

fn memory(of: &[u16]) -> Result<Owned<HGLOBAL>> {
    // SAFETY: the memory is as long as what is written to it, and locked while it is written. It is freed by `Owned`.
    unsafe {
        let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, size_of_val(of))?);
        let to = GlobalLock(*memory).cast::<u16>();
        if to.is_null() {
            return Err(Error::from_thread());
        }
        to.copy_from_nonoverlapping(of.as_ptr(), of.len());
        let _ = GlobalUnlock(*memory);
        Ok(memory)
    }
}

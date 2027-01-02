//! Text for the clipboard, whole or not at all.

use std::mem::size_of_val;
use std::time::Duration;

use windows::core::{w, Error, Owned, Result};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

const CF_UNICODETEXT: u32 = 13;

pub fn copy(text: &str) -> Result<()> {
    // All there is to be before the clipboard is emptied: what is in it stays if there is no room for this.
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let text = memory(&text)?;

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
            let done = fill(text);
            let _ = CloseClipboard();
            done
        });
        let _ = DestroyWindow(window);
        done
    }
}

/// SAFETY: the clipboard is open on this thread.
unsafe fn fill(text: Owned<HGLOBAL>) -> Result<()> {
    // SAFETY: by the above. The clipboard has the memory from when it took it.
    unsafe {
        EmptyClipboard()?;
        SetClipboardData(CF_UNICODETEXT, Some(HANDLE(text.0)))?;
        std::mem::forget(text);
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

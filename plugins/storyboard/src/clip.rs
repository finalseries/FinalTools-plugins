//! A picture on the clipboard, in the two forms programs ask for: GPUI writes a PNG only, and older ones do not know that.

use std::time::Duration;

use lang::trf;
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// `CF_DIB`.
const DIB: u32 = 8;

/// Puts a picture there, for the window that has it.
pub fn put(window: HWND, png: &[u8], dib: &[u8]) -> Result<(), String> {
    let no = |e: windows::core::Error| {
        trf!(
            "剪贴板用不了：{}",
            "Couldn’t use the clipboard: {}",
            e.message()
        )
    };
    // SAFETY: the clipboard is closed again on each way out, and only this thread has it in between.
    unsafe {
        // Another program may be reading it.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(window)) {
            tries += 1;
            if tries > 10 {
                return Err(no(e));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let done = EmptyClipboard()
            .and_then(|()| give(RegisterClipboardFormatW(w!("PNG")), png))
            .and_then(|()| give(DIB, dib));
        let _ = CloseClipboard();
        done.map_err(no)
    }
}

/// Gives the clipboard, which is open, a copy of some bytes.
fn give(format: u32, bytes: &[u8]) -> windows::core::Result<()> {
    // SAFETY: the memory is as large as what is written to it. It is the clipboard's once that has taken it, and is freed
    // when it has not.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let to = GlobalLock(memory);
        if to.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
    }
    Ok(())
}

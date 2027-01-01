//! What this asks of Windows itself: a picture on the clipboard, in the two forms programs ask for (GPUI writes a PNG only, and
//! older ones do not know that), the time and the folder for pictures.

use std::path::PathBuf;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// `CF_DIB`.
const DIB: u32 = 8;

/// Puts a picture there, for the window that has it.
pub fn put(window: HWND, png: &[u8], dib: &[u8]) -> Result<(), String> {
    let no = |e: windows::core::Error| format!("剪贴板用不了：{}", e.message());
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

/// Another number each time something else is there.
pub fn number() -> u32 {
    // SAFETY: it only returns a number.
    unsafe { GetClipboardSequenceNumber() }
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

pub fn window(of: &gpui::Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(of).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// As `CF_DIB`: a header, and rows from the bottom up, each a multiple of four bytes. What can be seen through is white.
pub fn dib(rgba: &[u8], (w, h): (u32, u32)) -> Vec<u8> {
    let row = (w as usize * 3).next_multiple_of(4);
    let mut out = Vec::with_capacity(40 + row * h as usize);
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend((row as u32 * h).to_le_bytes());
    out.extend([0; 16]);
    for dots in rgba.chunks_exact((w as usize * 4).max(1)).rev() {
        for [r, g, b, a] in dots.as_chunks::<4>().0 {
            let a = u32::from(*a);
            let on = |c: &u8| ((u32::from(*c) * a + 255 * (255 - a) + 127) / 255) as u8;
            out.extend([on(b), on(g), on(r)]);
        }
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// The day and the time here, as they can be in the name of a file.
pub fn now() -> String {
    // SAFETY: it only returns numbers.
    let t = unsafe { GetLocalTime() };
    format!(
        "{}-{:02}-{:02} {:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// The person's folder for pictures, for what was pasted and has no file to lie beside. Windows may not know of one.
pub fn pictures() -> Option<PathBuf> {
    // SAFETY: the name is Windows' own until it is given back, which it is once.
    let named = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).map(|name| {
            let path = name.to_string();
            CoTaskMemFree(Some(name.as_ptr().cast()));
            path
        })
    };
    named.ok()?.ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_go_from_the_bottom_up_and_are_filled() {
        let dots = [[1, 2, 3, 255], [4, 5, 6, 0]].concat();
        let made = dib(&dots, (1, 2));
        assert_eq!(made.len(), 48);
        assert_eq!(made[40..], [255, 255, 255, 0, 3, 2, 1, 0]);
    }
}

//! What is asked of Windows to have a picture on the clipboard.

use std::io::{self, Write};
use std::time::Duration;

use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_DIB;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug)]
pub enum Failed {
    /// Another program has it.
    Busy,
    Other,
}

impl From<io::Error> for Failed {
    fn from(_: io::Error) -> Failed {
        Failed::Other
    }
}

/// As Windows takes it.
pub struct Memory {
    handle: HGLOBAL,
    at: *mut u8,
    length: usize,
}

impl Memory {
    /// With nothing but zeros in it.
    pub fn new(length: usize) -> io::Result<Memory> {
        let mut memory = Memory {
            handle: HGLOBAL::default(),
            at: std::ptr::null_mut(),
            length: 0,
        };
        // SAFETY: let go of in `drop`, or handed over.
        memory.handle = unsafe { GlobalAlloc(GHND, length) }?;
        // SAFETY: it is there, and stays where it is until it is unlocked.
        memory.at = unsafe { GlobalLock(memory.handle) }.cast();
        if memory.at.is_null() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        memory.length = length;
        Ok(memory)
    }

    /// What was written there, which is let go of piece by piece.
    pub fn of(pieces: Pieces) -> io::Result<Memory> {
        let mut memory = Memory::new(pieces.0.iter().map(Vec::len).sum())?;
        let mut to = memory.as_mut();
        for piece in pieces.0 {
            let (some, rest) = to.split_at_mut(piece.len());
            some.copy_from_slice(&piece);
            to = rest;
        }
        Ok(memory)
    }

    fn unlock(&mut self) {
        if !self.at.is_null() {
            // SAFETY: it was locked once. That it is no more now is told as an error.
            let _ = unsafe { GlobalUnlock(self.handle) };
        }
        (self.at, self.length) = (std::ptr::null_mut(), 0);
    }

    pub fn as_mut(&mut self) -> &mut [u8] {
        if self.at.is_null() {
            return &mut [];
        }
        // SAFETY: it is locked and as long as that.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.length) }
    }

    /// Has it on the clipboard, which is open and this process' own.
    fn hand_over(mut self, format: u32) -> windows::core::Result<()> {
        self.unlock();
        // SAFETY: from here on it is Windows', if that did not fail.
        unsafe { SetClipboardData(format, Some(HANDLE(self.handle.0))) }?;
        std::mem::forget(self);
        Ok(())
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.unlock();
        // SAFETY: it is nobody else's.
        let _ = unsafe { GlobalFree(Some(self.handle)) };
    }
}

/// What is written, of a length that shows only in the end: to make one that is longer of one there is takes both.
#[derive(Default)]
pub struct Pieces(Vec<Vec<u8>>);

impl Write for Pieces {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const PIECE: usize = 1 << 20;
        let last = self.0.last_mut().filter(|p| p.len() < p.capacity());
        let last = match last {
            Some(last) => last,
            None => self.0.push_mut(Vec::with_capacity(PIECE)),
        };
        let some = bytes.len().min(last.capacity() - last.len());
        last.extend_from_slice(&bytes[..some]);
        Ok(some)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What was written is not looked at before all of it is there. Until then the memory is for whoever needs it.
pub fn rest() {
    // SAFETY: only of this process; what is needed comes back by itself.
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// Puts these in place of what is there. The first is for whoever knows it: programs take the first kind they know.
pub fn put(png: Option<Memory>, plain: Memory) -> Result<(), Failed> {
    /// Closes it, whatever becomes of the rest.
    struct Open(HWND);
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: both are this thread's.
            unsafe {
                let _ = CloseClipboard();
                let _ = DestroyWindow(self.0);
            }
        }
    }
    let other = |_: windows::core::Error| Failed::Other;
    // SAFETY: the window is this thread's; it is of a class Windows has, and nobody sees it.
    unsafe {
        // Without a window that has it nothing can be put there.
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
        )
        .map_err(other)?;
        let mut opened = OpenClipboard(Some(window));
        for _ in 0..20 {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            opened = OpenClipboard(Some(window));
        }
        if opened.is_err() {
            let _ = DestroyWindow(window);
            return Err(Failed::Busy);
        }
        let _open = Open(window);
        EmptyClipboard().map_err(other)?;
        if let Some(png) = png {
            png.hand_over(RegisterClipboardFormatW(w!("PNG")))
                .map_err(other)?;
            rest();
        }
        plain.hand_over(CF_DIB.0.into()).map_err(other)
    }
}

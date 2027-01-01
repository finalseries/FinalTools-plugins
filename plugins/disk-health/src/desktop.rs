//! What is asked for outside the panel: the disks, the clock and the clipboard.

use std::process::Command;
use std::time::Duration;

use disk_smart::ask::{self, Found, Lack};
use disk_smart::worker::{read, Asked, How, Outcome, Places, Report, Said, WORKER};

/// How long a disk has to answer. One that is well takes some milliseconds; a hard disk that has to start takes longer, and
/// the person was told so.
const LIMIT: Duration = Duration::from_secs(3);
const LIMIT_AWAKE: Duration = Duration::from_secs(20);

/// Whether a process that was ended is gone.
pub type Gone = Box<dyn FnMut() -> bool + Send>;

pub enum Heard {
    Read(Report),
    Lack(Lack),
    Late(Gone),
    Failed,
}

pub trait Desktop: Send + Sync {
    fn disks(&self) -> Result<Vec<Found>, Lack>;
    /// Nothing when it took too long or came to nothing, and what is to be waited for.
    fn places(&self) -> (Option<Places>, Option<Gone>);
    fn ask(&self, found: &Found, wake: bool, by_hand: bool) -> Heard;
    /// Whether it is on the clipboard.
    fn copy(&self, text: &str) -> bool;
    /// The hour and the minute.
    fn clock(&self) -> (u16, u16);
}

pub struct Windows;

/// By this program, started once more.
fn ask(asked: &Asked, limit: Duration) -> Outcome {
    match std::env::current_exe() {
        Ok(program) => read(Command::new(program).arg(WORKER), asked, limit),
        Err(why) => Outcome::Failed(why),
    }
}

impl Desktop for Windows {
    fn disks(&self) -> Result<Vec<Found>, Lack> {
        ask::disks()
    }

    fn places(&self) -> (Option<Places>, Option<Gone>) {
        match ask(&Asked::Places, LIMIT) {
            Outcome::Read(Said::Places(places)) => (Some(places), None),
            Outcome::Late(mut late) => (None, Some(Box::new(move || late.gone()))),
            _ => (None, None),
        }
    }

    fn ask(&self, found: &Found, wake: bool, by_hand: bool) -> Heard {
        let how = if by_hand { How::ByHand } else { How::Unasked };
        let limit = if wake { LIMIT_AWAKE } else { LIMIT };
        let found = found.clone();
        match ask(&Asked::Disk { found, wake, how }, limit) {
            Outcome::Read(Said::Disk(report)) => Heard::Read(report),
            Outcome::Lack(why) => Heard::Lack(why),
            Outcome::Late(mut late) => Heard::Late(Box::new(move || late.gone())),
            Outcome::Read(Said::Places(_)) | Outcome::Failed(_) => Heard::Failed,
        }
    }

    fn copy(&self, text: &str) -> bool {
        native::copy(text).is_ok()
    }

    fn clock(&self) -> (u16, u16) {
        native::clock()
    }
}

#[allow(unsafe_code)]
mod native {
    use std::time::Duration;

    use windows::core::{w, Error, Result};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::UI::WindowsAndMessaging::*;

    pub fn clock() -> (u16, u16) {
        // SAFETY: nothing is handed over.
        let now = unsafe { GetLocalTime() };
        (now.wHour, now.wMinute)
    }

    pub fn copy(text: &str) -> Result<()> {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // Without a window to own it, the clipboard takes nothing after it was emptied.
        // SAFETY: the class is Windows' own, and the window is destroyed below.
        let owner = unsafe {
            let (none, plain) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
            let parent = Some(HWND_MESSAGE);
            CreateWindowExW(
                none,
                w!("STATIC"),
                None,
                plain,
                0,
                0,
                0,
                0,
                parent,
                None,
                None,
                None,
            )?
        };
        let done = open(owner).and_then(|()| {
            let put = put(&units);
            // SAFETY: it was opened just now.
            let _ = unsafe { CloseClipboard() };
            put
        });
        // SAFETY: it is this thread's own window.
        let _ = unsafe { DestroyWindow(owner) };
        done
    }

    /// Another program may have it for a moment.
    fn open(owner: HWND) -> Result<()> {
        for _ in 0..10 {
            // SAFETY: the window is there.
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: as above.
        unsafe { OpenClipboard(Some(owner)) }
    }

    fn put(units: &[u16]) -> Result<()> {
        // SAFETY: the clipboard is open. The block is as long as what is written to it, and the clipboard's once it took it.
        unsafe {
            EmptyClipboard()?;
            let block = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units))?;
            let at = GlobalLock(block).cast::<u16>();
            let given = if at.is_null() {
                Err(Error::from_thread())
            } else {
                at.copy_from_nonoverlapping(units.as_ptr(), units.len());
                let _ = GlobalUnlock(block);
                SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(block.0))).map(|_| ())
            };
            if given.is_err() {
                let _ = GlobalFree(Some(block));
            }
            given
        }
    }
}

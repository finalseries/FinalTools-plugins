//! A pipe that somebody can stop reading from who waits for what may never come.

use std::fs::File;
use std::io::{self, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::ReadFile;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// One that stays as it was set.
fn event() -> io::Result<OwnedHandle> {
    // SAFETY: what is made is closed by `OwnedHandle`, and by nobody else.
    unsafe {
        let event = CreateEventW(None, true, false, None)?;
        Ok(OwnedHandle::from_raw_handle(event.0))
    }
}

fn of(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// Whether nobody wants to hear any more. It is so once, and stays so.
pub struct Ends {
    is: AtomicBool,
    event: OwnedHandle,
}

impl Ends {
    pub fn new() -> io::Result<Arc<Ends>> {
        let is = AtomicBool::new(false);
        Ok(Arc::new(Ends {
            is,
            event: event()?,
        }))
    }

    pub fn is(&self) -> bool {
        self.is.load(Ordering::Acquire)
    }

    pub fn end(&self) {
        self.is.store(true, Ordering::Release);
        // SAFETY: the event is open.
        let _ = unsafe { SetEvent(of(&self.event)) };
    }
}

pub struct Pipe {
    /// Opened so that it can be waited for together with something else.
    file: File,
    came: OwnedHandle,
    ends: Arc<Ends>,
}

impl Pipe {
    /// `file` was opened with `FILE_FLAG_OVERLAPPED`.
    pub fn new(file: File, ends: Arc<Ends>) -> io::Result<Pipe> {
        Ok(Pipe {
            file,
            came: event()?,
            ends,
        })
    }
}

impl Read for Pipe {
    /// An error as soon as it is to end, also in the middle.
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.ends.is() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let mut how = OVERLAPPED {
            hEvent: of(&self.came),
            ..Default::default()
        };
        let mut long = 0;
        // SAFETY: the handles are open. Windows has `to` and `how` only until the last call has returned, which waits for
        // that whatever became of the reading; no way out of here goes past it once it was begun.
        unsafe {
            let file = of(&self.file);
            match ReadFile(file, Some(to), None, Some(&mut how)) {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    let either = [of(&self.came), of(&self.ends.event)];
                    if WaitForMultipleObjects(&either, false, INFINITE) != WAIT_OBJECT_0 {
                        let _ = CancelIoEx(file, Some(&how));
                    }
                }
                Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => return Ok(0),
                Err(e) => return Err(e.into()),
            }
            GetOverlappedResult(file, &how, &mut long, true)?;
        }
        Ok(long as usize)
    }
}

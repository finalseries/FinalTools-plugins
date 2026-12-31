//! What is asked of Windows: the events and the pipe.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};

/// Of this session of Windows, as `Local` says.
fn event(name: &str) -> HSTRING {
    format!(r"Local\FinalToolsRing-{name}").into()
}

/// Pipes are of the whole computer, on which another person may be signed in too.
fn pipe(name: &str) -> String {
    let mut session = 0;
    // SAFETY: writes the number.
    let _ = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    format!(r"\\.\pipe\FinalToolsRing-{session}-{name}")
}

pub struct Event {
    _handle: OwnedHandle,
}

impl Event {
    pub fn new(name: &str) -> io::Result<Event> {
        // SAFETY: the name is there for the call, and the handle is nobody else's.
        let _handle = unsafe {
            let made = CreateEventW(None, true, false, &event(name))?;
            OwnedHandle::from_raw_handle(made.0)
        };
        Ok(Event { _handle })
    }
}

pub fn is_there(name: &str) -> bool {
    // SAFETY: the name is there for the call, and what is opened is closed.
    unsafe {
        let opened = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &event(name));
        opened.is_ok_and(|event| CloseHandle(event).is_ok())
    }
}

/// The end that is asked: one at a time.
pub struct Pipe(File);

impl Pipe {
    pub fn new(name: &str) -> io::Result<Pipe> {
        const ROOM: u32 = 64 << 10;
        let name = HSTRING::from(pipe(name));
        // SAFETY: the name is there for the call, and the handle is nobody else's.
        unsafe {
            let made = CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                ROOM,
                ROOM,
                0,
                None,
            );
            if made.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            Ok(Pipe(File::from_raw_handle(made.0)))
        }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Until someone is there.
    pub fn wait(&self) -> io::Result<()> {
        // SAFETY: the pipe is there as long as this.
        match unsafe { ConnectNamedPipe(self.handle(), None) } {
            // They were faster.
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
            done => Ok(done?),
        }
    }

    /// Once all that was written is read.
    pub fn leave(&self) {
        // SAFETY: as above.
        unsafe {
            let _ = FlushFileBuffers(self.handle());
            let _ = DisconnectNamedPipe(self.handle());
        }
    }
}

impl Read for &Pipe {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        (&self.0).read(to)
    }
}

impl Write for &Pipe {
    fn write(&mut self, what: &[u8]) -> io::Result<usize> {
        (&self.0).write(what)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The other end. Whoever answers may not act as the one who asks.
pub fn open(name: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(pipe(name))
}

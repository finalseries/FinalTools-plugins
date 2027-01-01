//! What is asked of Windows: the events and the pipe.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Instant;

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenLogonSid, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_GROUPS,
    TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerSessionId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenEventW, OpenProcessToken, SetEvent,
    WaitForMultipleObjects, INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Of this session of Windows, as `Local` says.
fn event(name: &str) -> HSTRING {
    format!(r"Local\FinalToolsRing-{name}").into()
}

/// Pipes are of the whole computer, on which another person may be signed in too.
fn pipe(name: &str) -> String {
    format!(r"\\.\pipe\FinalToolsRing-{}-{name}", session())
}

fn session() -> u32 {
    let mut session = 0;
    // SAFETY: writes the number.
    let _ = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    session
}

/// Milliseconds, the same for every process.
pub fn now() -> u64 {
    // SAFETY: only asks.
    unsafe { GetTickCount64() }
}

/// Who may open the pipe: whoever was signed in with this process, and nobody else, not even the same person signed in once
/// more.
struct Who(PSECURITY_DESCRIPTOR);

impl Who {
    fn new() -> io::Result<Who> {
        // SAFETY: what is read is as large as Windows says, and what it made is given back.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let token = OwnedHandle::from_raw_handle(token.0);
            let token = HANDLE(token.as_raw_handle());
            // One group, and the longest there can be.
            let mut all = [0_u64; 32];
            let mut length = size_of_val(&all) as u32;
            let to = Some(all.as_mut_ptr().cast());
            GetTokenInformation(token, TokenLogonSid, to, length, &mut length)?;
            let groups = &*all.as_ptr().cast::<TOKEN_GROUPS>();
            if groups.GroupCount == 0 {
                return Err(io::ErrorKind::NotFound.into());
            }
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(groups.Groups[0].Sid, &mut text)?;
            let sid = text.to_string();
            LocalFree(Some(HLOCAL(text.0.cast())));
            let sid = sid.map_err(|_| io::ErrorKind::InvalidData)?;
            let rule = HSTRING::from(format!("D:P(A;;GA;;;{sid})"));
            let mut who = PSECURITY_DESCRIPTOR::default();
            let first = SDDL_REVISION_1;
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&rule, first, &mut who, None)?;
            Ok(Who(who))
        }
    }
}

impl Drop for Who {
    fn drop(&mut self) {
        // SAFETY: it is nobody else's.
        unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
    }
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

/// Told once, to whoever waits.
pub struct Signal(OwnedHandle);

impl Signal {
    pub fn new() -> io::Result<Signal> {
        // SAFETY: the handle is nobody else's.
        let made =
            unsafe { OwnedHandle::from_raw_handle(CreateEventW(None, true, false, None)?.0) };
        Ok(Signal(made))
    }

    pub fn tell(&self) {
        // SAFETY: the event is there as long as this.
        let _ = unsafe { SetEvent(self.handle()) };
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// The end that is asked: one at a time. Nothing it waits for is waited for beyond the limit, or once it is to end. Another
/// thread could not stop it: taking back what one thread waits for may itself wait for what that thread does next.
pub struct Pipe {
    pipe: OwnedHandle,
    /// Of what is waited for.
    done: Signal,
    ends: Arc<Signal>,
    pub limit: Cell<Option<Instant>>,
}

impl Pipe {
    pub fn new(name: &str, ends: Arc<Signal>) -> io::Result<Pipe> {
        const ROOM: u32 = 64 << 10;
        let name = HSTRING::from(pipe(name));
        let who = Who::new()?;
        let about = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: who.0 .0,
            bInheritHandle: false.into(),
        };
        // SAFETY: the name is there for the call, and the handle is nobody else's.
        let pipe = unsafe {
            let made = CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                ROOM,
                ROOM,
                0,
                Some(&about),
            );
            if made.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(made.0)
        };
        Ok(Pipe {
            pipe,
            done: Signal::new()?,
            ends,
            limit: Cell::new(None),
        })
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.pipe.as_raw_handle())
    }

    /// What `begin` began is over when this returns, in one way or another. How many bytes it was.
    fn whole(
        &self,
        begin: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        let mut about = OVERLAPPED {
            hEvent: self.done.handle(),
            ..OVERLAPPED::default()
        };
        let mut count = 0;
        match begin(&mut about) {
            Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => return Err(e.into()),
            _ => {}
        }
        let left = self.limit.get().map(|until| {
            let left = until.saturating_duration_since(Instant::now());
            left.as_millis().min(u128::from(INFINITE - 1)) as u32
        });
        // SAFETY: all of it is here until Windows is done with it, which is waited for.
        unsafe {
            let all = [self.done.handle(), self.ends.handle()];
            let is_done = WaitForMultipleObjects(&all, false, left.unwrap_or(INFINITE));
            if is_done != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.handle(), Some(&about));
            }
            // It may have been done just before.
            GetOverlappedResult(self.handle(), &about, &mut count, true)?;
        }
        Ok(count as usize)
    }

    /// Until someone is there.
    pub fn wait(&self) -> io::Result<()> {
        let mut were_faster = false;
        let done = self.whole(|about| {
            // SAFETY: the pipe is there as long as this, and what is written to until it is over.
            let begun = unsafe { ConnectNamedPipe(self.handle(), Some(about)) };
            were_faster = matches!(&begun, Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult());
            begun
        });
        match were_faster {
            true => Ok(()),
            false => done.map(drop),
        }
    }

    /// Whoever was there is not any more. What they did not read is gone.
    pub fn leave(&self) {
        // SAFETY: as above.
        let _ = unsafe { DisconnectNamedPipe(self.handle()) };
    }
}

impl Read for &Pipe {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        // SAFETY: as above.
        self.whole(|about| unsafe { ReadFile(self.handle(), Some(to), None, Some(about)) })
    }
}

impl Write for &Pipe {
    fn write(&mut self, what: &[u8]) -> io::Result<usize> {
        // SAFETY: as above.
        self.whole(|about| unsafe { WriteFile(self.handle(), Some(what), None, Some(about)) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The other end. Whoever answers may not act as the one who asks, and is of this session.
pub fn open(name: &str) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(pipe(name))?;
    let mut whose = 0;
    // SAFETY: the pipe is there for the call, and the number is written.
    unsafe { GetNamedPipeServerSessionId(HANDLE(file.as_raw_handle()), &mut whose)? };
    match whose == session() {
        true => Ok(file),
        false => Err(io::ErrorKind::PermissionDenied.into()),
    }
}

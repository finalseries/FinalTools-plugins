//! What is asked of Windows: the events and the pipe.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenLogonSid, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_GROUPS,
    TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerSessionId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenEventW, OpenProcessToken, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::System::IO::CancelIoEx;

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

/// The end that is asked: one at a time.
pub struct Pipe(File);

impl Pipe {
    pub fn new(name: &str) -> io::Result<Pipe> {
        const ROOM: u32 = 64 << 10;
        let name = HSTRING::from(pipe(name));
        let who = Who::new()?;
        let about = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: who.0 .0,
            bInheritHandle: false.into(),
        };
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
                Some(&about),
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

    /// Whoever was there is not any more. What they did not read is gone.
    pub fn leave(&self) {
        // SAFETY: as above.
        let _ = unsafe { DisconnectNamedPipe(self.handle()) };
    }

    /// From another thread: what is waited for now fails.
    pub fn cancel(&self) {
        // SAFETY: as above.
        let _ = unsafe { CancelIoEx(self.handle(), None) };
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

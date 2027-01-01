//! What the window asks Windows about the service: whether it is there, to start it, and who it is that speaks. And how a
//! program is started for which the person has to agree.

use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    HANDLE, HWND, WAIT_OBJECT_0,
};
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NO_CONSOLE,
    SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

use super::SERVICE;

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by this, and closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// With the rights to start it and to see how it is, and no other.
pub struct Service(Handle);

impl Service {
    /// None when there is none. What cannot be told is an error.
    pub fn find() -> windows::core::Result<Option<Service>> {
        // SAFETY: names that outlive the calls; what is opened is closed by `Handle`.
        unsafe {
            let manager = Handle(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
            let rights = SERVICE_START | SERVICE_QUERY_STATUS;
            match OpenServiceW(manager.0, &HSTRING::from(SERVICE), rights) {
                Ok(own) => Ok(Some(Service(Handle(own)))),
                Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
                Err(e) => Err(e),
            }
        }
    }

    /// Whether it runs, and in which process.
    fn is(&self) -> Option<(SERVICE_STATUS_CURRENT_STATE, u32)> {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut long = 0;
        // SAFETY: the buffer is all of the structure, which has only numbers in it.
        let to = unsafe {
            let long = size_of::<SERVICE_STATUS_PROCESS>();
            std::slice::from_raw_parts_mut((&raw mut status).cast::<u8>(), long)
        };
        // SAFETY: the service is open, and the buffer outlives the call.
        unsafe { QueryServiceStatusEx(self.0 .0, SC_STATUS_PROCESS_INFO, Some(to), &mut long) }
            .ok()?;
        Some((status.dwCurrentState, status.dwProcessId))
    }

    /// The number of its process once it runs.
    pub fn runs(&self, limit: Duration) -> Option<u32> {
        // SAFETY: the service is open.
        match unsafe { StartServiceW(self.0 .0, None) } {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => {}
            Err(_) => return None,
        }
        let step = Duration::from_millis(50);
        for _ in 0..limit.as_millis() / step.as_millis() {
            match self.is()? {
                (SERVICE_RUNNING, process) => return Some(process),
                (SERVICE_STOPPED, _) => return None,
                _ => std::thread::sleep(step),
            }
        }
        None
    }
}

/// Milliseconds since Windows began, also those it slept: the same for every process.
pub fn ticks() -> u64 {
    // SAFETY: a call without anything to go by.
    unsafe { GetTickCount64() }
}

/// Whose pipe it is.
pub fn server_of(pipe: &File) -> Option<u32> {
    let mut process = 0;
    // SAFETY: the pipe is open, and the place outlives the call.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut process) }.ok()?;
    Some(process)
}

pub enum NotRun {
    /// The person did not agree.
    Refused,
    /// It did not begin.
    Failed,
    /// It began, and nobody can say how it ended.
    Unheard,
}

/// Runs a program as an administrator, for which Windows asks the person, and waits for what it says at its end.
pub fn run_as_administrator(
    program: &OsStr,
    with: &str,
    owner: Option<isize>,
) -> Result<u32, NotRun> {
    let (program, with) = (HSTRING::from(program), HSTRING::from(with));
    let mut of = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_NO_CONSOLE,
        hwnd: HWND(owner.unwrap_or_default() as *mut _),
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(program.as_ptr()),
        lpParameters: windows::core::PCWSTR(with.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: all it names outlives the call.
    if let Err(e) = unsafe { ShellExecuteExW(&mut of) } {
        return Err(match e.code() == ERROR_CANCELLED.to_hresult() {
            true => NotRun::Refused,
            false => NotRun::Failed,
        });
    }
    if of.hProcess.is_invalid() {
        return Err(NotRun::Unheard);
    }
    let mut code = 0;
    // SAFETY: the process is this one's to wait for and to close.
    unsafe {
        let waited = WaitForSingleObject(of.hProcess, INFINITE);
        let read = GetExitCodeProcess(of.hProcess, &mut code);
        let _ = CloseHandle(of.hProcess);
        match waited == WAIT_OBJECT_0 && read.is_ok() {
            true => Ok(code),
            false => Err(NotRun::Unheard),
        }
    }
}

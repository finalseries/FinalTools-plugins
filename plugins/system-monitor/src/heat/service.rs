//! The service. It says the temperature once a second to whoever listens, and hears nothing: its pipe goes one way. It
//! begins when a window of the plug-in asks Windows for it and ends by itself soon after the last one is gone.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::{BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Services::*;

use super::driver::Driver;
use super::{sensor, sys, Said, LONG, PIPE, SERVICE};
use crate::{facts, flows};

/// How many can listen at once: each person who is signed in has one window.
pub(crate) const LISTENERS: u32 = 4;
const EVERY: Duration = Duration::from_secs(1);
/// How long it stays with nobody there.
const ALONE: Duration = Duration::from_secs(10);
/// The system may do all with the pipe, and people who are signed in at this computer may only read.
const WHO: &str = "D:P(A;;GA;;;SY)(A;;GR;;;IU)";

static STATUS: AtomicIsize = AtomicIsize::new(0);
static ENDS: AtomicBool = AtomicBool::new(false);

/// Until it ends. Only Windows can start it as a service: started by a person it does nothing.
pub fn run() -> bool {
    let mut name: Vec<u16> = SERVICE.encode_utf16().chain([0]).collect();
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the table and the name in it outlive the call, which returns when the service has stopped.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.is_ok()
}

fn say(state: SERVICE_STATUS_CURRENT_STATE, failed: bool) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: match state {
            SERVICE_RUNNING => SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
            _ => 0,
        },
        dwWin32ExitCode: u32::from(failed),
        ..Default::default()
    };
    let handle = SERVICE_STATUS_HANDLE(STATUS.load(Ordering::Acquire) as *mut _);
    // SAFETY: the handle is the one Windows gave, which is never closed.
    let _ = unsafe { SetServiceStatus(handle, &status) };
}

/// The only things it does when told to: to end.
unsafe extern "system" fn told(
    what: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    match what {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            ENDS.store(true, Ordering::Release);
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

unsafe extern "system" fn main(_: u32, _: *mut PWSTR) {
    // SAFETY: the name outlives the call, and the function is there as long as the process.
    let handle =
        unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(SERVICE), Some(told), None) };
    let Ok(handle) = handle else {
        return;
    };
    STATUS.store(handle.0 as isize, Ordering::Release);
    say(SERVICE_START_PENDING, false);
    match serve(|| say(SERVICE_RUNNING, false)) {
        Ok(()) => say(SERVICE_STOPPED, false),
        Err(_) => say(SERVICE_STOPPED, true),
    }
}

/// One end of the pipe, for one listener after the other.
pub(crate) struct End(OwnedHandle);

impl End {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// All of them, before anybody is told that there are any. If somebody else has one of this name already, none.
    pub(crate) fn all(name: &str, who: &str) -> windows::core::Result<Vec<End>> {
        let mut rights = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a text and a place that outlive the call. What it makes is kept as long as the process, once.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(who),
                SDDL_REVISION_1,
                &mut rights,
                None,
            )?;
        }
        let of = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: rights.0,
            bInheritHandle: BOOL(0),
        };
        let one = |n: u32| {
            let first = match n {
                0 => PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                _ => PIPE_ACCESS_OUTBOUND,
            };
            let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            // SAFETY: the name and the rights outlive the call.
            let handle = unsafe {
                CreateNamedPipeW(
                    &HSTRING::from(name),
                    first,
                    kind,
                    LISTENERS,
                    64,
                    0,
                    0,
                    Some(&of),
                )
            };
            match handle.is_invalid() {
                true => Err(windows::core::Error::from_thread()),
                // SAFETY: it was opened just now and is nobody else's.
                false => Ok(End(unsafe { OwnedHandle::from_raw_handle(handle.0) })),
            }
        };
        (0..LISTENERS).map(one).collect()
    }

    pub(crate) fn waits(&self) -> bool {
        // SAFETY: the pipe is open.
        match unsafe { ConnectNamedPipe(self.handle(), None) } {
            Ok(()) => true,
            Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
        }
    }

    pub(crate) fn says(&self, what: &[u8]) -> bool {
        let mut long = 0;
        // SAFETY: the pipe is open, and the text and the place outlive the call.
        unsafe { WriteFile(self.handle(), Some(what), Some(&mut long), None) }.is_ok()
            && long as usize == what.len()
    }

    pub(crate) fn leaves(&self) {
        // SAFETY: the pipe is open.
        let _ = unsafe { DisconnectNamedPipe(self.handle()) };
    }
}

/// Asked once a second, however many listen.
struct Measured {
    driver: Option<Driver>,
    /// As it is said, with when that was.
    last: Option<(Instant, [u8; LONG])>,
}

impl Measured {
    fn now(&mut self) -> [u8; LONG] {
        if let Some((at, said)) = self.last {
            if at.elapsed() < EVERY - Duration::from_millis(100) {
                return said;
            }
        }
        let said = match self
            .driver
            .take()
            .map_or_else(|| Driver::open(sensor::model()), Ok)
        {
            Ok(driver) => {
                let said = driver.temperature();
                // One that does not answer is opened anew.
                self.driver = (said != Said::NoDriver).then_some(driver);
                said
            }
            Err(why) => why,
        };
        let said = said.written(sys::ticks());
        self.last = Some((Instant::now(), said));
        said
    }
}

fn serve(is_there: impl FnOnce()) -> windows::core::Result<()> {
    let ends = End::all(PIPE, WHO)?;
    let measured = Arc::new(Mutex::new(Measured {
        driver: None,
        last: None,
    }));
    let listeners = Arc::new(AtomicUsize::new(0));
    for end in ends {
        let (measured, listeners) = (measured.clone(), listeners.clone());
        std::thread::spawn(move || loop {
            if end.waits() {
                listeners.fetch_add(1, Ordering::AcqRel);
                loop {
                    let said = measured
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .now();
                    if !end.says(&said) {
                        break;
                    }
                    std::thread::sleep(EVERY);
                }
                listeners.fetch_sub(1, Ordering::AcqRel);
            } else {
                std::thread::sleep(EVERY);
            }
            end.leaves();
        });
    }
    let traffic = flows::service::listen(flows::PIPE, WHO, flows::SESSION, listeners.clone())?;
    facts::service::listen(facts::PIPE, WHO, listeners.clone())?;
    is_there();
    let mut last = Instant::now();
    while !ENDS.load(Ordering::Acquire) && last.elapsed() < ALONE {
        std::thread::sleep(Duration::from_millis(200));
        if listeners.load(Ordering::Acquire) > 0 {
            last = Instant::now();
        }
    }
    traffic.end();
    // Free before it is said to be over, and not opened again: the threads end only with the process.
    let mut measured = measured.lock().unwrap_or_else(PoisonError::into_inner);
    measured.driver = None;
    std::mem::forget(measured);
    Ok(())
}

//! Starts or stops one service, and waits for it. With the right to that, to see how it is, and no other.

use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Services::*;

use super::Outcome;

/// Windows itself gives one that starts this long to say anything at all.
const LIMIT: Duration = Duration::from_secs(30);

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by this, and closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn open(name: &[u16], right: u32) -> windows::core::Result<Handle> {
    // SAFETY: names that outlive the calls; what is opened is closed by `Handle`.
    unsafe {
        let manager = Handle(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let rights = right | SERVICE_QUERY_STATUS;
        OpenServiceW(manager.0, &HSTRING::from_wide(name), rights).map(Handle)
    }
}

fn status(of: &Handle) -> windows::core::Result<SERVICE_STATUS> {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the service is open, and the place outlives the call.
    unsafe { QueryServiceStatus(of.0, &mut status) }?;
    Ok(status)
}

/// Until it is at rest, one way or the other. None when it takes longer than that.
fn rest(of: &Handle) -> windows::core::Result<Option<SERVICE_STATUS>> {
    let since = Instant::now();
    loop {
        let now = status(of)?;
        let is_on_its_way = matches!(
            now.dwCurrentState,
            SERVICE_START_PENDING
                | SERVICE_STOP_PENDING
                | SERVICE_CONTINUE_PENDING
                | SERVICE_PAUSE_PENDING
        );
        if !is_on_its_way {
            return Ok(Some(now));
        }
        if since.elapsed() > LIMIT {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn started(now: Option<SERVICE_STATUS>) -> Outcome {
    match now {
        None => Outcome::StillAtIt,
        Some(now) if now.dwCurrentState != SERVICE_STOPPED => Outcome::Done,
        Some(now) => match now.dwWin32ExitCode {
            0 => Outcome::Ended,
            why => Outcome::Failed(why),
        },
    }
}

pub fn start(name: &[u16]) -> Outcome {
    let does = || {
        let service = open(name, SERVICE_START)?;
        // SAFETY: the service is open.
        match unsafe { StartServiceW(service.0, None) } {
            Err(e) if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Err(e),
            _ => rest(&service),
        }
    };
    does().map_or_else(Outcome::from, started)
}

/// Only this one: where others need it Windows says so, and it is left as it is.
pub fn stop(name: &[u16]) -> Outcome {
    let does = || {
        let service = open(name, SERVICE_STOP)?;
        let mut last = SERVICE_STATUS::default();
        // SAFETY: the service is open, and the place outlives the call.
        match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut last) } {
            Err(e) if e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Err(e),
            _ => rest(&service),
        }
    };
    match does() {
        Ok(Some(now)) if now.dwCurrentState == SERVICE_STOPPED => Outcome::Done,
        // It was told to, and has not begun to.
        Ok(_) => Outcome::StillAtIt,
        Err(why) => why.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;

    #[test]
    fn what_became_of_it_is_told_apart() {
        let of = |state, code| {
            Some(SERVICE_STATUS {
                dwCurrentState: state,
                dwWin32ExitCode: code,
                ..Default::default()
            })
        };
        assert_eq!(started(of(SERVICE_RUNNING, 0)), Outcome::Done);
        assert_eq!(started(of(SERVICE_STOPPED, 0)), Outcome::Ended);
        assert_eq!(started(of(SERVICE_STOPPED, 1068)), Outcome::Failed(1068));
        assert_eq!(started(None), Outcome::StillAtIt);
    }

    #[test]
    fn one_that_is_not_there_is_neither_started_nor_stopped() {
        let none: Vec<u16> = "there is no such service".encode_utf16().collect();
        let gone = Outcome::Failed(ERROR_SERVICE_DOES_NOT_EXIST.0);
        assert_eq!(start(&none), gone);
        assert_eq!(stop(&none), gone);
    }
}

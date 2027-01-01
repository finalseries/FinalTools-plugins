//! What the values are read with. All calls into Windows for them are here, and those that a disk, another process or a
//! card could be harmed by are each in one place that allows no others: [`device`], [`process`] and [`card`]. What ends a
//! process is in [`end`], and nowhere else.

pub mod card;
pub mod chip;
pub mod computer;
pub mod device;
pub mod end;
pub mod file;
pub mod list;
pub mod network;
pub mod plug;
pub mod process;
pub mod title;

use std::time::Instant;

use windows::core::{Free, HRESULT};
use windows::Win32::Foundation::*;
use windows::Win32::System::WindowsProgramming::{QueryInterruptTime, QueryUnbiasedInterruptTime};

use super::rate::{Moment, Taken};
use crate::source::Lack;

/// Closed when it is dropped.
pub struct Owned(pub(super) HANDLE);

// SAFETY: a handle is the process's and not a thread's.
unsafe impl Send for Owned {}
// SAFETY: as above; nothing is changed through a shared one.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        unsafe { self.0.free() };
    }
}

pub fn now() -> Moment {
    let mut awake = 0;
    // SAFETY: a place that outlives the call, and a call by value.
    let slept = unsafe {
        let all = QueryInterruptTime();
        let known = QueryUnbiasedInterruptTime(&mut awake).as_bool();
        // Read later it may be a little more than all.
        if known {
            all.saturating_sub(awake)
        } else {
            0
        }
    };
    Moment {
        at: Instant::now(),
        slept,
    }
}

/// What `read` gives, and when that was.
pub fn taken<T>(read: impl FnOnce() -> T) -> (T, Taken) {
    let from = now();
    let read = read();
    (read, Taken { from, to: now() })
}

/// What a refusal means depends on who asked (SM-REQ-323).
pub fn refused() -> Lack {
    match crate::system::is_elevated() {
        true => Lack::Denied,
        false => Lack::Administrator,
    }
}

/// Why Windows did not do it. What cannot be told for sure is unknown.
pub fn lack(code: HRESULT) -> Lack {
    let is = |error: WIN32_ERROR| code == error.to_hresult();
    if is(ERROR_ACCESS_DENIED) {
        refused()
    } else if is(ERROR_NOT_SUPPORTED) || is(ERROR_INVALID_FUNCTION) {
        Lack::NotProvided
    } else {
        Lack::Unknown
    }
}

pub fn lack_of(status: NTSTATUS) -> Lack {
    match status {
        STATUS_ACCESS_DENIED => refused(),
        STATUS_NOT_SUPPORTED | STATUS_NOT_IMPLEMENTED | STATUS_INVALID_INFO_CLASS => {
            Lack::NotProvided
        }
        _ => Lack::Unknown,
    }
}

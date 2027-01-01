//! The one place in the program that asks for the right to end a process, and that ends one (05). It takes no number: all
//! of it is done to a process that is held already, and nothing here finds one.

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

use super::process::Process;
use super::{lack, Owned};
use crate::source::Lack;

/// The right to end one process, once. It says nothing about whether that may be done: whoever asks for it has looked
/// ([`crate::stop::guard`]).
pub struct Right(Owned);

/// What came of asking Windows to end one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Windows took it. That the process has stopped is another matter.
    Taken,
    /// Windows would stop with it: it was not asked.
    Critical,
    /// It cannot be told whether Windows would: it was not asked either.
    Unsure(Lack),
    Refused(Lack),
}

impl Right {
    /// Windows gives rights by the number. That is the held one's own, and as long as it is held no other gets it; and that
    /// both are one process is looked at all the same.
    pub fn over(held: &Process) -> Result<Right, Lack> {
        let pid = held.id()?;
        #[cfg(feature = "trial")]
        crate::trial::rights(pid, PROCESS_TERMINATE.0);
        // SAFETY: calls by value; the handle is closed by `Owned`.
        unsafe {
            let right = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| lack(e.code()))?;
            let right = Owned(right);
            match CompareObjectHandles(held.handle(), right.0).as_bool() {
                true => Ok(Right(right)),
                false => Err(Lack::Unreasonable),
            }
        }
    }

    /// Looks once more whether Windows would stop with it, and has it ended right after. Windows has no way to do both in
    /// one; there is nothing between them.
    pub fn end(self, held: &Process) -> Asked {
        #[cfg(feature = "trial")]
        if let Some(asked) = held.id().ok().and_then(crate::trial::ends) {
            return asked;
        }
        let mut critical = windows::core::BOOL(0);
        // SAFETY: both handles live, and the place outlives the call.
        let asked = unsafe {
            match IsProcessCritical(held.handle(), &mut critical) {
                Err(e) => Asked::Unsure(lack(e.code())),
                Ok(()) if critical.as_bool() => Asked::Critical,
                Ok(()) => match TerminateProcess(self.0 .0, 1) {
                    Ok(()) => Asked::Taken,
                    Err(e) => Asked::Refused(lack(e.code())),
                },
            }
        };
        #[cfg(feature = "trial")]
        if let Ok(pid) = held.id() {
            return crate::trial::ended(pid, asked);
        }
        asked
    }
}

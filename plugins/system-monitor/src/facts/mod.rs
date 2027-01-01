//! What Windows says of a process only to somebody with more rights than the person has, as the service tells it: where its
//! program is, for whom it acts, and with what rights (SPEC-ADAPTATIONS.md C20).
//!
//! Its command line is not among them. There may be passwords in it, and everybody who is signed in can listen to the
//! service: Windows keeps it from them, and so does this.

pub mod client;
pub mod service;
pub mod wire;

use crate::metrics::sys::process::{Account, NotOpen, Process, Rights};
use crate::source::Lack;

pub const PIPE: &str = r"\\.\pipe\FinalTools.SystemMonitor.Facts";

/// The number of a process and when it began: no other has both.
pub type Whose = (u32, u64);

/// None of it is ever another for the same process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// By the name of the volume's device.
    pub path: Result<Vec<u16>, Lack>,
    pub account: Result<Account, Lack>,
    /// The number of its level.
    pub integrity: Result<u32, Lack>,
    pub critical: Result<bool, Lack>,
}

impl Facts {
    /// None of one that is gone, or is another by now.
    fn ask((pid, created): Whose) -> Option<Facts> {
        let process = match Process::open(pid, Rights::Look) {
            Ok(process) => process,
            Err(NotOpen::Gone) => return None,
            Err(NotOpen::Lack(lack)) => return Some(Facts::lacking(lack)),
        };
        match process.created() {
            Ok(own) if own == created => {}
            Ok(_) => return None,
            Err(lack) => return Some(Facts::lacking(lack)),
        }
        let token = process.token();
        let token = token.as_ref().map_err(|lack| *lack);
        Some(Facts {
            path: process.path(),
            account: token.and_then(|t| t.account()),
            integrity: token.and_then(|t| t.integrity()),
            critical: process.is_critical(),
        })
    }

    fn lacking(lack: Lack) -> Facts {
        Facts {
            path: Err(lack),
            account: Err(lack),
            integrity: Err(lack),
            critical: Err(lack),
        }
    }
}

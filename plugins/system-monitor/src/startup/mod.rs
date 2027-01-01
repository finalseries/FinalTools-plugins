//! What Windows starts when the person signs in (07): where it is written, whether it is switched on, and which of it this
//! program has switched off. Nothing here adds, removes or rewrites what is started: [`change`] has the one thing that is
//! ever written, and that is the switch.

pub mod change;
pub mod command;
pub mod digest;
pub mod hub;
pub mod item;
pub mod left;
pub mod link;
pub mod records;
pub mod switch;
#[allow(unsafe_code)]
pub mod sys;
pub mod table;
pub mod tasks;

use std::sync::Arc;

use crate::metrics::sys::file::NotRead;

/// A place Windows takes them from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    UserRun,
    UserFolder,
    MachineRun,
    /// Of programs of 32 bits.
    MachineRun32,
    MachineFolder,
    /// What packaged programs say of themselves.
    Tasks,
}

impl Origin {
    pub const ALL: [Origin; 6] = [
        Origin::UserRun,
        Origin::UserFolder,
        Origin::MachineRun,
        Origin::MachineRun32,
        Origin::MachineFolder,
        Origin::Tasks,
    ];

    /// Those this program can switch. All others are for every account of the computer, or are switched by the program
    /// itself (SM-REQ-727, C9).
    pub const OWN: [Origin; 2] = [Origin::UserRun, Origin::UserFolder];

    pub fn is_own(self) -> bool {
        Origin::OWN.contains(&self)
    }

    pub fn is_machine(self) -> bool {
        matches!(
            self,
            Origin::MachineRun | Origin::MachineRun32 | Origin::MachineFolder
        )
    }

    pub fn is_folder(self) -> bool {
        matches!(self, Origin::UserFolder | Origin::MachineFolder)
    }

    /// The place of that name.
    pub fn of(key: &str) -> Option<Origin> {
        Origin::ALL.into_iter().find(|of| of.key() == key)
    }

    /// Its name in files, in the log and among the controls.
    pub fn key(self) -> &'static str {
        match self {
            Origin::UserRun => "user-run",
            Origin::UserFolder => "user-folder",
            Origin::MachineRun => "machine-run",
            Origin::MachineRun32 => "machine-run-32",
            Origin::MachineFolder => "machine-folder",
            Origin::Tasks => "package",
        }
    }
}

/// Which one it is: two of one name in two places are two (SM-REQ-705).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub origin: Origin,
    /// As it is written, whatever is in it. Of a packaged program, that of its family and of the task.
    pub name: Arc<[u16]>,
}

impl Key {
    pub fn new(origin: Origin, name: &[u16]) -> Key {
        Key {
            origin,
            name: name.into(),
        }
    }

    /// Whether the two are one for Windows, which does not tell large letters from small ones.
    pub fn is(&self, other: &Key) -> bool {
        let is_long = self.origin == other.origin && self.name.len() == other.name.len();
        is_long
            && (self.name == other.name || sys::caseless(&self.name) == sys::caseless(&other.name))
    }
}

/// What is started, as far as it tells whether it is still the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A value of the registry: its type, and its content to the last byte.
    Value(u32, Arc<[u8]>),
    /// The digest of a file's content, or why that was not read.
    File(Result<[u8; 32], NotRead>),
    /// It was not looked at, as nothing of it can be switched here, or is longer than what is read.
    Unknown,
}

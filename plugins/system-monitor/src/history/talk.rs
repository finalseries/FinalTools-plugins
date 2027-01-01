//! What the window and the keeper of the history say to each other. The keeper is in the other process, which is there as long
//! as the window is: so there is one that writes, whatever is open ([`crate::between`]).

use serde::{Deserialize, Serialize};

use super::shelf::{Original, Stretch, Weighed};
use crate::originals::{Failure, NotCleared};

/// What the settings say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// None when they cannot be read, or do not say it.
    pub on: Option<bool>,
    /// How many minutes stay. None when that is not what the person chose (SM-REQ-1028).
    pub keep: Option<u32>,
}

/// What the person is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// The oldest that are more than so many minutes, or than there is room for.
    Over(u32),
    All,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Plan(Plan),
    /// Somebody looks at it. `again`: also when it is known already how it is.
    Look {
        again: bool,
    },
    /// Which would go. None goes by itself until that is answered (SM-REQ-1028).
    Hold(u64, What),
    /// They do not go.
    Release,
    /// They go. With the range the person has chosen by that.
    Delete(u64, Option<u32>),
    /// One that is locked is put aside, and another begins. With the originals that the person agreed to lose for it.
    Restart(u64, Vec<String>),
    ClearOriginals(u64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Told {
    Now(Box<Now>),
    /// To [`Ask::Hold`]. None when none would go.
    Held(u64, Result<Option<Held>, Fault>),
    Done(u64, Result<Done, Fault>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub what: What,
    /// With those that wait to be written.
    pub stretch: Stretch,
    /// So many stay.
    pub stays: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Done {
    Deleted {
        gone: u64,
        stay: u64,
    },
    /// And why one that was to go for it is left.
    Restarted(Original, Option<Failure>),
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fault {
    /// It is not any more as it was when the person was asked.
    Changed,
    Locked,
    /// It cannot be read for now.
    Busy(Failure),
    /// Of those that were to go so many are left.
    Left(u64, Failure),
    /// It could not be put aside.
    NotKept(Failure),
    Originals(NotCleared),
}

/// How it is with the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// Nobody has looked yet.
    #[default]
    Unread,
    Ready,
    Busy(Failure),
    /// Damaged, or of a version that is not known (SM-REQ-1039).
    Broken,
    Newer,
}

impl Place {
    pub fn is_locked(self) -> bool {
        matches!(self, Place::Broken | Place::Newer)
    }
}

/// Why nothing is recorded now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stop {
    Off,
    /// The settings do not say whether it is on.
    Settings,
    Locked,
    Busy(Failure),
    /// There is no room in what it may take, and none goes for it.
    Full,
    Failed(Failure),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    pub place: Place,
    pub stop: Option<Stop>,
    /// All that are written.
    pub all: Option<Stretch>,
    /// So many wait until somebody else uses the disk.
    pub waiting: u32,
    pub weighed: Weighed,
    /// None when Windows does not say.
    pub originals: Option<Vec<Original>>,
    /// Another number whenever something was written or went.
    pub version: u64,
}

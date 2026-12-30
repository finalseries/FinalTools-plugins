//! The history (10): what the computer did in each minute, kept on the disk so that the person can look back. It is off until
//! they switch it on, and it is a thing apart from the curves of 06, which are never written.
//!
//! [`minute`] makes a minute of what is read, [`segment`] is the form of sixty of them on the disk, [`shelf`] is the folder
//! with all of them, and [`keeper`] is the one thread that writes there. [`view`] is what the window reads, which never writes.

pub mod device;
pub mod keeper;
pub mod minute;
pub mod recording;
pub mod said;
pub mod segment;
pub mod shelf;
pub mod talk;
pub mod track;
pub mod view;

use std::sync::Arc;

use crate::metrics::computer::Charge;
use crate::metrics::outside::Outside;
use crate::source::Lack;

/// The folder it is in.
pub const FOLDER: &str = "history";
/// So much of it there is at most, in bytes on the disk (SM-REQ-1025).
pub const SPACE: u64 = 200_000_000;
/// So many may go by themselves at once (SM-REQ-1026), and so many wait for a disk that is left alone (SM-EDGE-1006).
pub const BY_ITSELF: u64 = 60;
pub const WAITING: usize = 60;
/// Of each kind of the busiest programs.
pub const BUSIEST: usize = 5;

/// Why there is nothing. There is no other reason, and none is a guess (SM-REQ-1014).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[repr(u8)]
pub enum Gap {
    NotRunning = 1,
    Off = 2,
    Slept = 3,
    DeviceAsleep = 4,
    Unavailable = 5,
    NotSaved = 6,
    Settings = 7,
    Locked = 8,
    Unknown = 9,
    /// Of a device: none that is certainly this one was there.
    Absent = 10,
}

impl Gap {
    const ALL: [Gap; 10] = [
        Gap::NotRunning,
        Gap::Off,
        Gap::Slept,
        Gap::DeviceAsleep,
        Gap::Unavailable,
        Gap::NotSaved,
        Gap::Settings,
        Gap::Locked,
        Gap::Unknown,
        Gap::Absent,
    ];

    fn of(code: u8) -> Option<Gap> {
        Gap::ALL.into_iter().find(|g| *g as u8 == code)
    }
}

impl From<Lack> for Gap {
    fn from(lack: Lack) -> Gap {
        match lack {
            Lack::Asleep => Gap::DeviceAsleep,
            _ => Gap::Unavailable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Kind {
    /// From 0 to 1.
    Processors = 1,
    /// In bytes. With it goes how much there is.
    Memory = 2,
    /// How much of the time it is at work, and the bytes a second that are read and written.
    Disk = 3,
    /// Of all interfaces that are hardware, received and sent. With it goes whether some of them are missing in it.
    Total = 4,
    Network = 5,
    /// How much of it is used, and its own memory that is.
    Card = 6,
    /// From 0 to 1. With it goes its state.
    Battery = 7,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Processors,
        Kind::Memory,
        Kind::Disk,
        Kind::Total,
        Kind::Network,
        Kind::Card,
        Kind::Battery,
    ];

    pub const fn lines(self) -> usize {
        match self {
            Kind::Processors | Kind::Memory | Kind::Battery => 1,
            Kind::Disk => 3,
            Kind::Total | Kind::Network | Kind::Card => 2,
        }
    }

    /// Whether there is one number more of each minute, which is no average.
    pub const fn has_more(self) -> bool {
        matches!(self, Kind::Memory | Kind::Total | Kind::Battery)
    }
}

/// What makes it the same one: its kind, and for a device a number that says nothing else about it (SM-REQ-1012).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub kind: Kind,
    pub id: u64,
}

impl Key {
    pub const fn only(kind: Kind) -> Key {
        Key { kind, id: 0 }
    }
}

/// None when it could not be made sure that no name of the person's is in it, or when it has none.
pub type Name = Option<Arc<Outside>>;

/// One line in one minute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cell {
    Value {
        average: f32,
        most: f32,
        /// So many seconds of the minute there was a value.
        seconds: u8,
    },
    Gap(Gap),
}

/// The state of a battery at the end of a minute, as the number that goes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charging {
    /// None when it was not known.
    pub charge: Option<Charge>,
    /// It was another in the same minute.
    pub changed: bool,
}

impl Charging {
    const STATES: [Charge; 3] = [Charge::Charging, Charge::OnBattery, Charge::PluggedIn];

    pub fn number(self) -> u64 {
        let place = Self::STATES.iter().position(|s| Some(*s) == self.charge);
        place.map_or(0, |n| n as u64 + 1) | u64::from(self.changed) << 8
    }

    pub fn of(number: u64) -> Charging {
        let place = (number as usize & 0xff).checked_sub(1);
        Charging {
            charge: place.and_then(|n| Self::STATES.get(n)).copied(),
            changed: number >> 8 & 1 == 1,
        }
    }
}

/// When a minute was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    /// When it began by the clock of then, in milliseconds since 1970. Nothing is decided by it (SM-REQ-1024).
    pub at: i64,
    /// Which one of the program's run it was, by the time that passed, and which run.
    pub minute: u32,
    pub run: u32,
    /// Which start of Windows.
    pub boot: u64,
    /// So many seconds of it there are. Less than 60 only of the last of a run, or when it was switched off.
    pub seconds: u8,
    /// Why there is nothing between the one before and this. None when nothing is missing.
    pub before: Option<Gap>,
}

/// A program that was among the busiest. Good to look at, and never to do anything to (SM-REQ-1009).
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub pid: u32,
    /// In 100 ns since 1601.
    pub created: u64,
    /// Which start of Windows.
    pub boot: u64,
    pub name: Name,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Busy {
    /// Its place among the programs it is told with.
    pub program: u16,
    pub average: f32,
    pub seconds: u8,
}

/// The busiest of a minute by one measure, the busiest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Top {
    pub all: Vec<Busy>,
    /// Of so many there was no value in all of the minute.
    pub uncounted: u16,
}

/// By the processor, by memory, and by what is read and written.
pub const MEASURES: usize = 3;

/// All of one minute.
#[derive(Clone, Debug, PartialEq)]
pub struct Minute {
    pub time: Time,
    pub items: Vec<Part>,
    pub programs: Vec<Program>,
    pub tops: [Top; MEASURES],
}

/// One item in one minute.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: Key,
    pub name: Name,
    /// As many as [`Kind::lines`].
    pub cells: Vec<Cell>,
    pub more: u64,
}

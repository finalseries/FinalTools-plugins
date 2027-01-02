//! How things are: what the one process decides ([`crate::resident::life`]), and what the window and the icon say of it.

use serde::{Deserialize, Serialize};

use crate::stats::day::Counts;
use crate::store::Failure;

/// Whether anything is recorded. There are four, and each has a mark of its own (AS-REQ-109).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// The person has not agreed to it.
    #[default]
    NotStarted,
    Recording,
    Paused,
    /// The person wants it recorded, and it cannot be done now.
    Unable,
}

impl State {
    pub const ALL: [State; 4] = [
        State::NotStarted,
        State::Recording,
        State::Paused,
        State::Unable,
    ];
}

/// Something the person is to know of. It stays until it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Problem {
    /// A later version of this program wrote what was recorded (AS-EDGE-206).
    StatsLater,
    /// It cannot be read, or not all of it is as it was written (AS-REQ-218).
    StatsDamaged,
    /// There was something, and it is not there (AS-EDGE-208).
    StatsMissing,
    /// What an earlier version wrote could not be made one of this (AS-REQ-221).
    StatsNotConverted,
    /// Another program has it, and has had it for long.
    StatsBusy,
    /// Somebody removed or changed it while this runs (AS-EDGE-207).
    StatsChanged,
    /// Whether the person had paused it could not be read (AS-EDGE-110).
    StateUnread,
    /// Windows refuses to tell what is done with it (AS-REQ-321). All else is recorded on.
    NoKeyboard,
    NoMouse,
    /// Whether it is paused could not be kept (AS-EDGE-111).
    StateNotSaved,
    /// What was counted could not be saved, and waits here (AS-REQ-211).
    StatsNotSaved,
    /// What the computer shows for the time may be wrong (AS-REQ-216).
    ClockDoubt,
    /// What is recorded, and until when, could not be kept (AS-REQ-114).
    NotSaved,
    /// For days no copy could be made (AS-REQ-223).
    NoCopies,
    SettingsUnread,
    SettingsNotSaved,
    /// There is no icon in the taskbar, and has not been for so long that the window takes its place (AS-EDGE-107).
    NoIcon,
}

impl Problem {
    pub const ALL: [Problem; 17] = [
        Problem::StatsLater,
        Problem::StatsDamaged,
        Problem::StatsMissing,
        Problem::StatsNotConverted,
        Problem::StatsBusy,
        Problem::StatsChanged,
        Problem::StateUnread,
        Problem::NoKeyboard,
        Problem::NoMouse,
        Problem::StateNotSaved,
        Problem::StatsNotSaved,
        Problem::ClockDoubt,
        Problem::NotSaved,
        Problem::NoCopies,
        Problem::SettingsUnread,
        Problem::SettingsNotSaved,
        Problem::NoIcon,
    ];

    /// Whether the icon has the mark for it, and the person is told of it once (AS-REQ-114). The others are only said in the
    /// window: nothing of what is recorded hangs on them.
    pub fn needs_attention(self) -> bool {
        !matches!(
            self,
            Problem::SettingsUnread | Problem::SettingsNotSaved | Problem::NoIcon
        )
    }

    /// Whether it is one of what was recorded, of which [`crate::resident::book`] says whether it is there.
    pub fn is_of_stats(self) -> bool {
        self.stops_recording()
            || matches!(
                self,
                Problem::StatsChanged
                    | Problem::StatsNotSaved
                    | Problem::ClockDoubt
                    | Problem::NoCopies
            )
    }

    /// Whether nothing can be recorded as long as there is this.
    pub fn stops_recording(self) -> bool {
        matches!(
            self,
            Problem::StatsLater
                | Problem::StatsDamaged
                | Problem::StatsMissing
                | Problem::StatsNotConverted
                | Problem::StatsBusy
        )
    }

    /// For the log and the information for a report. 2 was one that is no more.
    pub fn code(self) -> u32 {
        match self {
            Problem::StateUnread => 1,
            Problem::StateNotSaved => 3,
            Problem::NotSaved => 4,
            Problem::SettingsUnread => 5,
            Problem::SettingsNotSaved => 6,
            Problem::NoIcon => 7,
            Problem::StatsLater => 8,
            Problem::StatsDamaged => 9,
            Problem::StatsMissing => 10,
            Problem::StatsNotConverted => 11,
            Problem::StatsBusy => 12,
            Problem::StatsChanged => 13,
            Problem::StatsNotSaved => 14,
            Problem::ClockDoubt => 15,
            Problem::NoCopies => 16,
            Problem::NoKeyboard => 17,
            Problem::NoMouse => 18,
        }
    }
}

/// How the program ended the last time, when that was not as it should be (AS-REQ-129).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Broken {
    /// Milliseconds since 1970: until when all is known to have been kept, if that could be read, and when it was started again.
    pub from: Option<i64>,
    pub to: i64,
    /// It was recording.
    pub recorded: bool,
}

/// From when to when, in milliseconds since 1970, and without the seconds.
pub type Span = (i64, i64);

/// Since when something is not saved, in milliseconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Since {
    /// Of all but the single keys, which are saved within a minute where that is possible.
    pub totals: Option<i64>,
    /// Of anything.
    pub any: Option<i64>,
}

/// A copy that can take the place of what cannot be used, and what there is in it (AS-REQ-219).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub number: u64,
    /// In milliseconds since 1970.
    pub made: i64,
    pub days: u64,
    pub keys: u64,
    pub clicks: u64,
    /// In seconds.
    pub used: u64,
}

/// What the person can choose where what was recorded cannot be used (AS-REQ-218).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The newest first. Without one that is whole there is none to choose (AS-EDGE-209).
    pub copies: Vec<Copied>,
    /// What was chosen last could not be done, and all is as it was.
    pub failed: bool,
}

/// How it is with what was recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub problems: Vec<Problem>,
    /// There is something, or was.
    pub had: bool,
    /// Something was saved since the program was started.
    pub saved: bool,
    /// Since when something could not be saved, and why.
    pub unsaved: Option<i64>,
    pub why: Option<Failure>,
    pub choice: Option<Choice>,
    /// Under which name what was there before the last choice is kept, until the person has read it.
    pub kept: Option<String>,
}

/// What was counted today, with what is not saved yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Today {
    pub counts: Counts,
    /// In how many minutes Windows did not tell what was done with it (AS-REQ-320).
    pub no_keyboard: u64,
    pub no_mouse: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub appearance: Appearance,
    /// To start with FinalTools, without a window (C2).
    pub with_host: bool,
}

/// All of it, as the window is told.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    pub state: State,
    /// The person has not answered the page that says what will be recorded.
    pub welcome: bool,
    /// The most pressing first.
    pub problems: Vec<Problem>,
    pub broken: Option<Broken>,
    /// From when to when something was not saved the last time (AS-EDGE-203).
    pub lost: Option<Span>,
    pub stats: Stats,
    /// None as long as it is not known, or cannot be.
    pub today: Option<Box<Today>>,
    /// The person wants to end it, and that would be lost: they are asked (AS-REQ-213).
    pub leaves: Option<Span>,
    /// Whether FinalTools keeps the program running without a window. None when this FinalTools cannot.
    pub stays: Option<bool>,
    /// It was asked to, and has not answered yet.
    pub asks: bool,
    pub settings: Settings,
}

impl Now {
    pub fn needs_attention(&self) -> bool {
        self.problems.iter().any(|p| p.needs_attention())
    }

    /// Whether the program goes on when its window is closed. Nobody who has not agreed has it running unseen (C4).
    pub fn outlives_window(&self) -> bool {
        self.state != State::NotStarted && self.stays == Some(true)
    }
}

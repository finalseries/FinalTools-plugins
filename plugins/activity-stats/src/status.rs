//! How things are: what the one process decides ([`crate::resident::life`]), and what the window and the icon say of it.

use serde::{Deserialize, Serialize};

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
    /// Whether the person had paused it could not be read (AS-EDGE-110).
    StateUnread,
    /// There is nothing that what is recorded could come from.
    NoInput,
    /// Whether it is paused could not be kept (AS-EDGE-111).
    StateNotSaved,
    /// What is recorded, and until when, could not be kept (AS-REQ-114).
    NotSaved,
    SettingsUnread,
    SettingsNotSaved,
    /// There is no icon in the taskbar, and has not been for so long that the window takes its place (AS-EDGE-107).
    NoIcon,
}

impl Problem {
    pub const ALL: [Problem; 7] = [
        Problem::StateUnread,
        Problem::NoInput,
        Problem::StateNotSaved,
        Problem::NotSaved,
        Problem::SettingsUnread,
        Problem::SettingsNotSaved,
        Problem::NoIcon,
    ];

    /// Whether the icon has the mark for it, and the person is told of it once (AS-REQ-114). The others are only said in the
    /// window: nothing of what is recorded hangs on them.
    pub fn needs_attention(self) -> bool {
        match self {
            Problem::StateUnread
            | Problem::NoInput
            | Problem::StateNotSaved
            | Problem::NotSaved => true,
            Problem::SettingsUnread | Problem::SettingsNotSaved | Problem::NoIcon => false,
        }
    }

    /// For the log and the information for a report.
    pub fn code(self) -> u32 {
        self as u32 + 1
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

//! What the process that stays and the one with the windows say to each other: one JSON value a line. The first sends what is
//! to be seen, whole, whenever that changes; the second what the person did. Neither keeps anything the other has to know.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::both::Both;

/// To the windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Show {
    /// What was chosen to be sent. By itself, since there may be thousands and they seldom change.
    Picks(Vec<Pick>),
    Scene(Box<Scene>),
}

/// A file or a folder the person chose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// Of a folder, how many files are in it.
    pub files: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// None as long as FinalTools has not said which.
    pub dark: Option<bool>,
    /// The tag of the language all of it is in, which the other process is to be in too.
    #[serde(default)]
    pub language: String,
    pub board: Option<Board>,
    /// The newest last.
    pub cards: Vec<Card>,
}

impl Scene {
    pub fn is_empty(&self) -> bool {
        self.board.is_none() && self.cards.is_empty()
    }
}

/// The window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    /// Another number brings it to the front.
    pub raised: u64,
    /// It is FinalTools' panel and not a window of its own.
    #[serde(default)]
    pub hosted: bool,
    /// The settings are a page of FinalTools'.
    #[serde(default)]
    pub apart: bool,
    /// The cards, while they are to be seen in the panel and not at the corner of the screen.
    #[serde(default)]
    pub cards: Vec<Card>,
    pub alias: String,
    pub receive: bool,
    /// Where files go, and whether that is the usual place.
    pub folder: String,
    pub usual: bool,
    pub trusted: Vec<Friend>,
    pub peers: Vec<Peer>,
    pub looking: bool,
    /// Folders are read.
    pub reading: bool,
    /// No port could be had.
    pub deaf: bool,
    pub note: Option<String>,
    /// A text to begin with, from the launcher. Another number is another one.
    pub words: (u64, String),
    pub meeting: Meeting,
}

/// A device that need not ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Friend {
    pub fingerprint: String,
    pub alias: String,
}

/// How it went with the address that was typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Meeting {
    #[default]
    None,
    Asking,
    /// Counts them, so that the second is not taken for the first.
    Met(u64),
    Failed(Both),
}

/// What a device looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    Phone,
    Tablet,
    Laptop,
    #[default]
    Computer,
}

impl Look {
    /// By what it says of itself, which is a kind of its own and a model as the person knows it.
    pub fn of(kind: Option<&str>, model: &str) -> Look {
        let model = model.to_lowercase();
        let has = |any: &[&str]| any.iter().any(|m| model.contains(m));
        // One language: what a device calls itself.
        if has(&["pad", "tab", "平板"]) {
            Look::Tablet
        } else if has(&["macbook", "macos", "laptop", "book"]) {
            Look::Laptop
        } else if kind == Some("mobile") || has(&["phone", "android"]) {
            Look::Phone
        } else {
            Look::Computer
        }
    }
}

/// A device something can be sent to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub id: u64,
    pub name: String,
    pub model: String,
    pub look: Look,
    pub secure: bool,
    pub state: PeerState,
}

/// How it goes with what is chosen now. The numbers are the transfers'.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PeerState {
    Idle,
    Waiting(u64),
    Moving {
        id: u64,
        /// Which file it is at, of how many.
        at: (usize, usize),
        part: f32,
    },
    /// Whether the one that was given is not it.
    Pin {
        id: u64,
        wrong: bool,
    },
    Done,
    Failed {
        id: u64,
        /// Only some of the files did not get there.
        some: bool,
        /// A few characters, and all of it.
        short: String,
        why: String,
    },
}

impl PeerState {
    /// Nothing is on its way to the device.
    pub fn calm(&self) -> bool {
        use PeerState::{Done, Failed, Idle};
        matches!(self, Idle | Done | Failed { .. })
    }
}

/// Something at the corner of the screen, whatever else is there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: u64,
    pub who: String,
    pub look: Look,
    pub secure: bool,
    pub face: Face,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Face {
    Ask {
        /// The first few names.
        names: Vec<String>,
        count: usize,
        size: u64,
    },
    /// Something is on its way here.
    Coming {
        transfer: u64,
        what: String,
        part: f32,
    },
    /// It is over, and where it is, if it came here.
    Over {
        what: String,
        out: bool,
        at: Option<PathBuf>,
    },
    Broken {
        why: String,
        out: bool,
        at: Option<PathBuf>,
    },
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    No,
    Yes,
    /// And without a question from now on.
    Always,
}

/// From the windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    /// The window was closed, which had this number. One that was opened since stays.
    Closed(u64),
    /// The panel was closed a while ago, and not opened since.
    Rested,
    /// Whether the panel is to be seen: FinalTools hides it with itself.
    Seen(bool),
    Take(Vec<PathBuf>),
    Remove(u64),
    Clear,
    Words(String),
    Send(u64),
    Cancel(u64),
    Again(u64),
    Pin(u64, String),
    Look,
    Meet(String),
    Name(String),
    Receive(bool),
    /// None for the usual one.
    Folder(Option<PathBuf>),
    Forget(String),
    /// To the question of a card.
    Answer(u64, Answer),
    Dismiss(u64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_looks_like_what_it_says_it_is() {
        for (kind, model, look) in [
            (Some("mobile"), "iPhone", Look::Phone),
            (Some("mobile"), "iPad", Look::Tablet),
            (Some("mobile"), "Samsung", Look::Phone),
            (Some("desktop"), "macOS", Look::Laptop),
            (Some("desktop"), "Windows", Look::Computer),
            (None, "Android", Look::Phone),
            (None, "", Look::Computer),
        ] {
            assert_eq!(Look::of(kind, model), look, "{model}");
        }
    }

    #[test]
    fn what_is_said_is_one_line() {
        let show = Show::Scene(Box::new(Scene {
            cards: vec![Card {
                id: 1,
                who: "手机".into(),
                look: Look::Phone,
                secure: true,
                face: Face::Text("一\n二".into()),
            }],
            ..Scene::default()
        }));
        let line = serde_json::to_string(&show).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Show>(&line).unwrap(), show);
    }
}

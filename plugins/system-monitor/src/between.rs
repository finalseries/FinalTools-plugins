//! What the two processes of this program say to each other. The one FinalTools starts, [`crate::resident`], has the icon in
//! the taskbar and the combination of keys, and starts the other for the window: so nothing that draws is there while there
//! is no window (SM-REQ-908). Each message is a line of JSON, by the standard input and output of the window's process.

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::history::talk::{Ask, Told};
use crate::keys::{Keys, NotKeys};

/// What the program is started with for its window.
pub const WINDOW: &str = "--window";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToWindow {
    /// The first of all.
    Hello(Hello),
    /// Come to the front. Answered with [`ToResident::Shown`]: a window that is about to close may not have heard it.
    Show { number: u64, to_background: bool },
    /// As it is from now on.
    Now(Now),
    /// What came of [`ToResident::Keys`] of that number.
    Keys(u64, Result<(), NotKeys>),
    /// What came of the history (10).
    History(Told),
    /// Another language was chosen in FinalTools. The one at the start comes with the process ([`lang::VARIABLE`]).
    Language(String),
    /// The person ends all of the program: the same as closing the window, and nothing is to stay (SM-REQ-911).
    End,
    /// FinalTools ends it. Nobody is asked anything.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToResident {
    Shown(u64),
    /// This combination is to be the one, or none. With `anyway` it is the one even if it cannot be had now, as with one that
    /// was chosen earlier; without, the one before stays then.
    Keys {
        number: u64,
        keys: Option<Keys>,
        anyway: bool,
    },
    /// The combination in the settings as they are kept, whenever that is another one: what counts if they cannot be read once
    /// the window is gone.
    Kept(Option<Keys>),
    /// Whether the program is to stay when its window is closed. With a number, for [`Now::heard`].
    Stay(u64, bool),
    /// For the one that writes the history.
    History(Ask),
    /// After [`ToWindow::End`]: the person is asked about changes that cannot be kept.
    Asks,
    /// They give the changes up, and the window closes.
    Goes,
    /// They go back to the window, and nothing ends.
    Declined,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The number of FinalTools' process as it says it, and that of the one that started this program.
    pub host: Option<u32>,
    pub parent: Option<u32>,
    /// The window comes up in the taskbar only, and takes nothing from the person.
    pub minimized: bool,
    pub to_background: bool,
    pub now: Now,
}

/// How things are, and not only what was chosen (SM-REQ-902).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    /// Whether FinalTools keeps the program running. None when this FinalTools cannot.
    pub stays: Option<bool>,
    /// What it was asked for and did not answer yet.
    pub asked: Option<bool>,
    /// The last [`ToResident::Stay`] all of this is after.
    pub heard: u64,
    pub tray: Tray,
    pub keys: KeysNow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tray {
    #[default]
    Off,
    /// There is to be one, and Windows has not made it yet.
    Coming,
    There,
    /// It could not be had for so long that nothing stays without a window (SM-EDGE-902).
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysNow {
    /// The one that was chosen.
    pub wanted: Option<Keys>,
    /// Why it does nothing now, if it does not (SM-REQ-933).
    pub why: Option<NotKeys>,
}

/// The way from the window to the other process.
#[derive(Clone)]
pub struct Way(Arc<dyn Fn(ToResident) + Send + Sync>);

impl Way {
    pub fn new(say: impl Fn(ToResident) + Send + Sync + 'static) -> Way {
        Way(Arc::new(say))
    }

    pub fn say(&self, what: ToResident) {
        (self.0)(what);
    }
}

pub fn write(to: &mut impl Write, what: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// None when the other one is gone, or says what this version does not know: both are the same program.
pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> Option<T> {
    let mut line = String::new();
    match from.read_line(&mut line) {
        Ok(1..) => serde_json::from_str(&line).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_is_what_is_heard() {
        let keys = Keys::of([true, true, false], u16::from(b'M'))
            .ok()
            .map(Some)
            .unwrap();
        let now = Now {
            stays: Some(true),
            asked: Some(false),
            heard: 2,
            tray: Tray::Failed,
            keys: KeysNow {
                wanted: keys,
                why: Some(NotKeys::Taken),
            },
        };
        let all = [
            ToWindow::Hello(Hello {
                host: Some(8),
                now,
                ..Hello::default()
            }),
            ToWindow::Show {
                number: 3,
                to_background: true,
            },
            ToWindow::Now(now),
            ToWindow::Keys(1, Err(NotKeys::Refused(5))),
            ToWindow::Language("en".into()),
            ToWindow::End,
            ToWindow::Quit,
        ];
        let mut line = Vec::new();
        all.iter().for_each(|m| write(&mut line, m).unwrap());
        let mut from = &line[..];
        for said in &all {
            assert_eq!(read::<ToWindow>(&mut from).as_ref(), Some(said));
        }
        assert_eq!(read::<ToWindow>(&mut from), None);
    }
}

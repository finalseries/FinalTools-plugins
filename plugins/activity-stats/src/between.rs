//! What the two processes of this program say to each other. The one FinalTools starts, [`crate::resident`], decides and
//! writes, has the icon in the taskbar, and starts the other for the window: so nothing that draws is there while there is no
//! window. Each message is a line of JSON, by the standard input and output of the window's process. No port is opened for it
//! (AS-SAFE-10).

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::status::{Appearance, Now};

/// What the program is started with for its window.
pub const WINDOW: &str = "--window";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToWindow {
    /// The first of all.
    Hello(Hello),
    /// Come to the front. Answered with [`ToResident::Shown`]: a window that is about to close may not have heard it.
    Show(u64),
    /// As it is from now on.
    Now(Now),
    /// Another language was chosen in FinalTools. The one at the start comes with the process ([`lang::VARIABLE`]).
    Language(String),
    /// The program ends. Nobody is asked anything.
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToResident {
    /// The window can be seen from now on.
    Seen,
    Shown(u64),
    /// The answers to the first page (AS-REQ-103): to record, and whether the program is to start with FinalTools, or not to.
    Start {
        with_host: bool,
    },
    NotNow,
    Pause,
    /// Also to begin, when that was not agreed to on the first page.
    Continue,
    Appearance(Appearance),
    WithHost(bool),
    /// FinalTools is to keep the program running without its window.
    Stay,
    /// The person has read how the program ended the last time.
    Read,
    /// The person has read what could not be saved the last time.
    ReadLost,
    /// The person has that copy put in the place of what cannot be used, or begins anew.
    Choose(Option<u64>),
    /// The person has read where the old ones are.
    ReadKept,
    /// The person says that the clock is right.
    ClockIsRight,
    /// The answers to what is asked when something would be lost: to go on, or to end all the same.
    Return,
    Abandon,
    /// The person closes the window, which is an answer to the first page, too (AS-REQ-104).
    Closes,
    /// The person ends all of it.
    End,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The window comes up by itself, and takes the keyboard from nobody.
    pub behind: bool,
    pub now: Now,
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
    use crate::status::{Broken, Problem, State};

    #[test]
    fn what_is_said_is_what_is_heard() {
        let now = Now {
            state: State::Unable,
            welcome: true,
            problems: vec![Problem::NoKeyboard, Problem::NoIcon],
            broken: Some(Broken {
                from: None,
                to: 5,
                recorded: true,
            }),
            stays: Some(true),
            ..Now::default()
        };
        let all = [
            ToWindow::Hello(Hello {
                behind: true,
                now: now.clone(),
            }),
            ToWindow::Show(3),
            ToWindow::Now(now),
            ToWindow::Language("en".into()),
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

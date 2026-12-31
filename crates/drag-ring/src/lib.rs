//! A ring that opens around the pointer when files are dragged with Ctrl held, from File Explorer or anywhere else. What it
//! offers is asked of whoever started it, and what was chosen is told; the files themselves are never touched here, and who
//! they were dragged from is told that they were copied, so it leaves them where they are.
//!
//! Ctrl has to be down before the drag begins. Pressed later it is what it always was: a copy. The ring is there for as long as
//! Ctrl is held, wherever the files are dragged meanwhile.
//!
//! The mouse is only listened to (Raw Input), never held up: a hook would have the whole computer wait for this process at each
//! move. Of the keyboard only Esc is heard, and only while the ring waits for files that left it. The ring is a window that
//! nobody sees until files are over it, as only then it is known that there are any. It never takes the focus.

#![cfg(windows)]
#![deny(unsafe_code)]

mod draw;
mod letters;
mod motion;
mod shape;
#[allow(unsafe_code)]
mod text;
#[allow(unsafe_code)]
mod win;

use std::path::PathBuf;

/// More would be too near to one another.
pub const MOST: usize = 6;

/// One thing to do with the files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// What [`Hears::chosen`] is told.
    pub id: u8,
    /// Capital letters and digits are of lamps; one with others is written.
    pub name: String,
    /// A few words below it, or none.
    pub note: String,
    /// Where it is: degrees from the top on, to the right. No two within 45, and best always the same for the same thing, so
    /// that a hand learns the way.
    pub way: u16,
}

/// Asked and told on the ring's own thread. Neither may take long: the drag waits for it.
pub trait Hears: Send + 'static {
    /// What can be done with these files, at most [`MOST`]. With nothing there is no ring, and the drag goes on as without.
    fn offers(&self, files: &[PathBuf]) -> Vec<Part>;
    fn chosen(&self, files: Vec<PathBuf>, id: u8);
    /// The person clicked on what [`Ring::say`] last said. On [`Say::Going`] it only goes away, and what comes of it is said
    /// again.
    fn clicked(&self) {}
}

/// What is said where the ring was, once something was chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Going {
        /// So many of all are done, when there is something to count.
        count: Option<(usize, usize)>,
        /// How much of it is done, of 1. Nothing when that is not known.
        part: f32,
        what: String,
    },
    /// It goes on when the person clicks.
    Ask {
        what: String,
        then: String,
    },
    Done {
        what: String,
        then: String,
    },
    /// Of `then` two short lines are seen.
    Failed {
        what: String,
        then: String,
    },
}

/// As long as there is this, there is the ring.
pub struct Ring(win::Link);

impl Ring {
    pub fn start(hears: impl Hears) -> std::io::Result<Ring> {
        win::start(Box::new(hears), true).map(Ring)
    }

    /// Only what [`say`](Ring::say) and [`here`](Ring::here) do: it never opens, and does not listen to the mouse.
    pub fn quiet(hears: impl Hears) -> std::io::Result<Ring> {
        win::start(Box::new(hears), false).map(Ring)
    }

    /// Something was chosen elsewhere: what is said next is said at the pointer. Of what was dropped before nothing is heard
    /// any more.
    pub fn here(&self) {
        self.0.tell(win::Do::Here);
    }

    /// Says something where the last one was dropped. Of what was dropped before that nothing is heard any more.
    pub fn say(&self, say: Say) {
        self.0.tell(win::Do::Say(say));
    }

    /// Whether Windows is dark. Not until this is said.
    pub fn dark(&self, dark: bool) {
        self.0.tell(win::Do::Dark(dark));
    }
}

/// Pictures of it, for those who decide how it looks.
#[doc(hidden)]
pub mod look {
    pub use crate::draw::{Painter, Scene};
    pub use crate::motion::Motion;
    pub use tiny_skia::Pixmap;
}

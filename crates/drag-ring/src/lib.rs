//! A ring that opens around the pointer when files are dragged with Ctrl held, from File Explorer or anywhere else. What it
//! offers is asked of whoever started it, and what was chosen is told; the files themselves are never touched here, and who
//! they were dragged from is told that they were copied, so it leaves them where they are.
//!
//! Ctrl has to be down before the drag begins. Pressed later it is what it always was: a copy.
//!
//! The mouse is only listened to (Raw Input), never held up: a hook would have the whole computer wait for this process at each
//! move. The ring is a window that nobody sees until files are over it, as only then it is known that there are any. It never
//! takes the focus.

#![cfg(windows)]
#![deny(unsafe_code)]

mod draw;
mod shape;
#[allow(unsafe_code)]
mod text;
#[allow(unsafe_code)]
mod win;

use std::path::PathBuf;

/// More would be too narrow to hit.
pub const MOST: usize = 6;

/// One part of the ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// What [`Hears::chosen`] is told.
    pub id: u8,
    /// Two words at most.
    pub label: String,
}

/// Asked and told on the ring's own thread. Neither may take long: the drag waits for it.
pub trait Hears: Send + 'static {
    /// What can be done with these files, at most [`MOST`]. With nothing there is no ring, and the drag goes on as without.
    fn offers(&self, files: &[PathBuf]) -> Vec<Part>;
    fn chosen(&self, files: Vec<PathBuf>, id: u8);
    /// The person clicked on what [`Ring::say`] last said.
    fn clicked(&self) {}
}

/// What is said where the ring was, once something was chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    /// How much of it is done, from 0 to 1.
    Going(f32, String),
    Done(String),
    Failed(String),
}

/// As long as there is this, there is the ring.
pub struct Ring(win::Link);

impl Ring {
    pub fn start(hears: impl Hears) -> std::io::Result<Ring> {
        win::start(Box::new(hears)).map(Ring)
    }

    /// Says something where the last one was dropped. Of what was dropped before that nothing is heard any more.
    pub fn say(&self, say: Say) {
        self.0.tell(win::Do::Say(say));
    }

    /// Light until this is said.
    pub fn dark(&self, dark: bool) {
        self.0.tell(win::Do::Dark(dark));
    }
}

/// Pictures of it, for those who decide how it looks.
#[doc(hidden)]
pub mod look {
    pub use crate::draw::{pill, ring, Colours};
    pub use tiny_skia::Pixmap;
}

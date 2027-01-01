//! A ring that opens around the pointer when files are dragged with Ctrl held, from File Explorer or anywhere else, and, where
//! that is asked for, for as long as a hotkey is held ([`Ring::hold`]). What it offers is asked of whoever started it, and what
//! was chosen is told; the files themselves are never touched here, and who they were dragged from is told that they were
//! copied, so it leaves them where they are.
//!
//! For what is dragged Ctrl has to be down before the drag begins. Pressed later it is what it always was: a copy. The ring is there for as long as
//! Ctrl is held, wherever the files are dragged meanwhile.
//!
//! The mouse is only listened to (Raw Input), never held up: a hook would have the whole computer wait for this process at each
//! move. So is the keyboard, for Esc while the ring waits for files that left it, and for Ctrl where that is pressed twice
//! ([`Keys::CtrlTwice`]): of any other key it is only known that there was one. The ring is a window that nobody sees until
//! files are over it, as only then it is known that there are any. It never takes the focus.
//!
//! While the hotkey is held, and only then, there is a hook for the keyboard: the key goes on repeating once Alt is let go
//! before it, and the program below would get those letters. Ctrl+Esc would open the Start menu.

#![cfg(windows)]
#![deny(unsafe_code)]

mod draw;
#[allow(unsafe_code)]
mod hold;
mod letters;
mod motion;
mod shape;
mod taps;
#[allow(unsafe_code)]
mod text;
#[allow(unsafe_code)]
mod win;

use std::path::PathBuf;
use std::sync::Arc;

use tiny_skia::{IntSize, Pixmap};

/// More would be too near to one another.
pub const MOST: usize = 8;

/// A picture for a part, or for what is said.
#[derive(Clone, PartialEq)]
pub struct Icon(pub(crate) Arc<Pixmap>);

impl Icon {
    /// Red, green, blue and what covers for each dot, the colours already multiplied by that, as Windows has them.
    pub fn new(width: u32, height: u32, mut dots: Vec<u8>) -> Option<Icon> {
        for [r, g, b, a] in dots.as_chunks_mut::<4>().0 {
            (*r, *g, *b) = ((*r).min(*a), (*g).min(*a), (*b).min(*a));
        }
        let map = Pixmap::from_vec(dots, IntSize::from_wh(width, height)?)?;
        Some(Icon(Arc::new(map)))
    }
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icon({} x {})", self.0.width(), self.0.height())
    }
}

/// What is held for the ring to be there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// These together, as Windows takes them: `MOD_*`, and a virtual key. No other program gets them.
    Together { mods: u32, key: u16 },
    /// Ctrl, pressed twice and held the second time. It is for the program in front as well, and when anything else is pressed
    /// meanwhile, or clicked beside the ring, it is for that alone.
    CtrlTwice,
}

/// One thing to choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// What [`Hears::chosen`] or [`Hears::opens`] is told.
    pub id: u8,
    /// Capital letters and digits are of lamps; one with others is written.
    pub name: String,
    /// A few words below it, or none.
    pub note: String,
    /// Where it is: degrees from the top on, to the right. No two within 45, and best always the same for the same thing, so
    /// that a hand learns the way.
    pub way: u16,
    /// Seen in place of the name, which then stands in the middle while this is chosen.
    pub icon: Option<Icon>,
}

/// Where it is said how it goes with files that were dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// By [`Ring::say`]: what is left of the ring waits for it.
    Here,
    /// Somewhere else, which looks the same: this ring goes.
    Elsewhere,
}

/// Asked and told on the ring's own thread. Neither may take long: the drag waits for it.
pub trait Hears: Send + 'static {
    /// What can be done with these files, at most [`MOST`]. With nothing there is no ring, and the drag goes on as without.
    fn offers(&self, files: &[PathBuf]) -> Vec<Part>;
    /// They were dropped on this part. The middle of the ring is `at`, in dots of the screen.
    fn chosen(&self, files: Vec<PathBuf>, id: u8, at: (i32, i32)) -> Next;
    /// Asked as a drag may begin: whether the ring is to open for it.
    fn listens(&self) -> bool {
        true
    }
    /// The hotkey went down. With nothing no ring opens.
    fn held(&self) -> Vec<Part> {
        Vec::new()
    }
    /// It was let go over this part of those.
    fn opens(&self, _id: u8) {}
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
    /// Something is being opened, which takes a moment to be seen.
    Opens {
        what: String,
        icon: Option<Icon>,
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

    /// It opens for as long as these are held, or no more. In a program that fills the whole screen, such as a game, only with
    /// `in_full`, and never in those of `not_in`, the names of their files in small letters: anywhere else the keys are taken from
    /// whatever program is used, and there they are left to it. Whether Windows gave them: another program may have them.
    pub fn hold(&self, keys: Option<Keys>, in_full: bool, not_in: Vec<String>) -> bool {
        let (say, said) = std::sync::mpsc::sync_channel(1);
        self.0.tell(win::Do::Hold(keys, in_full, not_in, say));
        said.recv().unwrap_or(false)
    }

    /// Files were dropped on another ring that looked like this, with these parts and its middle there: it goes on as if they
    /// were dropped here.
    pub fn takes(&self, parts: Vec<Part>, files: usize, id: u8, at: (i32, i32)) {
        self.0.tell(win::Do::Takes(parts, files, id, at));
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

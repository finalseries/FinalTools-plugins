//! The windows a preview is seen in: one that follows the selection, and up to six that are pinned.
//!
//! [`desk`] says what is to be seen in which of them, and [`place`], [`keys`], [`kinds`] and [`name`] the rest that can be
//! said without Windows; `app` has it done, on the one thread that has all the windows. What a format looks like is up to a
//! [`body::Body`].
#![cfg(windows)]
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod app;
pub mod body;
#[allow(unsafe_code)]
mod canvas;
mod card;
#[allow(unsafe_code)]
mod code;
pub mod desk;
#[allow(unsafe_code)]
mod element;
pub mod keys;
pub mod kinds;
mod list;
pub mod look;
pub mod name;
#[allow(unsafe_code)]
pub mod open;
pub mod outline;
#[allow(unsafe_code)]
mod pane;
pub mod place;
#[allow(unsafe_code)]
mod prose;
#[allow(unsafe_code)]
mod reader;
#[allow(unsafe_code)]
mod reading;
mod region;
#[allow(unsafe_code)]
mod system;

pub use app::{Order, Remote, Said, Setup, Windows};
pub use canvas::{Painter, Style};
pub use code::{Cluster, Code, Laid, Piece, Rows};
pub use prose::{Aligned, Face, Prose, Script, Set};
pub use region::Region;
pub use system::{animates, clock, region, tick, time};

/// One sentence after another, as they are read aloud.
pub fn sentences(all: impl IntoIterator<Item = String>) -> String {
    let all = all.into_iter();
    all.reduce(|first, then| safe_read::sentences(&first, &then))
        .unwrap_or_default()
}

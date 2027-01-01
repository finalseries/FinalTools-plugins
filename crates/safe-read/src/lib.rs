//! Reading a file the person chose to look at. The file stays as it is and stays everybody else's: it is held only while a
//! piece of it is on its way, and let go at once when another program wants it. Nothing is fetched from anywhere the person
//! did not ask for, and what goes wrong with a file ends with the process that read it.
//!
//! Three sides, in up to three processes:
//!
//! - [`worker`]: a process for one file. It looks at the file without opening it ([`survey`]), reads it ([`source`]), tells
//!   what it is ([`kind`]) and hands it to a [`worker::Decoder`].
//! - [`Previewer`]: where the preview is shown. It starts the workers, ends the ones that are late, grew too large or are
//!   not wanted any more, and says what to show ([`View`]). None of its calls waits.
//! - [`Film`]: the pictures of a file that moves, for which its worker stays: each is made when it is asked for.
//! - [`Play`]: a file that plays, by its worker as well: it does what it is told, and says how far it is.
//! - [`Book`]: the parts of a file that is read as it is looked at, for which its worker stays as well. One that goes wrong
//!   takes a worker with it, and not the rest.
//! - [`facts`]: what is said of what has no content to show, or not yet: a folder and what is in it ([`count`]), a drive, a
//!   shortcut ([`shortcut`]). The worker finds that out as well, and goes on with it once the card is seen.
//! - [`beside`]: a file next to the chosen one that it names, such as a picture in a text. It is read only where it is in
//!   the same folder or below, whatever links there are.
//! - [`problems`]: what went wrong, without a word on which file.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod beside;
mod book;
pub mod count;
pub mod facts;
mod film;
pub mod kind;
pub mod location;
mod near;
pub mod play;
mod previewer;
pub mod problems;
pub mod reason;
mod session;
#[allow(unsafe_code)]
mod shell;
pub mod shortcut;
pub mod source;
pub mod survey;
#[cfg(test)]
mod testing;
mod view;
mod watch;
#[allow(unsafe_code)]
mod win;
pub mod worker;

pub use book::{Answer, Ask, Book, Failed};
pub use film::{Film, Frame};
pub use near::Kept;
pub use play::Play;
pub use previewer::{Config, Previewer};
pub use reason::{Reason, Unplayable};
pub use session::{Place, Selected};
pub use view::{sentences, Action, Card, Closed, Content, Partial, State, Unit, View, Why};
pub use win::{quiet, wipe, wipe_wide};

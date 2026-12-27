//! Which item of File Explorer or the desktop is to be seen: what the person says with Space, Enter and Esc in a list of
//! files, and with the selection there as long as a preview is open.
//!
//! It must never be in the way. The keys are heard, not taken: Windows gives a copy of each to whoever asks (raw input), and
//! the program they are for has them as ever. Whether a key was meant for a list is told from what was true *before* it, for
//! by the time it is heard here the Esc that ended a renaming has already put the focus back into the list. Where that cannot
//! be told, nothing happens. No key is kept, only when the last letter was typed into a list.
//!
//! - [`machine`]: what becomes of a preview. No clock, no thread, no window.
//! - [`before`], [`typing`]: what was true before a key, and whether somebody types.
//! - [`early`]: a Space that comes while no window is in front.
//! - [`Trigger`]: these put to work, on a thread that hears and one that asks File Explorer, which may not answer.

#![cfg(windows)]
#![deny(unsafe_code)]

mod before;
mod core;
mod early;
mod item;
mod machine;
mod reader;
#[allow(unsafe_code)]
mod shell;
mod trigger;
mod typing;
#[allow(unsafe_code)]
mod win;

pub use item::{Item, What};
pub use machine::Options;
pub use trigger::{Act, From, Trigger};

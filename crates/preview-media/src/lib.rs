//! Films and sound in a preview. [`Films`] plays them in the process that reads (`safe_read::worker`), with what Windows has
//! for it, and says how it goes; what is seen is shown on a surface that the process with the window takes over
//! ([`safe_read::Play`]), with [`body`] around it. What a file calls itself, and the picture that goes with a song, is read here ([`tags`]): Windows
//! is only given what plays, and nothing in a file leads to another one or to an address.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod body;
mod container;
mod cut;
#[allow(unsafe_code)]
mod engine;
mod show;
#[allow(unsafe_code)]
mod system;
pub mod tags;

pub use container::Container;
pub use show::{Films, Rigged};

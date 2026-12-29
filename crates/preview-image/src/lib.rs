//! Pictures in a preview. Three sides, in three processes:
//!
//! - [`Pictures`]: decodes one in the process that reads (`safe_read::worker`), and hands it over in strips ([`part`]);
//! - [`body`]: shows them in a window (`preview_window`), at any size and the right way up;
//! - [`still`]: one that is a part of something else, such as a document, in the size it is seen in and without moving;
//! - [`cover`]: a picture that is inside of another file, by the same decoders in the same process;
//! - [`copy`]: puts one on the clipboard, in a process of its own that ends with that.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod body;
#[allow(unsafe_code)]
mod clipboard;
mod color;
pub mod copy;
pub mod cover;
mod file;
mod film;
mod grain;
pub mod held;
mod marks;
pub mod part;
mod plan;
mod send;
mod show;
pub mod still;
pub mod turn;
#[allow(unsafe_code)]
mod wic;
mod zoom;

pub use show::Pictures;

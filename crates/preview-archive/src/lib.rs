//! What is in an archive, for the preview: names, sizes and times, and nothing of any content.
//!
//! - [`Archives`]: in the process that reads the file. It goes through the index of a ZIP ([`zip`]), or from one header of a
//!   TAR to the next ([`tar`]), also through gzip ([`gz`]), where all of it has to be unpacked on the way. What is unpacked is
//!   gone with the next piece. Of a 7z only the index is unpacked ([`seven`]).
//! - [`list`]: what that process says, as it goes, and how it is read where it is shown. Names are the bytes they are in the
//!   file, unless the file says how to read them: which letters they are is for the window to find out.
//!
//! Whatever a file claims is only a number. Nothing is reserved by it, and no name leads anywhere.
#![cfg(windows)]
#![forbid(unsafe_code)]

mod decoder;
mod feed;
mod gz;
pub mod list;
mod seven;
mod tar;
mod tell;
#[cfg(test)]
mod tests;
pub mod time;
mod zip;

pub use decoder::Archives;
pub use tell::{INDEX, ITEMS, LATE, UNPACKED};

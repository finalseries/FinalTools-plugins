//! Plain text and code, for the preview.
//!
//! - [`Text`]: in the process that reads a file. It says whether the file is text ([`kind`]) and hands over its bytes as they
//!   are, up to [`LIMIT`].
//! - [`encoding`]: where the text is shown. Which encoding the bytes are in, and what they say in that or in another one,
//!   without the file being read again.
#![cfg(windows)]
#![deny(unsafe_code)]

mod decoder;
pub mod encoding;
mod guess;
pub mod kind;

pub use decoder::{Text, LIMIT};

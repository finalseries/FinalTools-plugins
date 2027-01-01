//! Plain text and code, for the preview.
//!
//! - [`Text`]: in the process that reads a file. It says whether the file is text ([`kind`]) and hands over its bytes as they
//!   are, up to [`LIMIT`].
//! - [`encoding`]: where the text is shown. Which encoding the bytes are in, and what they say in that or in another one,
//!   without the file being read again.
//! - [`body`]: how it is seen in a window. The text is read beside the thread that draws (`doc`), coloured by the look of it
//!   (`lex`), and laid out only as far as it is seen (`line`, `page`). Something can be selected and looked for in it ([`seek`],
//!   `find`), and a screen reader goes through it by itself (`letters`).
//! - [`listing`], [`reading`], [`character`] and [`job`]: the same for what has code or text in it and is more than that.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod body;
pub mod character;
mod decoder;
mod doc;
pub mod encoding;
mod find;
mod guess;
pub mod job;
pub mod kind;
mod letters;
mod lex;
mod line;
pub mod listing;
mod page;
pub mod reading;
pub mod seek;
mod side;

pub use decoder::{Text, LIMIT};

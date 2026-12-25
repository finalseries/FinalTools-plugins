//! The editor for plain text and for Markdown's own source. It lays out only the lines on the screen, so a large file is
//! as quick as a small one.

pub mod buffer;
mod view;

pub use buffer::{found, word, Buffer, Place};
pub use view::{Changed, Look, PlainView};

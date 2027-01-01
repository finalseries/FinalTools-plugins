//! 文件编辑器: a window of its own for Word, PDF, Markdown and text files.

pub mod app;
mod code;
mod desk;
pub mod export;
pub mod file;
mod icons;
#[path = "../../../shared/mail.rs"]
mod mail;
pub mod nodes;
pub mod pdf;
pub mod pictures;
pub mod plain;
pub mod rich;
pub mod store;
pub mod theme;
pub mod word;

pub use documents::{md, photo, reason, text};

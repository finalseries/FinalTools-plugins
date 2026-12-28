//! The system monitor: what this computer is doing, in a window of its own. The specification is outside this repository;
//! `SPEC-ADAPTATIONS.md` has where the plug-in is allowed to differ from it, and the `SM-` numbers here are its.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod app;
pub mod diagnostics;
pub mod disk;
pub mod ending;
pub mod frame;
pub mod metrics;
pub mod running;
pub mod settings;
pub mod shell;
pub mod source;
#[allow(unsafe_code)]
pub mod system;
pub mod theme;
pub mod time;
#[cfg(feature = "trial")]
pub mod trial;
pub mod words;

#[path = "../../../shared/clipboard_text.rs"]
#[allow(unsafe_code)]
mod clipboard_text;
#[path = "../../../shared/mail.rs"]
mod mail;

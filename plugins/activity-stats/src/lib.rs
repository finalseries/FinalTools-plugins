//! How much this computer is used, in a window of its own: counted, and never written down word for word. The specification is
//! outside this repository; `SPEC-ADAPTATIONS.md` has where the plug-in is allowed to differ from it, and the `AS-` numbers
//! here are its.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod app;
pub mod between;
#[allow(unsafe_code)]
pub mod clipboard;
pub mod diagnostics;
#[allow(unsafe_code)]
pub mod disk;
pub mod frame;
pub mod input;
pub mod own_data;
pub mod resident;
pub mod shell;
pub mod stats;
pub mod status;
pub mod store;
#[allow(unsafe_code)]
pub mod system;
pub mod theme;
pub mod time;
#[cfg(feature = "trial")]
pub mod trial;
pub mod words;

#[path = "../../../shared/mail.rs"]
mod mail;

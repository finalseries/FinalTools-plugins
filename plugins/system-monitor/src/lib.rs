//! The system monitor: what this computer is doing, in a window of its own. The specification is outside this repository;
//! `SPEC-ADAPTATIONS.md` has where the plug-in is allowed to differ from it, and the `SM-` numbers here are its.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod acts;
pub mod app;
pub mod between;
pub mod clipboard;
pub mod diagnostics;
pub mod disk;
pub mod ear;
pub mod ending;
pub mod facts;
pub mod flows;
pub mod frame;
pub mod heat;
pub mod history;
pub mod hosts;
pub mod keys;
pub mod links;
pub mod listing;
pub mod metrics;
pub mod originals;
pub mod own_data;
pub mod performance;
pub mod processes;
pub mod resident;
pub mod running;
pub mod services;
pub mod settings;
pub mod shell;
pub mod source;
pub mod startup;
pub mod stop;
#[allow(unsafe_code)]
pub mod system;
pub mod theme;
pub mod time;
#[cfg(feature = "trial")]
pub mod trial;
pub mod words;

#[path = "../../../shared/mail.rs"]
mod mail;

//! Running a plug-in (`docs/08-plugins/native.md`): starting its program, speaking [`ft_plugin_core::process`] with it,
//! turning what it sends into [`Action`]s for the program and the program's answers into messages, and ending it.
//! Nothing here reads a file, opens a connection or draws. A plug-in runs as the person and nothing here limits what it
//! does by itself; what is bounded is what it can make *this* program hold ([`Limits`]) and how long it is waited for.

#![forbid(unsafe_code)]

mod action;
#[cfg(windows)]
mod native;

use std::time::Duration;

pub use action::{Action, Dropped, GaugePictures, Record};
#[cfg(windows)]
pub use native::{End, Ender, Fault, Host, Launch, Step, MAX_PICTURES, MAX_REQUESTS, MAX_WRITTEN, QUIT_GRACE};

/// What the host takes from one plug-in, and how long it waits for it. The defaults are the document's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// From the start of the program to its first word.
    pub time_to_start: Duration,
    /// Over one message. Past it the plug-in hangs, to the host.
    pub time_per_message: Duration,
    /// The longest frame the plug-in may send (JSON and payload), and the longest payload the host hands it.
    pub frame_bytes: usize,
    /// Answers of the host's own to requests that could not be carried out, waiting for the plug-in: one that asks
    /// without looking at the answers is ended.
    pub replies_per_message: usize,
    /// All the pictures of an open panel together.
    pub picture_bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            time_to_start: Duration::from_secs(30),
            time_per_message: Duration::from_secs(120),
            frame_bytes: ft_plugin_core::process::MAX_FRAME,
            replies_per_message: 64,
            picture_bytes: 32 << 20,
        }
    }
}

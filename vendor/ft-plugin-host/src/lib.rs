//! Running a plug-in (`docs/08-plugins/design.md`, sections 5 to 7). The program loads a plug-in's module into a
//! WebAssembly engine and talks to it in frames of [`ft_plugin_core::wire`] through the four exports and the one
//! import of the ABI; around the engine, [`Session`] keeps what the plug-in may touch: the files the person dropped
//! (by number, never by path on the plug-in's side), the pictures it sent, its open requests, and the manifest's
//! permissions. Nothing here reads a file, opens a connection or draws: a session turns the plug-in's messages into
//! [`Action`]s for the program and takes the program's answers back as messages, so the whole of it is tested in
//! memory, and the Windows side only carries actions out.
//!
//! - [`engine`]: `wasmi` behind a small trait (the two candidates were measured through it).
//! - [`session`]: the sandbox policy and the message loop.
//! - [`Limits`]: memory, fuel, frames per message.

#![forbid(unsafe_code)]

pub mod engine;
pub mod session;

pub use engine::{Engine, LoadError, Trap};
pub use session::{Action, Dropped, Fault, Session};

/// What one plug-in instance may use. The defaults are the document's; the program may lower them from a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most linear memory the instance may grow to, in bytes. A growth past it traps, which stops the plug-in.
    pub memory_bytes: usize,
    /// Fuel for one `ft_handle` call (about one unit per instruction). Running out traps.
    pub fuel_per_message: u64,
    /// Frames one `ft_handle` call may send.
    pub frames_per_message: usize,
    /// The longest frame the plug-in may send (JSON and payload), and the longest payload the host hands it.
    pub frame_bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            memory_bytes: 512 << 20,
            fuel_per_message: 4_000_000_000,
            frames_per_message: 64,
            frame_bytes: ft_plugin_core::wire::HEADER + ft_plugin_core::wire::MAX_JSON + ft_plugin_core::wire::MAX_PAYLOAD,
        }
    }
}

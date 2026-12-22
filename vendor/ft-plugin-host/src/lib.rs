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
//! - [`Limits`]: memory, tables, time and fuel slices, frames and bytes per message, pictures.
//! - [`Stop`]: how the program ends a running call from another thread.

#![forbid(unsafe_code)]

pub mod engine;
pub mod session;

use std::time::Duration;

pub use engine::{Engine, LoadError, Stop, Trap};
pub use session::{Action, Dropped, Fault, Record, Session};

/// What one plug-in instance may use. The defaults are the document's; the program may lower them from a setting.
/// Each bound is on something a plug-in could otherwise make the host spend without limit: its own memory and
/// tables, the host's time per message, the host's memory for what it sends and what the host keeps for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The largest module the engine compiles, in bytes; checked before compiling, which no fuel or time bounds.
    pub wasm_bytes: usize,
    /// The most linear memory the instance may grow to, in bytes. A growth past it traps, which stops the plug-in.
    pub memory_bytes: usize,
    /// The most elements the instance's table may grow to (each costs the host a pointer; a table is not memory).
    pub table_elements: usize,
    /// Fuel for one slice of a call (about one unit per instruction). A slice that runs out pauses the call; the host
    /// checks [`Stop`] and the time and, if neither says stop, gives it another slice where it was. So a long piece of
    /// work is never cut off by fuel, and this is how often a running plug-in is looked at.
    pub fuel_per_slice: u64,
    /// The longest one program call may keep the plug-in running (`open`, `input`, an answer...), the session's own
    /// answers inside it included. Past it the call ends with [`Trap::Time`].
    pub time_per_message: Duration,
    /// Frames one `ft_handle` call may send.
    pub frames_per_message: usize,
    /// The longest frame the plug-in may send (JSON and payload), and the longest payload the host hands it.
    pub frame_bytes: usize,
    /// All the frames of one `ft_handle` call together, and all the frames of one program call together (the
    /// session may call `ft_handle` several times for one call of the program's, to carry its own answers): the host
    /// copies nothing past this.
    pub bytes_per_message: usize,
    /// How many messages the session itself may send the plug-in in answer to one program call (`refused`,
    /// `missing`): a plug-in that answers each with another request is stopped here instead of looping.
    pub replies_per_message: usize,
    /// All the pictures a plug-in has sent, kept by the session, together.
    pub picture_bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            wasm_bytes: 32 << 20,
            memory_bytes: 512 << 20,
            table_elements: 10_000,
            fuel_per_slice: 100_000_000,
            time_per_message: Duration::from_secs(120),
            frames_per_message: 64,
            frame_bytes: ft_plugin_core::wire::HEADER + ft_plugin_core::wire::MAX_JSON + ft_plugin_core::wire::MAX_PAYLOAD,
            bytes_per_message: ft_plugin_core::wire::HEADER + ft_plugin_core::wire::MAX_JSON + ft_plugin_core::wire::MAX_PAYLOAD,
            replies_per_message: 64,
            picture_bytes: 32 << 20,
        }
    }
}

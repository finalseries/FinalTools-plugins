//! The plug-in model (the owner's ruling of 2026-12-18, recorded outside the repository: a plug-in is Rust compiled to
//! WebAssembly and run in a sandbox; it describes its panel as a tree of fixed components that FinalTools draws; it
//! reaches only the files the person gives it and the domains it declares), with no operating-system call and no
//! WebAssembly engine. The engine, the sandbox and the drawing are other crates' work; this one fixes what they agree on.
//!
//! - [`manifest`]: `plugin.json`, the file that names a plug-in, its keywords, its entry and its permissions, and the
//!   check every manifest passes before the plug-in is loaded.
//! - [`protocol`]: the messages the host sends a plug-in and the messages a plug-in sends back.
//! - [`ui`]: the interface tree a plug-in describes, and the events its components raise.
//! - [`wire`]: how a message and the bytes that go with it are framed when they cross the sandbox boundary.
//! - [`version`]: `MAJOR.MINOR.PATCH`, the plug-in's own version.
//! - [`url`]: the one reading of an address in the program: a plug-in's requests are checked by it and the update
//!   module sends by it.
//!
//! `docs/08-plugins/design.md` says why each is shaped as it is.

#![forbid(unsafe_code)]

pub mod manifest;
pub mod protocol;
pub mod ui;
pub mod url;
pub mod version;
pub mod wire;

/// The host API this build speaks: the manifest field `api`, the `Open` message's `api`, and the shape of every
/// message and component in this crate. It rises only when a message or a component changes in a way an older
/// plug-in could not have known; additions that an older plug-in can ignore do not move it.
pub const API: u32 = 1;

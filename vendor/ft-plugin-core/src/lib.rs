//! The plug-in model, with no operating-system call. A plug-in is a program of its own (the owner's ruling of 2026-12-23:
//! one kind, native, with no sandbox): FinalTools starts it, speaks with it over its standard input and output, and draws
//! the panel it describes as a tree of fixed components. This crate fixes what the two agree on; starting the program and
//! drawing are other crates' work.
//!
//! - [`manifest`]: `plugin.json`, the file that names a plug-in, its keywords, its program and how it lives, and the check
//!   every manifest passes before the program is started.
//! - [`protocol`]: the messages the host sends a plug-in and the messages a plug-in sends back.
//! - [`process`]: how those follow each other on a pipe, and the few messages about the process itself.
//! - [`blocks`]: layouts, local views and timed content.
//! - [`moving`]: a picture that moves, of the plug-in's own.
//! - [`settings`]: the page of a plug-in's own settings in 我的扩展.
//! - [`strip`]: what a background plug-in shows over the input window.
//! - [`theme`]: `theme.json`, a look for the windows (外观主题): data, with no program.
//! - [`ui`]: the interface tree a plug-in describes, and the events its components raise.
//! - [`document`]: how the formatted text of a document component is read.
//! - [`wire`]: how a message and the bytes that go with it are framed when they cross between the two.
//! - [`version`]: `MAJOR.MINOR.PATCH`, the plug-in's own version.
//! - [`url`]: the one reading of an address in the program: a plug-in's requests are checked by it and the update
//!   module sends by it.
//!
//! `docs/08-plugins/native.md` and `design.md` say why each is shaped as it is.

#![forbid(unsafe_code)]

pub mod blocks;
pub mod document;
pub mod manifest;
pub mod moving;
pub mod preview;
pub mod process;
pub mod protocol;
pub mod script;
pub mod settings;
pub mod strip;
pub mod theme;
pub mod ui;
pub mod url;
pub mod version;
pub mod wire;

/// The host API this build speaks: the manifest field `api`, the `Open` message's `api`, and the shape of every
/// message and component in this crate. It rises only when a message or a component changes in a way an older
/// plug-in could not have known; additions that an older plug-in can ignore do not move it.
pub const API: u32 = 2;

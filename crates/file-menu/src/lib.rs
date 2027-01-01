//! An entry in File Explorer's right-click menu ("Show more options" on Windows 11) for as long as a program runs.
//!
//! Explorer has to load a DLL for an entry with more than 16 others in it, for more than 100 files, and for what depends on how
//! many there are: `file-menu-shell`, which the program brings along. It is small, and does no more than to show what is written
//! here ([`Told`], in the person's own part of the registry) and to hand what was chosen to an object of the running program.
//! It opens no file, and starts nothing: without the program there is no entry.
//!
//! The entry goes when [`Menu`] does. What says where the DLL is is written as volatile, so that it is gone when the person
//! signs out, even if the program was killed.

#![cfg(windows)]
#![deny(unsafe_code)]

mod dll;
#[allow(unsafe_code)]
mod keys;
#[allow(unsafe_code)]
mod serve;
mod told;

use std::path::PathBuf;

pub use told::{File, Told, VALUE};

/// Whose entry it is. No two programs have the same.
#[derive(Clone, Debug)]
pub struct Owner {
    /// Letters, digits and dots: a name in the registry.
    pub key: &'static str,
    /// Of the object Explorer hands the files to, and of the one in the DLL.
    pub class: u128,
    /// The DLL as the program brought it.
    pub dll: PathBuf,
    /// A folder for nothing else, where Explorer has the DLL from. While Explorer has it nothing can take it away or
    /// replace it, and an update is not to wait for that.
    pub folder: PathBuf,
}

pub use told::{Group, Item, What, When};

/// While there is this event, there is the program.
pub fn event(class: u128) -> String {
    format!(r"Local\FinalToolsMenu-{class:032x}")
}

/// As long as there is this, there is the entry.
pub struct Menu {
    _link: serve::Link,
}

impl Menu {
    /// `chosen` is told of the files and the number, on a thread of its own that Explorer waits for: it is to hand them on.
    pub fn start(
        owner: Owner,
        told: Told,
        chosen: impl Fn(Vec<PathBuf>, u16) + Send + 'static,
    ) -> std::io::Result<Menu> {
        serve::start(owner, told, Box::new(chosen)).map(|_link| Menu { _link })
    }
}

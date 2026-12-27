//! Only in a build for tests (`--features trial`): where it keeps its data, and the ways to make it fail that the
//! acceptance needs. A file of these names in the folder `SYSTEM_MONITOR_TRIAL` has each happen as long as it is there:
//!
//!   read-fails     the settings cannot be read: another program has them
//!   window-fails   where the window was cannot be read
//!   save-fails     the settings cannot be written: the disk is full
//!   keep-fails     what cannot be read cannot be kept elsewhere: the disk is full
//!   page-fails     the page for tests breaks down as it is drawn
//!   source-hangs   the source for tests does not answer
//!   administrator  the program takes itself for an administrator's
//!   pseudo         the texts are those of the language for tests
//!   text-200       Windows has text at twice the usual size
//!   dark           Windows is dark
//!   contrast       Windows has a contrast theme
//!   behind         the window comes up without taking the keyboard from the person at this computer
//!   quiet          nothing is read and none of the others is looked for later on: for measuring
//!   flood          20 MB go to the log, once
//!   breaks         every kind of mistake is made once, with the words of that file in the panic
//!
//! `SYSTEM_MONITOR_DATA` is the folder of the data. What it has to say it writes to the first folder.

use std::io::{Error, Write as _};
use std::path::PathBuf;
use std::sync::OnceLock;

use crate::disk::{Folder, Step};
use crate::settings::store::FILE;
use crate::system::{Contrast, Look};

fn place() -> Option<&'static PathBuf> {
    static PLACE: OnceLock<Option<PathBuf>> = OnceLock::new();
    PLACE
        .get_or_init(|| std::env::var_os("SYSTEM_MONITOR_TRIAL").map(PathBuf::from))
        .as_ref()
}

pub fn wants(name: &str) -> bool {
    place().is_some_and(|p| p.join(name).exists())
}

/// A line more in the file `name`.
pub fn say(name: &str, line: &str) {
    if let Some(place) = place() {
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(place.join(name));
        let _ = file.and_then(|mut f| writeln!(f, "{line}"));
    }
}

/// Microseconds since 1970.
pub fn now() -> u128 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_micros())
}

pub fn is_pseudo() -> bool {
    static PSEUDO: OnceLock<bool> = OnceLock::new();
    *PSEUDO.get_or_init(|| wants("pseudo"))
}

pub fn folder() -> Option<Folder> {
    let path = std::env::var_os("SYSTEM_MONITOR_DATA")?;
    Some(Folder::with_fault(path, |step, name| {
        let full = || Error::from_raw_os_error(112);
        match step {
            Step::Read if name == FILE && wants("read-fails") => Some(Error::from_raw_os_error(32)),
            Step::Read if name == crate::frame::FILE && wants("window-fails") => {
                Some(Error::from_raw_os_error(5))
            }
            Step::Write if name == FILE && wants("save-fails") => Some(full()),
            Step::Write if name.starts_with("settings-") && wants("keep-fails") => Some(full()),
            _ => None,
        }
    }))
}

/// One for each folder of data, beside the person's own.
pub fn instance() -> Option<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let path = std::env::var_os("SYSTEM_MONITOR_DATA")?;
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    Some(format!("SystemMonitorTrial-{:016x}", hash.finish()))
}

pub fn look() -> Option<Look> {
    let contrast = Contrast {
        window: 0x202020,
        text: 0xffffff,
        highlight: 0x8ee3f0,
        on_highlight: 0x263b50,
        link: 0x75e9fc,
        gray: 0xa6a6a6,
        button: 0x202020,
        on_button: 0xffffff,
    };
    let look = Look {
        dark: wants("dark"),
        contrast: wants("contrast").then_some(contrast),
        text: if wants("text-200") { 2. } else { 1. },
    };
    ["dark", "contrast", "text-200"]
        .iter()
        .any(|n| wants(n))
        .then_some(look)
}

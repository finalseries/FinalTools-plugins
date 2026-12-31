//! The ways in which switching what is started can go wrong. `SYSTEM_MONITOR_STARTUP` is a folder that stands for
//! Windows' own places, of which nothing is ever started; files in the folder of the trial have it go wrong:
//!
//!   startup-refused     Windows does not write the switch
//!   startup-ignored     it says that it did, and did not
//!   startup-unreadable  once it is written nobody can read it again
//!   startup-recorded, startup-written, startup-settled   it waits at that moment as long as the file is there, and says so
//!                       in startup.txt

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{say, wants};
use crate::startup::change::Moment;
use crate::startup::sys::Roots;

/// Never the places of the computer it is tried on, unless that is asked for by `windows` in the place of a folder: only
/// in a virtual machine that can be put back.
pub fn roots(data: &Path) -> Roots {
    match std::env::var_os("SYSTEM_MONITOR_STARTUP").map(PathBuf::from) {
        Some(place) if place.as_os_str() == "windows" => Roots::of_windows(),
        Some(place) => Roots::apart(&place),
        None => {
            let place = data.join("startup");
            let _ = std::fs::create_dir_all(&place);
            Roots::apart(&place)
        }
    }
}

static IS_WRITTEN: AtomicBool = AtomicBool::new(false);

pub fn unreadable() -> Option<i32> {
    (wants("startup-unreadable") && IS_WRITTEN.load(Ordering::Relaxed)).then_some(1117)
}

pub fn instead_of_writing() -> Option<Result<(), i32>> {
    if wants("startup-refused") {
        return Some(Err(5));
    }
    wants("startup-ignored").then_some(Ok(()))
}

pub fn at(moment: Moment) {
    IS_WRITTEN.store(moment == Moment::Written, Ordering::Relaxed);
    let name = match moment {
        Moment::Recorded => "startup-recorded",
        Moment::Written => "startup-written",
        Moment::Settled => "startup-settled",
    };
    say("startup.txt", name);
    while wants(name) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

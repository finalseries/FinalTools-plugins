//! Where the contents are in the folder of all data, and how another takes the place of the one there is. What was there stays
//! as it was, to the last byte, under a name of its own (AS-REQ-219, AS-REQ-220).

use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;

use super::code::{Bad, VERSION};
use super::copy::{self, Copies, Failed, Why};
use super::day::Day;
use super::set::{self, look_in, Found, Meta, Refused, Set};
use crate::disk::Folder;

pub const STATS: &str = "stats";
pub const COPIES: &str = "copies";
/// What is to take its place, until all of it is there.
const NEXT: &str = "stats-next";
const KEPT: &str = "kept-";
/// Held open as long as somebody writes to it, and gone with them.
pub const LOCK: &str = "stats.lock";

const MOST_KEPT: u32 = 999;

fn kept(number: u32) -> String {
    format!("{KEPT}{number}")
}

fn is_kept(name: &str) -> bool {
    let number = name.strip_prefix(KEPT).and_then(|n| n.parse().ok());
    number.is_some_and(|n| (1..=MOST_KEPT).contains(&n) && kept(n) == name)
}

/// What a folder in that of all data has, when it is one of these: whether a file of it is this program's.
pub fn files_of(folder: &str) -> Option<fn(&str) -> bool> {
    match folder {
        COPIES => Some(copy::is_own),
        STATS | NEXT => Some(set::is_own),
        _ if is_kept(folder) => Some(set::is_own),
        _ => None,
    }
}

pub struct Place {
    folder: Folder,
    _lock: File,
}

impl Place {
    /// None when another process writes to it, which then is the only one that may (AS-EDGE-205).
    pub fn new(folder: Folder) -> io::Result<Option<Place>> {
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        const DELETE: u32 = 0x0001_0000;
        const WRITE: u32 = 0x4000_0000;
        let held = folder.made()?;
        let lock = File::options()
            .access_mode(WRITE | DELETE)
            .share_mode(0)
            .custom_flags(DELETE_ON_CLOSE)
            .write(true)
            .create(true)
            .truncate(false)
            .open(held.path().join(LOCK));
        match lock {
            // Or it is about to go, with the process that had it.
            Err(e) if matches!(e.raw_os_error(), Some(32 | 5 | 303)) => Ok(None),
            lock => Ok(Some(Place {
                folder,
                _lock: lock?,
            })),
        }
    }

    fn stats(&self) -> Folder {
        self.folder.inner(STATS)
    }

    pub fn copies(&self) -> Copies {
        Copies(self.folder.inner(COPIES))
    }

    /// What there is. Nothing of it is changed unless it is whole: then what was left over goes, and what another was about to
    /// take the place of takes it, as the person had agreed to that.
    pub fn open(&self) -> Found {
        let next = self.folder.inner(NEXT);
        match self.stats().held() {
            Ok(None) => {
                if matches!(look_in(&next), Ok(Some(_))) && self.moves(NEXT, STATS).is_ok() {
                    return Set::open(self.stats());
                }
                // Not where nobody can say what it is.
                let _ = self.clears(&next);
                Found::Nothing
            }
            Ok(Some(_)) => {
                let found = Set::open(self.stats());
                if matches!(found, Found::Set(_)) {
                    let _ = self.clears(&next);
                }
                found
            }
            Err(_) => Found::Bad(Bad::Damaged),
        }
    }

    fn moves(&self, from: &str, to: &str) -> io::Result<()> {
        let held = self.folder.held()?.ok_or(ErrorKind::NotFound)?;
        held.rename(from, to)
    }

    /// Removes what this program has in one of its folders, and the folder.
    fn clears(&self, folder: &Folder) -> io::Result<()> {
        let Some(held) = folder.held()? else {
            return Ok(());
        };
        held.sweep(set::is_own);
        for name in held.names()?.iter().filter(|n| set::is_own(n)) {
            held.remove(name)?;
        }
        drop(held);
        folder.remove_empty()
    }

    /// Puts an empty content, or that of a copy, in the place of what there is. Gives the name of the folder that now has what
    /// was there, if anything was. When it fails what was there is where it was.
    pub fn replace(
        &self,
        by: Option<u64>,
        meta: impl FnOnce(&mut Meta),
    ) -> Result<(Box<Set>, Option<String>), Failed> {
        let next = self.folder.inner(NEXT);
        self.clears(&next)?;
        let made = next.made()?;
        let sum = match by {
            Some(number) => self.copies().unpack(number, &made)?,
            None => {
                Set::make(&made, Meta::default())?;
                Default::default()
            }
        };
        drop(made);
        // As the program will find it, and with what is known of the clock.
        let Found::Set(mut set) = Set::open(next.clone()) else {
            return Err(Failed::Bad(Bad::Damaged));
        };
        if set.version() == VERSION {
            set.save(&Default::default(), false, meta).map_err(io_of)?;
        }
        drop(set);
        let whole = look_in(&next).map_err(Failed::Bad)?;
        if whole.is_none_or(|(w, _)| w.sum != sum) {
            return Err(Failed::Bad(Bad::Damaged));
        }
        let kept = self.keep()?;
        if let Err(e) = self.moves(NEXT, STATS) {
            // Back where it was. If that fails too, the next start finds the new one whole.
            if let Some(kept) = &kept {
                let _ = self.moves(kept, STATS);
            }
            return Err(e.into());
        }
        match Set::open(self.stats()) {
            Found::Set(set) => Ok((set, kept)),
            _ => Err(Failed::Bad(Bad::Damaged)),
        }
    }

    /// Gives what there is a name of its own.
    fn keep(&self) -> io::Result<Option<String>> {
        for n in 1..=MOST_KEPT {
            match self.moves(STATS, &kept(n)) {
                Ok(()) => return Ok(Some(kept(n))),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// Makes what an earlier version wrote one of this, and keeps a copy of it as it was (AS-REQ-221).
    pub fn convert(&self, set: &mut Set, made: u64, day: Day) -> Result<(), Failed> {
        // One from a try that was broken off is as good.
        let copies = self.copies();
        let (whole, _) = look_in(set.folder())
            .map_err(Failed::Bad)?
            .ok_or(Failed::Bad(Bad::Damaged))?;
        let before = copies
            .all()?
            .into_iter()
            .filter(|(_, h)| h.is_some_and(|h| h.why == Why::Converts));
        let same = |n: &u64| {
            copies
                .look(*n)
                .is_ok_and(|(_, index, sum)| index == whole.index && sum == whole.sum)
        };
        let known = before.map(|(n, _)| n).find(same);
        let number = match known {
            Some(number) => number,
            None => copies.make(set.folder(), Why::Converts, made, day)?.number,
        };
        set.convert(number).map_err(io_of)
    }
}

fn io_of(refused: Refused) -> Failed {
    match refused {
        Refused::Failed(e) => Failed::Io(e),
        Refused::Changed => Failed::Bad(Bad::Damaged),
    }
}

#[cfg(test)]
mod tests;

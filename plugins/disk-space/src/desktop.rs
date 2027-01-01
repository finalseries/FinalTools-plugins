//! What the panel's components cannot do: the drives, a folder dialog, Explorer, the recycle bin.

use std::path::{Path, PathBuf};

use lang::Text;

pub(crate) use native::real_path;

/// Only its thread for the shell's objects. Its `recycle` is for small files: Windows deletes a file that is too large for
/// the bin through it, without a word. [`native`] has what cannot do that.
#[allow(unsafe_code, dead_code)]
#[path = "../../../shared/recycle.rs"]
mod recycle;

#[allow(unsafe_code)]
mod native;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `C:\`
    pub root: PathBuf,
    /// Its name, empty when it has none.
    pub label: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binned {
    /// It is in the recycle bin.
    Done,
    /// Windows would have deleted it for good (no recycle bin there, or too large for it): nothing was touched.
    WouldDelete,
    /// It is not there any more.
    Gone,
    /// It is another thing than the one asked about: a link now, replaced, or a file that was written to.
    Changed,
    /// There is a reason to think twice by now that the question did not have: nothing was touched.
    Warned,
    /// It is in use, or the person may not.
    Refused,
    /// It is gone and is not in the bin.
    Deleted,
}

/// What an item is, to tell later whether it is still the same one: the drive, the number it has there, and whether it is
/// a folder, a file or a link; of a file its size and when it was written, too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    volume: u32,
    number: u64,
    kind: Kind,
    /// Size and time, of a file only: those of a folder change with what is in it.
    written: Option<(u64, u64)>,
    /// What it takes up, of a file only.
    takes: Option<u64>,
    /// How many names a file has.
    names: u32,
}

impl Seen {
    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }

    /// What a file takes up on the drive.
    pub fn takes(&self) -> Option<u64> {
        self.takes
    }

    /// A file with other names somewhere, which the scan counts at one of them only.
    pub fn is_shared(&self) -> bool {
        self.names > 1
    }

    #[cfg(test)]
    pub fn made(folder: bool, size: u64) -> Seen {
        let kind = if folder { Kind::Folder } else { Kind::File };
        Seen {
            kind,
            takes: (!folder).then_some(size),
            ..Seen::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Folder,
    File,
    Link,
}

/// Behind a trait, so that the panel's tests touch no disk.
pub trait Desktop: Send + Sync {
    /// The fixed and removable drives that are there now.
    fn drives(&self) -> Vec<Drive>;
    /// The folder the person chooses in Windows' dialog; `None` when they think better of it. Blocks: for a thread.
    fn choose_folder(&self) -> Option<PathBuf>;
    /// Opens the folder it is in with it selected.
    fn reveal(&self, path: &Path);
    fn verdict(&self, path: &Path) -> crate::guard::Verdict;
    /// What is there now, asked when the question is put. `None`: nothing, or Windows does not say.
    fn seen(&self, path: &Path) -> Option<Seen>;
    /// Asks [`crate::guard`] again, then moves it, if it is still what was `seen` and there is no other reason to think twice
    /// than the one the person was `told`. Blocks: for a thread.
    fn recycle(&self, path: &Path, seen: &Seen, told: Option<Text>) -> Binned;
}

pub struct Windows;

//! What the panel's components cannot do: the drives, a folder dialog, Explorer, the recycle bin.

use std::path::{Path, PathBuf};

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
    /// It is another thing than the one asked about: a link now, or replaced.
    Changed,
    /// It is in use, or the person may not.
    Refused,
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
    /// Asks [`crate::guard`] again, then moves it. Blocks: for a thread.
    fn recycle(&self, path: &Path) -> Binned;
}

pub struct Windows;

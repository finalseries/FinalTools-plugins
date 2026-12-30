//! What takes up a drive or a folder. [`Scan::start`] reads every folder under one on threads of its own; what is known so far
//! can be asked for at any time, by numbers that stay the same as long as the scan lives.
//!
//! Nothing here opens a file, writes, or needs more rights than the person has.
#![cfg(windows)]

use std::path::{Path, PathBuf};

/// A folder or a file of a scan. The root is [`ROOT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u32);

pub const ROOT: Id = Id(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    /// The files of a folder that are too small to be kept one by one, together. It has no path of its own.
    Small,
}

/// One entry as it is known now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Id,
    pub kind: Kind,
    /// Empty for [`Kind::Small`].
    pub name: String,
    /// Bytes it takes on the disk, with everything in it.
    pub size: u64,
    /// The files in it at any depth: 1 for a file.
    pub files: u64,
    /// It could not be read, for want of rights mostly.
    pub denied: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub files: u64,
    pub folders: u64,
    /// Bytes on the disk so far.
    pub bytes: u64,
    /// Folders that could not be read.
    pub denied: u64,
    /// Every folder was read, or [`Scan::stop`] ended it.
    pub done: bool,
}

/// A scan and its threads. Dropped, it stops.
pub struct Scan {}

impl Scan {
    /// Starts reading `root`, a drive (`C:\`) or a folder. An error when it cannot be opened at all.
    pub fn start(_root: &Path) -> std::io::Result<Scan> {
        todo!()
    }

    pub fn root(&self) -> &Path {
        todo!()
    }

    pub fn progress(&self) -> Progress {
        todo!()
    }

    /// Ends the reading, and keeps what is known.
    pub fn stop(&self) {
        todo!()
    }

    pub fn entry(&self, _id: Id) -> Option<Entry> {
        todo!()
    }

    /// What is in a folder, the largest first, [`Kind::Small`] in its place among them; at most `most`.
    pub fn children(&self, _id: Id, _most: usize) -> Vec<Entry> {
        todo!()
    }

    pub fn parent(&self, _id: Id) -> Option<Id> {
        todo!()
    }

    /// Its full path. `None` for [`Kind::Small`] and for what was removed.
    pub fn path(&self, _id: Id) -> Option<PathBuf> {
        todo!()
    }

    /// It is gone from the disk: it and what is in it are taken out, and off the size of everything it was in. The ids of the
    /// others stay.
    pub fn remove(&self, _id: Id) {
        todo!()
    }
}

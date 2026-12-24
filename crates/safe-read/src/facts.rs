//! What there is to know of something without its content: what is on a [`crate::Card`]. Numbers and words as they are; how
//! they are written is for whoever shows them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::reason::Reason;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fact<T> {
    #[default]
    Coming,
    Is(T),
    Unknown,
}

impl<T> Fact<T> {
    pub fn or_unknown(known: Option<T>) -> Fact<T> {
        known.map_or(Fact::Unknown, Fact::Is)
    }

    /// Nothing more comes.
    pub(crate) fn end(&mut self) {
        if matches!(self, Fact::Coming) {
            *self = Fact::Unknown;
        }
    }
}

/// A square of dots, four bytes each: blue, green, red, and how much of what is behind is covered, by which the others are
/// multiplied.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub side: u32,
    pub dots: Arc<[u8]>,
}

impl Picture {
    /// None if there are not as many as that takes.
    pub(crate) fn new(side: u32, dots: &[u8]) -> Option<Picture> {
        let takes = u128::from(side) * u128::from(side) * 4;
        (side > 0 && takes == dots.len() as u128).then(|| Picture {
            side,
            dots: dots.into(),
        })
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({})", self.side)
    }
}

/// What a card is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    File,
    /// A file that names something else.
    Shortcut(Aim),
    Folder(Tree),
    Drive(Drive),
    /// All the drives there are.
    Computer(Vec<Drive>),
    Bin(Fact<Bin>),
    /// Anything else: of this only what is known is said, and not that something is missing.
    Item,
}

/// What is in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tree {
    /// On another computer: nobody looks.
    Far,
    /// The list itself is online only, and stays there.
    Online,
    /// The folder itself cannot be listed.
    Closed(Reason),
    Counted(Count, Counting),
}

/// Of all levels of a folder, without the folder itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub files: u64,
    pub folders: u64,
    /// Of every name the whole size, whatever the disk has of it.
    pub bytes: u64,
    /// Links among them, which were not followed.
    pub links: u64,
    /// Folders that could not be listed.
    pub closed: u64,
    /// Files whose content is online.
    pub online: u64,
    /// Folders whose list is online, and that were not opened.
    pub unlisted: u64,
}

impl Count {
    pub fn items(&self) -> u64 {
        self.files + self.folders
    }

    /// Whether there is more than was counted, though it was gone through to the end.
    pub fn misses(&self) -> bool {
        self.links + self.closed + self.unlisted > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counting {
    Going,
    Whole,
    Stopped(Halt),
}

/// Why it was not counted to the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Halt {
    /// [`crate::count::ITEMS`]
    Items,
    /// It took too long.
    Time,
    /// The disk did not answer.
    Silence,
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Disc,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drive {
    /// `C:`
    pub name: String,
    pub kind: DriveKind,
    /// Of another computer's, [`Fact::Unknown`] unless the person chose it: nobody asked there.
    pub space: Fact<Space>,
}

/// In bytes. `total` is no less than `free`, and that no less than `available`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// The name the disk was given.
    pub label: String,
    /// The file system.
    pub system: String,
    pub total: u64,
    /// What is left of `total`.
    pub free: u64,
    /// What this person may use of it.
    pub available: u64,
    /// There is a quota for this person.
    pub limited: bool,
}

impl Space {
    /// Of what Windows says of the disk, if it does, and of what this person may use of it, all in the same unit. If
    /// Windows says nothing of the disk itself, `total` is the person's as well: the numbers are to go with each other.
    pub(crate) fn new(
        (label, system): (String, String),
        disk: Option<(u64, u64)>,
        (allowed, available): (u64, u64),
        limited: bool,
    ) -> Space {
        let limited =
            limited || disk.is_some_and(|(total, free)| allowed < total || available < free);
        let (total, free) = disk.unwrap_or((allowed, available));
        let free = free.min(total);
        Space {
            label,
            system,
            total,
            free,
            available: available.min(free),
            limited,
        }
    }
}

/// The recycle bin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bin {
    pub items: u64,
    pub bytes: u64,
}

/// Where a shortcut leads, by what is written in it. Nobody looked whether there is anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aim {
    /// One, or more if what is written in one place is not what is in the other; and what the program is told besides.
    At {
        targets: Vec<String>,
        arguments: Option<String>,
    },
    /// It names something of Windows' own that has no path.
    Nameless,
    /// It is no shortcut, or a broken one.
    Damaged,
    /// Nobody read it.
    TooLarge,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_a_disk_go_with_each_other() {
        let of = |disk, own, limited| {
            let space = Space::new(Default::default(), disk, own, limited);
            assert!(space.total >= space.free && space.free >= space.available);
            (space.total, space.free, space.available, space.limited)
        };
        // Without a quota, with one, with one that is all used up.
        assert_eq!(of(Some((100, 40)), (100, 40), false), (100, 40, 40, false));
        assert_eq!(of(Some((100, 40)), (10, 4), false), (100, 40, 4, true));
        assert_eq!(of(Some((100, 40)), (10, 0), true), (100, 40, 0, true));
        // More allowed than there is left.
        assert_eq!(of(Some((100, 3)), (50, 20), false), (100, 3, 3, true));
        // An older Windows, which says only what is the person's.
        assert_eq!(of(None, (10, 4), true), (10, 4, 4, true));
        assert_eq!(of(None, (100, 40), false), (100, 40, 40, false));
        assert_eq!(of(None, (0, 9), false), (0, 0, 0, false));
    }

    #[test]
    fn a_picture_has_all_its_dots() {
        assert!(Picture::new(2, &[0; 16]).is_some());
        for (side, length) in [(2, 15), (0, 0), (u32::MAX, 16)] {
            assert!(Picture::new(side, &vec![0; length]).is_none());
        }
    }
}

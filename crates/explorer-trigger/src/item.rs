//! What is selected in a list.

use std::ffi::OsString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    File,
    /// Or a drive.
    Folder,
    /// Not on a disk: in a phone or an archive, in the Control Panel, the recycle bin itself.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub what: What,
    /// As Windows has it, which need not be text. None for [`What::Other`].
    pub path: Option<OsString>,
    /// The name with its extension, whether File Explorer hides that or not.
    pub name: OsString,
    /// The name File Explorer shows.
    pub title: String,
    /// What File Explorer says of an [`What::Other`]. Of a file, whoever reads it says that.
    pub size: Option<u64>,
    /// In units of 100 ns since 1601.
    pub modified: Option<u64>,
    /// What only this item has: File Explorer's own name for it.
    pub id: Vec<u16>,
    /// Where on the screen its icon is. Said of one on the desktop, which is on every screen.
    pub spot: Option<(i32, i32)>,
}

#[cfg(test)]
impl Item {
    pub(crate) fn test(name: &str) -> Item {
        Item {
            what: What::File,
            path: Some(name.into()),
            name: name.into(),
            title: name.into(),
            size: None,
            modified: None,
            id: name.encode_utf16().collect(),
            spot: None,
        }
    }
}

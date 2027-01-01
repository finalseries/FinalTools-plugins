//! The files the person hands over, those of a folder among them, and whether one is still what it was.

use std::fs::{Metadata, OpenOptions};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lang::trf;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

use crate::site::No;

const SHARING_VIOLATION: i32 = ERROR_SHARING_VIOLATION.0 as i32;

/// Where the looking ends: far more than can be sent.
const ENOUGH: usize = 5_000;
const DEEPEST: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub path: PathBuf,
    /// As the other side gets it: the file's name, with the folders it was in when one was handed over.
    pub name: String,
    pub bytes: u64,
    /// When it was changed last.
    pub changed: u64,
}

impl Item {
    fn of(path: &Path, name: String, about: &Metadata) -> Item {
        Item {
            path: path.into(),
            name,
            bytes: about.len(),
            changed: changed(about),
        }
    }

    /// Whether `about` is of the file as it was handed over.
    fn is(&self, about: &Metadata) -> bool {
        about.is_file() && (about.len(), changed(about)) == (self.bytes, self.changed)
    }

    /// `bytes` from `from` on, as they were when the file was handed over. Nobody writes to it meanwhile, and that takes no
    /// longer than the reading: whoever has it open for writing already is waited for.
    pub fn read(&self, from: u64, bytes: u64) -> Result<Vec<u8>, No> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&self.path)
            .map_err(|e| match e.raw_os_error() {
                Some(SHARING_VIOLATION) => No::InUse,
                _ => No::File,
            })?;
        let same = || match file.metadata() {
            Ok(about) if self.is(&about) => Ok(()),
            Ok(_) => Err(No::Changed),
            Err(_) => Err(No::File),
        };
        same()?;
        let mut all = vec![0; bytes as usize];
        let mut at = 0;
        while at < all.len() {
            let read = file.seek_read(&mut all[at..], from + at as u64);
            at += read.ok().filter(|n| *n > 0).ok_or(No::File)?;
        }
        same()?;
        Ok(all)
    }

    /// The file as it is by now.
    pub fn again(&self) -> Option<Item> {
        let about = std::fs::metadata(&self.path).ok()?;
        let name = self.name.clone();
        about.is_file().then(|| Item::of(&self.path, name, &about))
    }
}

fn changed(about: &Metadata) -> u64 {
    let at = about.modified().ok();
    let since = at.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_nanos() as u64)
}

#[derive(Debug, Default)]
pub struct Found {
    pub items: Vec<Item>,
    /// How many could not be looked at.
    pub lost: usize,
}

/// The files at `paths`, and in the folders among them.
pub fn collect(paths: &[PathBuf]) -> Found {
    let mut found = Found::default();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        look(path, name.into_owned(), 0, &mut found);
    }
    found
}

fn look(path: &Path, name: String, deep: usize, found: &mut Found) {
    if found.items.len() >= ENOUGH {
        return;
    }
    let Ok(about) = std::fs::metadata(path) else {
        found.lost += 1;
        return;
    };
    if about.is_file() {
        return found.items.push(Item::of(path, name, &about));
    }
    let inside = (deep < DEEPEST)
        .then(|| std::fs::read_dir(path).ok())
        .flatten();
    let Some(inside) = inside else {
        found.lost += 1;
        return;
    };
    let mut entries: Vec<_> = inside.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        // A link inside a folder may lead back to it.
        if entry.file_type().is_ok_and(|t| !t.is_symlink()) {
            let name = format!("{name}/{}", entry.file_name().to_string_lossy());
            look(&entry.path(), name, deep + 1, found);
        }
    }
}

/// What several files are called together, for the other side too: in the language it is sent in.
pub fn title(items: &[Item]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let folder = |i: &Item| i.name.split_once('/').map(|(folder, _)| folder.to_string());
    if let Some(one) = folder(first).filter(|f| items.iter().all(|i| folder(i).as_ref() == Some(f)))
    {
        return one;
    }
    let name = first.name.rsplit('/').next().unwrap_or_default();
    match items.len() {
        1 => name.into(),
        n => trf!(zh: ("{name} 等 {n} 个"), en: ("{name} and {} more", n - 1)),
    }
}

//! File helpers: a write that replaces a file whole, and setting aside a file that could not be used.

use std::fs::File;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Writes `text` to a new file beside `path` (the first of [`temps`] that is free), then renames it over `path`. One at a
/// time in this process. When it fails, `path` is as it was and the new file is gone.
pub fn write_replace(path: &Path, text: &str) -> io::Result<()> {
    write_replace_bytes(path, text.as_bytes())
}

/// The same for what is no text.
pub fn write_replace_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let make = |temp: PathBuf| match File::create_new(&temp) {
        // Though it may be gone again by now.
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
        // For a folder that has the name Windows says that access is denied.
        Err(_) if temp.symlink_metadata().is_ok() => None,
        made => Some(made.map(|file| (temp, file))),
    };
    let (temp, mut file) = temps(path).find_map(make).unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))?;
    let written = file.write_all(bytes);
    drop(file);
    written.and_then(|()| std::fs::rename(&temp, path)).inspect_err(|_| drop(std::fs::remove_file(&temp)))
}

/// Where [`write_replace`] makes its new file for `path`: short names, whatever the length of `path`'s own, and more than
/// one, since another process may be writing, or have been ended while it was. A test that takes them all makes it fail.
pub fn temps(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let mut hasher = DefaultHasher::new();
    path.file_name().hash(&mut hasher);
    let name = hasher.finish();
    (0..100).map(move |n| path.with_file_name(format!(".{name:016x}-{n}.tmp")))
}

/// What tells the folder `path` from any other on this machine: its volume, its number there and when it was made. A
/// rename keeps it; a copy, or another folder made under the same name later, has one of its own. An error on a file
/// system that has no such number (FAT gives the short one it has to the next folder too): nothing is to be held for a
/// folder there.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info>
pub fn place(path: &Path) -> io::Result<String> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandleEx, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO};
    // Opened for nothing but the question, which stands in nobody's way.
    let folder = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    let made = folder.metadata()?.creation_time();
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the handle is open for the call, and the structure is the one it fills, with its size.
    unsafe { GetFileInformationByHandleEx(HANDLE(folder.as_raw_handle()), FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32)? };
    Ok(format!("{:016x}-{:032x}-{made:016x}", id.VolumeSerialNumber, u128::from_le_bytes(id.FileId.Identifier)))
}

/// Whether this is written as [`place`] writes one. No version of FinalTools that was released wrote another kind.
pub fn is_place(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.iter().map(|p| p.len()).eq([16, 32, 16]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Renames `path` to `<name>.unreadable-<seconds>[-n]` and returns the new path; returns `path` itself when
/// it could not be renamed.
pub fn set_aside(path: &Path) -> PathBuf {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut n = 0;
    loop {
        let suffix = if n == 0 { format!("{name}.unreadable-{secs}") } else { format!("{name}.unreadable-{secs}-{n}") };
        let target = path.with_file_name(suffix);
        if !target.exists() {
            return match std::fs::rename(path, &target) {
                Ok(()) => target,
                Err(_) => path.to_path_buf(),
            };
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_written_at_once_get_their_own_text_whole() {
        let dir = std::env::temp_dir().join(format!("ft-write-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = |name: &str, n: usize| format!("{name} {n} ").repeat(2000 + n);
        std::thread::scope(|s| {
            for name in ["a.json", "a.txt", "a", "a.json"] {
                let dir = &dir;
                s.spawn(move || (0..50).for_each(|n| write_replace(&dir.join(name), &text(name, n)).unwrap()));
            }
        });
        for name in ["a.json", "a.txt", "a"] {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text(name, 49));
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "no temporary file is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_there_is_never_the_temporary_one() {
        let dir = std::env::temp_dir().join(format!("ft-write-replace-taken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        let count = || std::fs::read_dir(&dir).unwrap().count();
        // One like another writer's, and one that is named as such files used to be.
        let theirs = [temps(&path).next().unwrap(), dir.join("a.txt.tmp"), dir.join("a.json.tmp")];
        theirs.iter().for_each(|t| std::fs::write(t, "theirs").unwrap());
        write_replace(&path, "mine").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        assert!(theirs.iter().all(|t| std::fs::read_to_string(t).unwrap() == "theirs") && count() == 4);
        // Not written: nothing is left of it, and what was there stays.
        let folder = dir.join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(write_replace(&folder, "x").is_err() && folder.is_dir() && count() == 5);
        temps(&path).skip(1).for_each(|t| std::fs::create_dir(t).unwrap());
        assert_eq!(write_replace(&path, "x").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        // The longest name there may be.
        let long = dir.join("b".repeat(255));
        write_replace(&long, "long").unwrap();
        assert_eq!(std::fs::read_to_string(&long).unwrap(), "long");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! Where a received file goes. Its name comes from another device, so it is only ever taken as the name of something new
//! inside the folder the person chose.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};

use lang::tr;

/// Of one name, in the units Windows counts, UTF-16's. It takes 255; a number and `.part` may come behind.
const LONGEST: usize = 180;
const ENDING: usize = 24;
/// Components of a relative path, including the file name.
pub(crate) const DEEPEST: usize = 24;

/// The folders and the name in `name`, each a name Windows takes. What leads elsewhere is left out: `..`, a drive, the
/// root. There is always one at the end.
pub fn parts(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = name
        .split(['/', '\\'])
        .filter(|part| !matches!(part.trim(), "" | "." | ".."))
        .map(part)
        .collect();
    if parts.len() > DEEPEST {
        parts.drain(..parts.len() - DEEPEST);
    }
    if parts.is_empty() {
        parts.push(tr!("未命名", "Untitled").into());
    }
    parts
}

fn part(name: &str) -> String {
    let allowed = |c: char| match c {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let name: String = name.trim_start().chars().map(allowed).collect();
    let (stem, ending) = split(&name);
    // The ending stays when a long name is cut.
    let ending = cut(ending, ENDING);
    let stem = cut(stem, LONGEST - ending.encode_utf16().count());
    let name = format!("{stem}{ending}");
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return "_".into();
    }
    if is_device(name) {
        return format!("_{name}");
    }
    name.into()
}

/// As much of it as fits into `room` units.
fn cut(name: &str, room: usize) -> &str {
    let mut used = 0;
    let over = |(_, c): &(usize, char)| {
        used += c.len_utf16();
        used > room
    };
    match name.char_indices().find(over) {
        Some((at, _)) => &name[..at],
        None => name,
    }
}

/// `CON`, `COM1.txt` and the like: Windows opens the device, wherever the name is.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |of: &str| {
        let number = stem.strip_prefix(of).unwrap_or_default();
        let mut chars = number.chars();
        let one = matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³'));
        one && chars.next().is_none()
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || numbered("COM")
        || numbered("LPT")
}

/// The name and its ending with the dot. One that begins with its only dot has none.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

/// `name`, then `name (2)`, and so on.
fn numbered(name: &str, number: u32) -> String {
    match (number, split(name)) {
        (1, _) => name.into(),
        (n, (stem, ending)) => format!("{stem} ({n}){ending}"),
    }
}

fn first_free<T>(
    folder: &Path,
    name: &str,
    make: impl Fn(&Path) -> Result<T>,
) -> Result<(PathBuf, T)> {
    for number in 1..10_000 {
        let path = folder.join(numbered(name, number));
        match make(&path) {
            Ok(made) => return Ok((path, made)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            // A folder of that name, or a file that is just being deleted.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && path.exists() => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// A folder that was not there.
pub fn new_folder(within: &Path, name: &str) -> Result<PathBuf> {
    Ok(first_free(within, name, |path| std::fs::create_dir(path))?.0)
}

/// A file on its way. Under another name until it is whole, so that a part of one is never taken for it, and gone again
/// when it does not come to that.
pub struct Coming {
    file: Option<File>,
    /// None once it has its name: another file may have this one then.
    at: Option<PathBuf>,
    folder: PathBuf,
    name: String,
}

impl Coming {
    pub fn new(folder: PathBuf, name: &str) -> Result<Coming> {
        let new = |path: &Path| OpenOptions::new().write(true).create_new(true).open(path);
        let (at, file) = first_free(&folder, &format!("{name}.part"), new)?;
        Ok(Coming {
            file: Some(file),
            at: Some(at),
            folder,
            name: name.into(),
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.file
            .as_mut()
            .ok_or(ErrorKind::NotFound)?
            .write_all(bytes)
    }

    /// Gives it its name, or the next one that is free, and says where it is.
    pub fn finish(mut self, modified: Option<std::time::SystemTime>) -> Result<PathBuf> {
        let file = self.file.take().ok_or(ErrorKind::NotFound)?;
        let at = self.at.clone().ok_or(ErrorKind::NotFound)?;
        if let Some(time) = modified {
            let _ = file.set_modified(time);
        }
        drop(file);
        // Windows asks before it runs what came from elsewhere. A drive without such notes takes the file as it is.
        let mut note = at.clone().into_os_string();
        note.push(":Zone.Identifier");
        if std::fs::write(note, "[ZoneTransfer]\r\nZoneId=3\r\n").is_ok() {
            // The note is a change of the file as well.
            if let (Some(time), Ok(file)) = (modified, File::options().write(true).open(&at)) {
                let _ = file.set_modified(time);
            }
        }
        // `rename` writes over what is there, so it goes over an empty file that is made for it and is nobody else's.
        let new = |path: &Path| OpenOptions::new().write(true).create_new(true).open(path);
        let (path, mine) = first_free(&self.folder, &self.name, new)?;
        drop(mine);
        match std::fs::rename(&at, &path) {
            Ok(()) => {
                self.at = None;
                Ok(path)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        self.file = None;
        if let Some(at) = &self.at {
            let _ = std::fs::remove_file(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_name_leads_nowhere_else() {
        let cases = [
            ("a.txt", "a.txt"),
            ("照片/夏 天/1.jpg", "照片|夏 天|1.jpg"),
            ("../../etc/passwd", "etc|passwd"),
            (r"..\..\Windows\win.ini", "Windows|win.ini"),
            (r"C:\Users\a.txt", "C_|Users|a.txt"),
            ("/root", "root"),
            ("a.txt:Zone.Identifier", "a.txt_Zone.Identifier"),
            ("a. . ./b..", "a|b"),
            ("con", "_con"),
            ("COM1.txt", "_COM1.txt"),
            ("LPT¹", "_LPT¹"),
            ("nul .txt", "_nul .txt"),
            ("console.txt", "console.txt"),
            ("a\0b\n<c>.txt", "a_b__c_.txt"),
            (".gitignore", ".gitignore"),
            ("", "未命名"),
            ("../..", "未命名"),
            ("...", "_"),
        ];
        for (name, expected) in cases {
            assert_eq!(parts(name).join("|"), expected, "{name:?}");
        }
        assert_eq!(parts(&"a/".repeat(200)).len(), DEEPEST);
        let long = parts(&format!("{}.jpeg", "长".repeat(400))).remove(0);
        assert_eq!(long.chars().count(), LONGEST);
        assert!(long.ends_with("长.jpeg"));
        let long = parts(&format!("{}.txt", "🌸".repeat(125))).remove(0);
        assert_eq!(long.encode_utf16().count(), LONGEST);
        assert!(long.ends_with("🌸.txt"));
    }

    #[test]
    fn a_file_takes_the_next_free_name_and_writes_over_nothing() {
        let folder = Folder::new();
        std::fs::write(folder.0.join("a.txt"), "old").unwrap();
        std::fs::create_dir(folder.0.join("a (2).txt")).unwrap();
        let mut coming = Coming::new(folder.0.clone(), "a.txt").unwrap();
        coming.write(b"new").unwrap();
        assert!(folder.0.join("a.txt.part").exists());
        let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let path = coming.finish(Some(at)).unwrap();
        assert_eq!(path, folder.0.join("a (3).txt"));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read(folder.0.join("a.txt")).unwrap(), b"old");
        assert_eq!(path.metadata().unwrap().modified().unwrap(), at);
        let note = std::fs::read_to_string(folder.0.join("a (3).txt:Zone.Identifier"));
        assert!(note.unwrap().contains("ZoneId=3"));
        assert!(!folder.0.join("a.txt.part").exists());
    }

    #[test]
    fn what_did_not_come_whole_is_gone() {
        let folder = Folder::new();
        let mut coming = Coming::new(folder.0.clone(), "a.txt").unwrap();
        coming.write(b"half").unwrap();
        drop(coming);
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 0);
        assert_eq!(new_folder(&folder.0, "b").unwrap(), folder.0.join("b"));
        let second = new_folder(&folder.0, "b").unwrap();
        assert_eq!(second, folder.0.join("b (2)"));
    }
}

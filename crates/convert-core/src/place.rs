//! Where a result goes: beside its original, under a name nothing has. It is written under another name first and gets its own
//! when it is whole, so a name never stands for half a file.

use std::fs;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

use crate::{Failed, Go, Result};

/// Where Windows notes that a file is from the internet: what is made of it is, too.
const ZONE: &str = ":Zone.Identifier";
/// As many names are tried.
const NAMES: u32 = 10_000;

/// One file, made by `make` at the path it is given, where there is an empty one. It is beside the first of those it is made of
/// and has its name.
pub fn file(
    all: &[&Path],
    extension: &str,
    go: &Go,
    make: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    named(all, "", extension, go, make)
}

/// The same with `more` at the end of its name: what is of the same kind as its original is to be told from it.
pub fn named(
    all: &[&Path],
    more: &str,
    extension: &str,
    go: &Go,
    make: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let from = *all.first().ok_or(Failed::Unknown)?;
    let folder = from.parent().unwrap_or(Path::new("."));
    let stem = from.file_stem().unwrap_or_default().to_string_lossy() + more;
    let mut part = Part::new(folder, &stem)?;
    make(&part.path)?;
    go.on()?;
    mark(all, &part.path);
    for n in 0..NAMES {
        let to = folder.join(name(&stem, n, Some(extension)));
        match rename(&part.path, &to) {
            Ok(()) => {
                part.is_whole = true;
                return Ok(to);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists).into())
}

/// `count` files, each made by `make`, in a folder of their own; one alone as [`file`] does it.
pub fn several(
    from: &Path,
    extension: &str,
    count: usize,
    go: &Go,
    make: impl Fn(usize, &Path) -> Result<()>,
) -> Result<PathBuf> {
    if count == 0 {
        return Err(Failed::Damaged);
    }
    if count == 1 {
        return file(&[from], extension, go, |to| make(0, to));
    }
    let stem = from.file_stem().unwrap_or_default().to_string_lossy();
    let mut folder = Folder::new(from.parent().unwrap_or(Path::new(".")), &stem)?;
    let digits = count.to_string().len();
    for n in 0..count {
        go.on()?;
        let to = folder
            .path
            .join(format!("{stem}-{:0digits$}.{extension}", n + 1));
        folder.made.push(to.clone());
        make(n, &to)?;
        mark(&[from], &to);
    }
    go.on()?;
    folder.keep = true;
    Ok(std::mem::take(&mut folder.path))
}

fn name(stem: &str, n: u32, extension: Option<&str>) -> String {
    let again = if n == 0 {
        String::new()
    } else {
        format!(" ({n})")
    };
    let extension = extension.map_or(String::new(), |e| format!(".{e}"));
    format!("{stem}{again}{extension}")
}

/// Fails when there is one of that name, whoever made it and when.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both end with a zero and outlive the call.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )?;
    }
    Ok(())
}

/// Of several the one that Windows trusts least. Not on every drive there is a place for it, and nothing is lost without.
fn mark(from: &[&Path], to: &Path) {
    let zone = |p: &Path| {
        let mut p = p.as_os_str().to_owned();
        p.push(ZONE);
        p
    };
    let said = from.iter().filter_map(|from| fs::read(zone(from)).ok());
    if let Some(said) = said.max_by_key(|said| number(said)) {
        let _ = fs::write(zone(to), said);
    }
}

/// The higher, the farther away: 3 is the internet, 4 what is known to be bad.
fn number(said: &[u8]) -> Option<u32> {
    // Windows takes it in both ways it writes text.
    let said = match said.strip_prefix(b"\xFF\xFE") {
        Some(wide) => {
            let wide = wide.as_chunks::<2>().0.iter();
            String::from_utf16_lossy(&wide.map(|two| u16::from_le_bytes(*two)).collect::<Vec<_>>())
        }
        None => String::from_utf8_lossy(said).into_owned(),
    };
    let said = said.trim_start_matches('\u{FEFF}');
    let is_start = |l: &&str| l.eq_ignore_ascii_case("[ZoneTransfer]");
    let mut lines = said.lines().map(str::trim).skip_while(|l| !is_start(l));
    lines.next()?;
    let mut lines = lines
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='));
    let (_, number) = lines.find(|(name, _)| name.trim().eq_ignore_ascii_case("ZoneId"))?;
    number.trim().parse().ok()
}

/// A file that is gone with this, unless it got another name. Then this one may be somebody else's already.
struct Part {
    path: PathBuf,
    is_whole: bool,
}

impl Part {
    /// It is there from now on, so that nobody else has this name and nothing of others is written over or taken away.
    fn new(folder: &Path, stem: &str) -> Result<Part> {
        let process = std::process::id();
        for n in 0..NAMES {
            let path = folder.join(format!("~{stem}.{process}-{n}.part"));
            match fs::File::create_new(&path) {
                Ok(_) => {
                    return Ok(Part {
                        path,
                        is_whole: false,
                    })
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists).into())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.is_whole {
            take_away(&self.path);
        }
    }
}

/// A program that was stopped can still have it open for a moment, as one that looks for viruses can.
pub(crate) fn take_away(file: &Path) {
    const TRIES: u32 = 40;
    for _ in 0..TRIES {
        match fs::remove_file(file) {
            // It is in use, by one that does not share it.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            _ => return,
        }
    }
}

/// A new folder that is gone with this unless it is to be kept, with the files that were made for it and no others.
pub struct Folder {
    path: PathBuf,
    made: Vec<PathBuf>,
    pub keep: bool,
}

impl Folder {
    /// For the pictures of what is made of `from`.
    pub fn beside(from: &Path) -> Result<Folder> {
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        let folder = from.parent().unwrap_or(Path::new("."));
        Folder::new(folder, &format!("{stem}.files"))
    }

    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// A new file in it, that came with `from`.
    pub fn put(&mut self, name: &str, bytes: &[u8], from: &Path) -> Result<()> {
        let to = self.path.join(name);
        let mut file = fs::File::create_new(&to)?;
        self.made.push(to.clone());
        file.write_all(bytes)?;
        drop(file);
        mark(&[from], &to);
        Ok(())
    }

    fn new(beside: &Path, stem: &str) -> Result<Folder> {
        for n in 0..NAMES {
            let path = beside.join(name(stem, n, None));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Folder {
                        path,
                        made: Vec::new(),
                        keep: false,
                    })
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists).into())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !self.keep {
            for file in &self.made {
                take_away(file);
            }
            let _ = fs::remove_dir(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_is_what_stands_in_its_part() {
        assert_eq!(number(b"[ZoneTransfer]\r\nZoneId=3\r\n"), Some(3));
        let other = b"[Other]\r\nZoneId=4\r\n[zonetransfer]\r\nHostUrl=a\r\nzoneid = 1\r\n";
        assert_eq!(number(other), Some(1));
        assert_eq!(number(b"[ZoneTransfer]\r\n[Other]\r\nZoneId=4\r\n"), None);
        assert_eq!(number(b"ZoneId=4"), None);
        let marked = "\u{FEFF}[ZoneTransfer]\r\nZoneId=3\r\n";
        assert_eq!(number(marked.as_bytes()), Some(3));
        let wide: Vec<u8> = marked.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(number(&wide), Some(3));
    }

    #[test]
    fn what_got_its_name_is_not_taken_away() {
        let folder = std::env::temp_dir().join(format!("convert-place-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let mut one = Part::new(&folder, "a").unwrap();
        rename(&one.path, &folder.join("a.jpg")).unwrap();
        one.is_whole = true;
        let two = Part::new(&folder, "a").unwrap();
        assert_eq!(one.path, two.path);
        drop(one);
        assert!(two.path.exists());
        let path = two.path.clone();
        drop(two);
        assert!(!path.exists());
        fs::remove_dir_all(folder).unwrap();
    }
}

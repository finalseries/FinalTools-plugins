//! Where a result goes: beside its original, under a name nothing has. It is written under another name first and gets its own
//! when it is whole, so a name never stands for half a file.

use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

use crate::{Failed, Go, Result};

/// Where Windows notes that a file is from the internet: what is made of it is, too.
const ZONE: &str = ":Zone.Identifier";
/// As many names are tried.
const NAMES: u32 = 10_000;

/// One file, made by `make` at the path it is given.
pub fn file(
    from: &Path,
    extension: &str,
    go: &Go,
    make: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let folder = from.parent().unwrap_or(Path::new("."));
    let stem = from.file_stem().unwrap_or_default().to_string_lossy();
    let part = Part(folder.join(format!(
        "~{stem}.{}-{:?}.part",
        std::process::id(),
        std::thread::current().id()
    )));
    make(&part.0)?;
    go.on()?;
    mark(from, &part.0);
    for n in 0..NAMES {
        let to = folder.join(name(&stem, n, Some(extension)));
        match rename(&part.0, &to) {
            Ok(()) => return Ok(to),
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
        return file(from, extension, go, |to| make(0, to));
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
        mark(from, &to);
    }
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

/// Not on every drive there is a place for it, and nothing is lost without.
fn mark(from: &Path, to: &Path) {
    let zone = |p: &Path| {
        let mut p = p.as_os_str().to_owned();
        p.push(ZONE);
        p
    };
    if let Ok(said) = fs::read(zone(from)) {
        let _ = fs::write(zone(to), said);
    }
}

/// A file that is gone with this, unless it got another name.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A new folder that is gone with this unless it is to be kept, with the files that were made for it and no others.
struct Folder {
    path: PathBuf,
    made: Vec<PathBuf>,
    keep: bool,
}

impl Folder {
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
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(&self.path);
        }
    }
}

//! A folder that is held is the one that was looked at, for as long as it is held: it can be neither renamed nor removed.
//! What is removed from it or gets another name is asked first where it is, as an empty folder can still be made a way to
//! another one.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Wdk::Storage::FileSystem::{
    FileRenameInformationEx, NtSetInformationFile, FILE_RENAME_IGNORE_READONLY_ATTRIBUTE,
    FILE_RENAME_INFORMATION, FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS,
};
use windows::Win32::Foundation::{
    RtlNtStatusToDosError, ERROR_REPARSE_POINT_ENCOUNTERED, ERROR_SHARING_VIOLATION, GENERIC_WRITE,
    HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfoEx, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

use crate::system;

pub struct Held {
    path: PathBuf,
    file: File,
    _above: Option<Box<Held>>,
}

fn leads_elsewhere() -> io::Error {
    io::Error::from_raw_os_error(ERROR_REPARSE_POINT_ENCOUNTERED.0 as i32)
}

/// The path of what is open, without any way to another folder in it.
pub fn place(of: &File) -> io::Result<PathBuf> {
    let mut path = vec![0; 1 << 15];
    // SAFETY: the handle is open, and the buffer outlives the call.
    let long = unsafe {
        GetFinalPathNameByHandleW(HANDLE(of.as_raw_handle()), &mut path, FILE_NAME_NORMALIZED)
    } as usize;
    match long {
        0 => Err(io::Error::last_os_error()),
        _ if long > path.len() => Err(io::Error::other("the path is too long")),
        _ => Ok(OsString::from_wide(&path[..long]).into()),
    }
}

impl Held {
    /// Fails for a way to another folder, and while somebody else may be changing what the folder is.
    /// `above` is the folder it is in, which is held with it.
    pub fn new(folder: &Path, above: Option<&Path>) -> io::Result<Held> {
        Held::with(folder, above, 0)
    }

    /// `rights` are what is to be done with [`Held::handle`] besides.
    pub fn with(folder: &Path, above: Option<&Path>, rights: u32) -> io::Result<Held> {
        // So long somebody may be giving something in it another name.
        const TRIES: u32 = 5;
        let above = above.map(|a| Held::new(a, None)).transpose()?;
        let mut how = File::options();
        how.access_mode(FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0 | READ_CONTROL.0 | rights)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);
        let busy = Some(ERROR_SHARING_VIOLATION.0 as i32);
        let mut tries = 1;
        let file = loop {
            match how.open(folder) {
                Err(e) if e.raw_os_error() == busy && tries < TRIES => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                file => break file?,
            }
        };
        if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(leads_elsewhere());
        }
        Ok(Held {
            path: place(&file)?,
            file,
            _above: above.map(Box::new),
        })
    }

    pub fn handle(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }

    /// Makes the file `name`, which there is not yet. `path` is how it is reached. With `moves` it can be given its last name
    /// ([`rename`]) and removed ([`delete`]) by what it is opened with, and by nothing else meanwhile: nor does anything else
    /// write to it. Without it what is written comes at the end, whoever else writes to it.
    pub fn make(&self, path: &Path, name: &str, moves: bool) -> io::Result<File> {
        let mut how = File::options();
        match moves {
            true => how
                .write(true)
                .access_mode(GENERIC_WRITE.0 | DELETE.0 | FILE_READ_ATTRIBUTES.0)
                .share_mode(FILE_SHARE_READ.0),
            false => how.append(true),
        };
        let file = how.create_new(true).open(path)?;
        match self.has(&file, name) {
            Ok(()) => Ok(file),
            Err(e) => {
                let _ = delete(&file);
                Err(e)
            }
        }
    }

    /// Opens the file `name` to read it, or to write at its end. None when it is not this account's alone: others may read
    /// it or write to it, or it may be a file of another place as well, as one is that has several names or leads to one.
    pub fn open(&self, path: &Path, name: &str, appends: bool) -> io::Result<Option<File>> {
        let file = File::options()
            .read(!appends)
            .append(appends)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)?;
        self.has(&file, name)?;
        Ok(is_own(&file)?.then_some(file))
    }

    /// Removes the file `name` that is in this folder and in no other. `path` is how it is reached.
    pub fn remove(&self, path: &Path, name: &str) -> io::Result<()> {
        let file = to_delete(path, false)?;
        self.has(&file, name)?;
        delete(&file)
    }

    /// Gives `name` the name `to`, if nothing has that. `path` is how it is reached.
    pub fn rename(&self, path: &Path, name: &str, to: &str) -> io::Result<()> {
        let file = itself(path)?;
        self.has(&file, name)?;
        rename(&file, to, false)
    }

    /// Fails unless that is what is open.
    fn has(&self, file: &File, name: &str) -> io::Result<()> {
        let here = self.path.join(name);
        match place(file)?
            .as_os_str()
            .eq_ignore_ascii_case(here.as_os_str())
        {
            true => Ok(()),
            false => Err(leads_elsewhere()),
        }
    }
}

/// Whether what [`Held::open`] has opened still is this account's alone.
pub fn is_own(file: &File) -> io::Result<bool> {
    let handle = HANDLE(file.as_raw_handle());
    let mut of = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and the structure outlives the call.
    unsafe { GetFileInformationByHandle(handle, &mut of) }
        .map_err(|_| io::Error::last_os_error())?;
    let is_way = of.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
    Ok(!is_way && of.nNumberOfLinks == 1 && system::is_of_one(handle))
}

/// Removes the folder if nothing is in it. A way to another one stays, as whoever made it wants it there.
pub fn remove_empty(folder: &Path) -> io::Result<()> {
    let file = to_delete(folder, true)?;
    match file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 {
        0 => delete(&file),
        _ => Err(leads_elsewhere()),
    }
}

/// Opens it so that nobody can move it or give it another name meanwhile: what is looked at then is what is changed.
fn itself(path: &Path) -> io::Result<File> {
    File::options()
        .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

/// Whether another program has it open and lets nobody remove it. Not when this account may not do that at all.
pub fn is_busy(path: &Path) -> bool {
    let busy = Some(ERROR_SHARING_VIOLATION.0 as i32);
    itself(path).is_err_and(|e| e.raw_os_error() == busy)
}

/// Fails when a file is there in the place of a folder, or the other way round.
fn to_delete(path: &Path, is_folder: bool) -> io::Result<File> {
    let file = itself(path)?;
    let is = file.metadata()?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    match is == is_folder {
        true => Ok(file),
        false => Err(ErrorKind::InvalidInput.into()),
    }
}

pub fn delete(file: &File) -> io::Result<()> {
    let how = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    // SAFETY: the handle is open with the right for it, and what is handed over is as long as said.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfoEx,
            (&raw const how).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    }
    .map_err(|_| io::Error::last_os_error())
}

/// A name without a folder in it stays in the one the file is in, wherever that is by now. Only this way of asking Windows
/// takes it as it is: the others make a whole path of it first. With `replaces` it takes the place of what has the name.
pub fn rename(file: &File, to: &str, replaces: bool) -> io::Result<()> {
    const NAME: usize = offset_of!(FILE_RENAME_INFORMATION, FileName);
    let name: Vec<u16> = to.encode_utf16().collect();
    let long = NAME + size_of_val(&name[..]);
    // On a boundary for the handle in it, and all of it zero: so no folder is named.
    let mut how = vec![0u64; long.max(size_of::<FILE_RENAME_INFORMATION>()).div_ceil(8)];
    let of = how.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut said = IO_STATUS_BLOCK::default();
    // SAFETY: the buffer is as long as said, with room for the name behind what is in front of it; all outlive the call,
    // and the handle is open with the right for it.
    let done = unsafe {
        if replaces {
            (*of).Anonymous.Flags = FILE_RENAME_REPLACE_IF_EXISTS
                | FILE_RENAME_POSIX_SEMANTICS
                | FILE_RENAME_IGNORE_READONLY_ATTRIBUTE;
        }
        (*of).FileNameLength = size_of_val(&name[..]) as u32;
        let place = of.cast::<u8>().add(NAME).cast::<u16>();
        place.copy_from_nonoverlapping(name.as_ptr(), name.len());
        NtSetInformationFile(
            HANDLE(file.as_raw_handle()),
            &mut said,
            of.cast(),
            (size_of_val(&how[..])) as u32,
            FileRenameInformationEx,
        )
    };
    if done.is_ok() {
        return Ok(());
    }
    // SAFETY: a call by value.
    let code = unsafe { RtlNtStatusToDosError(done) };
    Err(io::Error::from_raw_os_error(code as i32))
}

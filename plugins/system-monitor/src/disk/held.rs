//! A folder that is held is the one that was looked at, for as long as it is held: it can be neither renamed nor removed.
//! What is removed from it is asked first where it is, as an empty folder can still be made a way to another one.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_REPARSE_POINT_ENCOUNTERED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfoEx, GetFinalPathNameByHandleW, MoveFileExW, SetFileInformationByHandle,
    DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

/// Gives a file another name, and never takes one that a file has already: Windows makes no difference between large and
/// small letters, which a list of names does.
pub fn rename_to_new(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    // SAFETY: both names outlive the call.
    let done = unsafe { MoveFileExW(&from, &to, Default::default()) };
    done.map_err(|_| io::Error::last_os_error())
}

pub struct Held {
    path: PathBuf,
    _file: File,
}

fn leads_elsewhere() -> io::Error {
    io::Error::from_raw_os_error(ERROR_REPARSE_POINT_ENCOUNTERED.0 as i32)
}

/// The path of what is open, without any way to another folder in it.
fn place(of: &File) -> io::Result<PathBuf> {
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
    pub fn new(folder: &Path) -> io::Result<Held> {
        let file = File::options()
            .access_mode(FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(folder)?;
        if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(leads_elsewhere());
        }
        Ok(Held {
            path: place(&file)?,
            _file: file,
        })
    }

    /// Removes the file `name` that is in this folder and in no other. `path` is how it is reached.
    pub fn remove(&self, path: &Path, name: &str) -> io::Result<()> {
        let file = to_delete(path, false)?;
        let is_here = place(&file)?
            .as_os_str()
            .eq_ignore_ascii_case(self.path.join(name).as_os_str());
        match is_here {
            true => delete(&file),
            false => Err(leads_elsewhere()),
        }
    }
}

/// Removes the folder if nothing is in it. A way to another one stays, as whoever made it wants it there.
pub fn remove_empty(folder: &Path) -> io::Result<()> {
    let file = to_delete(folder, true)?;
    match file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 {
        0 => delete(&file),
        _ => Err(leads_elsewhere()),
    }
}

/// Opens it so that nobody can move it or give it another name meanwhile: what is looked at then is what is deleted. Fails
/// when a file is there in the place of a folder, or the other way round.
fn to_delete(path: &Path, is_folder: bool) -> io::Result<File> {
    let file = File::options()
        .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let is = file.metadata()?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    match is == is_folder {
        true => Ok(file),
        false => Err(ErrorKind::InvalidInput.into()),
    }
}

fn delete(file: &File) -> io::Result<()> {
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

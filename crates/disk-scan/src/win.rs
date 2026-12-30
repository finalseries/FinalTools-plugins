//! What is asked of Windows: folders, and what a drive is. No file is ever opened.

use std::ffi::OsString;
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FileIdBothDirectoryInfo, FindClose, FindFirstFileW, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, SYNCHRONIZE,
    WIN32_FIND_DATAW,
};
use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
use windows::Win32::System::IO::{CancelSynchronousIo, DeviceIoControl};

/// A whole number of 8 bytes, as the structures in it have to stand at such places.
pub type Buffer = Vec<u64>;

/// 64 KB: some network drives refuse more, and it is several hundred names.
pub fn buffer() -> Buffer {
    vec![0; 8192]
}

/// The attributes of a folder whose names are kept elsewhere: reading them could fetch them. Windows
/// tells the last two only to one who reads the folder over it.
const AWAY: u32 = FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

/// The bit of a kind of link that stands for something else than this folder.
/// https://learn.microsoft.com/en-us/windows/win32/api/winnt/nf-winnt-isreparsetagnamesurrogate
const SURROGATE: u32 = 0x2000_0000;

/// One name in a folder.
pub struct Seen<'a> {
    /// UTF-16, two bytes each.
    pub name: &'a [u8],
    attributes: u32,
    /// Of a link this is its kind.
    link: u32,
    /// Its number on the drive, the same for all names of one file.
    pub number: u64,
    /// What it takes on the disk.
    pub size: u64,
}

impl Seen<'_> {
    pub fn is_folder(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }

    /// Whether the names in this folder are its own and here, so that they may be read.
    pub fn may_enter(&self) -> bool {
        let link = self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
        self.is_folder() && self.attributes & AWAY == 0 && !(link && self.link & SURROGATE != 0)
    }
}

/// The form of a full path that has no limit of its length and is taken letter by letter.
pub fn long(path: &Path) -> Vec<u16> {
    let given: Vec<u16> = path.as_os_str().encode_wide().collect();
    let text = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    if given.starts_with(&text(r"\\?\")) || given.starts_with(&text(r"\\.\")) {
        return given;
    }
    match given.strip_prefix(&text(r"\\")[..]) {
        Some(share) => [&text(r"\\?\UNC\"), share].concat(),
        None => [text(r"\\?\"), given].concat(),
    }
}

/// `path` ends with a NUL.
fn open(path: &[u16], access: u32, flags: FILE_FLAGS_AND_ATTRIBUTES) -> io::Result<OwnedHandle> {
    assert_eq!(path.last(), Some(&0));
    // SAFETY: the text ends with a NUL and outlives the call; the new handle has one owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
    unsafe {
        let new = CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | flags,
            None,
        )?;
        Ok(OwnedHandle::from_raw_handle(new.0))
    }
}

/// Opens a folder for the names in it. `path` is a long one with a NUL at its end. `follow`: where a
/// link leads to, rather than the link.
pub fn open_folder(path: &[u16], follow: bool) -> io::Result<OwnedHandle> {
    let link = if follow {
        FILE_FLAGS_AND_ATTRIBUTES(0)
    } else {
        FILE_FLAG_OPEN_REPARSE_POINT
    };
    open(path, FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0, link)
}

/// Makes sure that this is a folder whose names are here, and following links to it fetches nothing.
pub fn check_folder(path: &Path) -> io::Result<()> {
    if is_away(path) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let long: Vec<u16> = long(path).into_iter().chain([0]).collect();
    // Only what it is gets asked: with the right to list, a file would be opened for its content.
    let f = open(
        &long,
        FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0,
        FILE_FLAG_OPEN_NO_RECALL,
    )?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and the structure is written whole.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info)? };
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    // A link may lead to a folder that is kept elsewhere.
    match final_path(&f) {
        Some(real) if is_away(&real) => Err(io::ErrorKind::Unsupported.into()),
        _ => Ok(()),
    }
}

/// Whether this folder or one over it is kept elsewhere, as far as this person may see.
fn is_away(path: &Path) -> bool {
    // From the drive down, so that nothing is asked about what is in such a folder.
    let mut over: Vec<&Path> = path
        .ancestors()
        .filter(|p| p.file_name().is_some())
        .collect();
    over.reverse();
    over.into_iter().any(|p| {
        let name: Vec<u16> = long(p).into_iter().chain([0]).collect();
        let mut found = WIN32_FIND_DATAW::default();
        // SAFETY: the text ends with a NUL and outlives the call, the structure is written whole,
        // and the handle is closed once.
        let asked = unsafe {
            FindFirstFileW(PCWSTR(name.as_ptr()), &mut found).map(|h| drop(FindClose(h)))
        };
        asked.is_ok() && found.dwFileAttributes & AWAY != 0
    })
}

fn final_path(f: &OwnedHandle) -> Option<PathBuf> {
    let mut path = vec![0u16; 40_000];
    // SAFETY: the handle is open and the call writes at most as many characters as the slice has.
    let len = unsafe {
        GetFinalPathNameByHandleW(HANDLE(f.as_raw_handle()), &mut path, FILE_NAME_NORMALIZED)
    };
    let path = path.get(..len as usize)?;
    (!path.is_empty()).then(|| OsString::from_wide(path).into())
}

/// How many file records an NTFS drive of this computer has room for in its table: their numbers are
/// all below. `None` for every other drive.
pub fn records(folder: &OwnedHandle) -> Option<u64> {
    let (mut data, mut len) = (NTFS_VOLUME_DATA_BUFFER::default(), 0);
    // SAFETY: the handle is open and the call writes at most the size of the structure.
    // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_get_ntfs_volume_data
    unsafe {
        DeviceIoControl(
            HANDLE(folder.as_raw_handle()),
            FSCTL_GET_NTFS_VOLUME_DATA,
            None,
            0,
            Some((&raw mut data).cast()),
            size_of_val(&data) as u32,
            Some(&mut len),
            None,
        )
    }
    .ok()?;
    let table = u64::try_from(data.MftValidDataLength).ok()?;
    table.checked_div(data.BytesPerFileRecordSegment.into())
}

/// Whether this error says that there is no such folder any more.
pub fn is_gone(e: &io::Error) -> bool {
    // The code of Windows, by itself or in an HRESULT.
    let code = e.raw_os_error().map(|c| {
        if c as u32 >> 16 == 0x8007 {
            c & 0xFFFF
        } else {
            c
        }
    });
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_DIRECTORY]
        .iter()
        .any(|gone| code == Some(gone.0 as i32))
}

/// The bytes at `at`, or an error when the structure they should be in was cut.
fn bytes<const N: usize>(d: &[u8], at: usize) -> io::Result<[u8; N]> {
    let found = d.get(at..).and_then(|d| d.first_chunk()).copied();
    found.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Calls `each` with what is in an open folder, and `go_on` before every part Windows is asked for.
pub fn entries(
    folder: &OwnedHandle,
    buf: &mut Buffer,
    go_on: impl Fn() -> bool,
    mut each: impl FnMut(Seen),
) -> io::Result<()> {
    while go_on() {
        // SAFETY: the handle is open and the call writes at most the length of the buffer, which is
        // aligned to 8 bytes.
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex
        let more = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(folder.as_raw_handle()),
                FileIdBothDirectoryInfo,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf[..]) as u32,
            )
        };
        match more {
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(()),
            more => more?,
        }
        // SAFETY: the same memory, borrowed as long; any numbers are bytes.
        let part =
            unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), size_of_val(&buf[..])) };
        one_part(part, &mut each)?;
    }
    Ok(())
}

fn one_part(mut d: &[u8], each: &mut impl FnMut(Seen)) -> io::Result<()> {
    type Info = FILE_ID_BOTH_DIR_INFO;
    loop {
        let four = |at| Ok::<_, io::Error>(u32::from_le_bytes(bytes(d, at)?));
        let eight = |at| Ok::<_, io::Error>(u64::from_le_bytes(bytes(d, at)?));
        let next = four(offset_of!(Info, NextEntryOffset))? as usize;
        let len = four(offset_of!(Info, FileNameLength))? as usize;
        let at = offset_of!(Info, FileName);
        let name = d.get(at..at + len).ok_or(io::ErrorKind::InvalidData)?;
        if name != b".\0" && name != b".\0.\0" {
            each(Seen {
                name,
                attributes: four(offset_of!(Info, FileAttributes))?,
                link: four(offset_of!(Info, EaSize))?,
                number: eight(offset_of!(Info, FileId))?,
                size: eight(offset_of!(Info, AllocationSize))?,
            });
        }
        if next == 0 {
            return Ok(());
        }
        d = d.get(next..).ok_or(io::ErrorKind::InvalidData)?;
    }
}

/// For a thread somebody waits for the end of: what it waits for Windows to do ends, should a drive not
/// answer.
pub fn hurry(thread: &JoinHandle<()>) {
    let thread = HANDLE(thread.as_raw_handle());
    // SAFETY: the handle is the thread's own and open as long as it is borrowed.
    let _ = unsafe { CancelSynchronousIo(thread) };
}

//! What is asked of Windows. Nothing else in this crate is `unsafe`. Errors are its numbers.

use std::ffi::{c_void, OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::core::{Error, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FileFullDirectoryInformation, NtCreateFile, NtQueryDirectoryFile, FILE_DIRECTORY_FILE,
    FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_REPARSE_POINT,
    FILE_OPEN_REQUIRING_OPLOCK, FILE_SEQUENTIAL_ONLY, FILE_SYNCHRONOUS_IO_NONALERT,
    NTCREATEFILE_CREATE_OPTIONS,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Diagnostics::Debug::{
    SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::ErrorReporting::{
    WerSetFlags, WER_FAULT_REPORTING, WER_FAULT_REPORTING_FLAG_NOHEAP, WER_FAULT_REPORTING_NO_UI,
};
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentThread, ProcessPowerThrottling, ResetEvent,
    SetEvent, SetProcessInformation, SetThreadPriority, WaitForMultipleObjects,
    WaitForSingleObject, INFINITE, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::System::IO::{
    CancelIoEx, DeviceIoControl, GetOverlappedResult, IO_STATUS_BLOCK, OVERLAPPED,
};

use crate::facts::{DriveKind, Space};
use crate::shortcut::Words;

/// Not in the bindings. Who opens like this asks for an oplock next, and is refused where that would take away another's.
/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>
const FILE_FLAG_OPEN_REQUIRING_OPLOCK: FILE_FLAGS_AND_ATTRIBUTES =
    FILE_FLAGS_AND_ATTRIBUTES(0x0004_0000);
/// Everybody else may read, write, rename and delete.
const EVERYTHING: FILE_SHARE_MODE =
    FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);
/// A reparse point's tag has this bit when it stands for another file or folder: a link, a mount point.
const NAME_SURROGATE: u32 = 0x2000_0000;

pub const DIRECTORY: u32 = FILE_ATTRIBUTE_DIRECTORY.0;
/// Opening the file fetches it. Only the folder it is in says so.
pub const RECALL_ON_OPEN: u32 = FILE_ATTRIBUTE_RECALL_ON_OPEN.0;

fn number(error: &Error) -> u32 {
    WIN32_ERROR::from_error(error).map_or(u32::MAX, |e| e.0)
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// How this process is to end when it must: no box on the screen, neither for a crash nor for a drive without a disk, and
/// no report with its memory in it.
pub fn quiet() {
    // SAFETY: both set flags of this process.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        // Windows looks at an `abort` whatever the mode is (`WerFault.exe`). It is not to take the heap, where the file is.
        let _ = WerSetFlags(WER_FAULT_REPORTING(
            WER_FAULT_REPORTING_FLAG_NOHEAP.0 | WER_FAULT_REPORTING_NO_UI,
        ));
    };
    std::panic::set_hook(Box::new(|_| ()));
}

/// Takes this process's standard output for its one owner. What a decoder prints goes nowhere, instead of among what is said
/// over it.
pub fn take_output() -> Option<std::fs::File> {
    // SAFETY: the handle is the process's own, valid unless null or -1, and taken out of its place before the one `File`
    // that closes it is made.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE).ok()?;
        if output.is_invalid() || SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default()).is_err() {
            return None;
        }
        Some(std::fs::File::from_raw_handle(output.0))
    }
}

/// The two ends of a pipe, to read and to write. So much may be on its way before whoever writes has to wait.
pub fn pipe(room: u32) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut from, mut to) = (HANDLE::default(), HANDLE::default());
    // SAFETY: both are owned from here on.
    unsafe {
        CreatePipe(&mut from, &mut to, None, room)?;
        Ok((
            OwnedHandle::from_raw_handle(from.0),
            OwnedHandle::from_raw_handle(to.0),
        ))
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn RtlSetProcessPlaceholderCompatibilityMode(mode: i8) -> i8;
    fn RtlGetLastNtStatus() -> i32;
}

/// Files that are not all here look like it to this process. Windows hides it from some programs, and would from this one
/// if it took it for one of them.
/// <https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/nf-ntifs-rtlsetprocessplaceholdercompatibilitymode>
pub fn see_what_is_online() {
    const PHCM_EXPOSE_PLACEHOLDERS: i8 = 2;
    // SAFETY: sets a mode of this process.
    unsafe { RtlSetProcessPlaceholderCompatibilityMode(PHCM_EXPOSE_PLACEHOLDERS) };
}

/// What a folder says of a file in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub attributes: u32,
    /// Of its reparse point, if it has one.
    pub tag: u32,
    /// These may be late, for a file that is open to be written.
    pub size: u64,
    pub created: u64,
    pub modified: u64,
}

impl Entry {
    /// Where no more than this is known.
    pub const fn of(attributes: u32, tag: u32) -> Entry {
        Entry {
            attributes,
            tag,
            size: 0,
            created: 0,
            modified: 0,
        }
    }

    pub fn is_folder(self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }

    pub fn is_reparse(self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    }

    /// Whether it stands for another file or folder.
    pub fn is_link(self) -> bool {
        self.is_reparse() && is_link_tag(self.tag)
    }

    pub fn is_online(self) -> bool {
        is_online(self.attributes)
    }
}

pub fn is_link_tag(tag: u32) -> bool {
    tag & NAME_SURROGATE != 0
}

/// Whether reading a file with these attributes fetches it, or part of it, from elsewhere.
/// <https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants>
pub fn is_online(attributes: u32) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & away.0 != 0
}

/// Asks the folder for the file at `path`, which is not opened: the one look that fetches nothing, and the only one that
/// sees `FILE_ATTRIBUTE_RECALL_ON_OPEN`.
pub fn entry(path: &OsStr) -> Result<Entry, u32> {
    let mut found = WIN32_FIND_DATAW::default();
    // SAFETY: the path is NUL terminated and has no wildcard (`Location` lets none in), and the data is of the kind that
    // `FindExInfoBasic` fills. The search is closed at once.
    unsafe {
        let search = FindFirstFileExW(
            &HSTRING::from(path),
            FindExInfoBasic,
            std::ptr::from_mut(&mut found).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_FLAGS(0),
        )
        .map_err(|e| number(&e))?;
        let _ = FindClose(search);
    }
    let attributes = found.dwFileAttributes;
    let has_tag = attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
    let tag = if has_tag { found.dwReserved0 } else { 0 };
    Ok(Entry {
        attributes,
        tag,
        size: join(found.nFileSizeHigh, found.nFileSizeLow),
        created: time(found.ftCreationTime),
        modified: time(found.ftLastWriteTime),
    })
}

/// Opens what is at `path` itself, a link as a link, for its attributes only.
pub fn open_facts(path: &OsStr) -> Result<OwnedHandle, u32> {
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    open(path, FILE_READ_ATTRIBUTES.0, flags)
}

fn open(path: &OsStr, access: u32, flags: FILE_FLAGS_AND_ATTRIBUTES) -> Result<OwnedHandle, u32> {
    // SAFETY: the path is NUL terminated; the handle has one owner from here on.
    unsafe {
        let opened = CreateFileW(
            &HSTRING::from(path),
            access,
            EVERYTHING,
            None,
            OPEN_EXISTING,
            flags,
            None,
        );
        match opened {
            Ok(handle) => Ok(OwnedHandle::from_raw_handle(handle.0)),
            Err(error) => {
                // One that is deleted and not gone yet is "access denied" to most callers.
                const STATUS_DELETE_PENDING: i32 = 0xC000_0056_u32 as i32;
                let going = RtlGetLastNtStatus() == STATUS_DELETE_PENDING;
                Err(if going {
                    ERROR_FILE_NOT_FOUND.0
                } else {
                    number(&error)
                })
            }
        }
    }
}

/// The error for a name with a link in it, where none is gone through.
pub const LINK_ON_THE_WAY: u32 = ERROR_REPARSE_POINT_ENCOUNTERED.0;
const LISTED: u32 = FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0;

/// Opens what is called `name` in an open folder, or further down in it where that is several names. No link is gone
/// through, of whatever kind: a name with one on the way is [`LINK_ON_THE_WAY`], and so is a link itself unless the options
/// say that it is opened as one. Windows sees to that while it opens, so nobody can put a link there in between.
/// <https://learn.microsoft.com/en-us/windows/win32/api/ntdef/nf-ntdef-initializeobjectattributes>
fn open_under(
    folder: &OwnedHandle,
    name: &OsStr,
    access: u32,
    options: NTCREATEFILE_CREATE_OPTIONS,
) -> Result<OwnedHandle, u32> {
    let mut name: Vec<u16> = name.encode_wide().collect();
    let name = counted(&mut name)?;
    let what = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: raw(folder),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        ..OBJECT_ATTRIBUTES::default()
    };
    let (mut opened, mut status) = (HANDLE::default(), IO_STATUS_BLOCK::default());
    // SAFETY: the folder is open, and the name and all structures outlive the call. The handle has one owner from here on.
    unsafe {
        let done = NtCreateFile(
            &mut opened,
            FILE_ACCESS_RIGHTS(access),
            &what,
            &mut status,
            None,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            EVERYTHING,
            FILE_OPEN,
            options,
            None,
            0,
        );
        nt(done)?;
        Ok(OwnedHandle::from_raw_handle(opened.0))
    }
}

/// `name` as the calls want it that go by its length. It is good as long as `name` stays.
fn counted(name: &mut [u16]) -> Result<UNICODE_STRING, u32> {
    let length = u16::try_from(size_of_val(name)).map_err(|_| ERROR_FILENAME_EXCED_RANGE.0)?;
    Ok(UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: PWSTR(name.as_mut_ptr()),
    })
}

/// The error that [`open`] would give.
fn nt(status: NTSTATUS) -> Result<(), u32> {
    match status {
        status if status.is_ok() => Ok(()),
        STATUS_DELETE_PENDING => Err(ERROR_FILE_NOT_FOUND.0),
        STATUS_REPARSE_POINT_ENCOUNTERED => Err(LINK_ON_THE_WAY),
        // SAFETY: only looks the number up.
        status => Err(unsafe { RtlNtStatusToDosError(status) }),
    }
}

/// Opens the root of a disk for [`entry_in`] and the like.
pub fn open_root(path: &OsStr) -> Result<OwnedHandle, u32> {
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    listed(|access| open(path, access, flags))
}

/// Opens the folder `name` in an open one for the same, a link as a link.
pub fn open_folder_in(folder: &OwnedHandle, name: &OsStr) -> Result<OwnedHandle, u32> {
    let options = ITSELF | FILE_DIRECTORY_FILE;
    listed(|access| open_under(folder, name, access, options))
}

/// Opens `name` in an open folder for its attributes only, a link as a link.
pub fn open_facts_in(folder: &OwnedHandle, name: &OsStr) -> Result<OwnedHandle, u32> {
    let access = FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0;
    open_under(folder, name, access, ITSELF)
}

const ITSELF: NTCREATEFILE_CREATE_OPTIONS = NTCREATEFILE_CREATE_OPTIONS(
    FILE_OPEN_REPARSE_POINT.0 | FILE_OPEN_FOR_BACKUP_INTENT.0 | FILE_SYNCHRONOUS_IO_NONALERT.0,
);

/// One may go through a folder that may not be listed.
fn listed(open: impl Fn(u32) -> Result<OwnedHandle, u32>) -> Result<OwnedHandle, u32> {
    match open(LISTED) {
        Err(5) => open(FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0),
        opened => opened,
    }
}

/// As [`entry`], of a folder that is open. A handle answers for the first name it is asked for, and for no other.
pub fn entry_in(folder: &OwnedHandle, name: &OsStr) -> Result<Entry, u32> {
    let mut name: Vec<u16> = name.encode_wide().collect();
    let name = counted(&mut name)?;
    // Aligned as the structure is, and with room for the longest name.
    let mut found = [0_u64; 128];
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the handle was opened to wait for each answer, all that is written to outlives the call, and no more is
    // written than there is room for. The name has no wildcard (`Location` lets none in). Any bytes are such a structure.
    unsafe {
        let done = NtQueryDirectoryFile(
            raw(folder),
            None,
            None,
            None,
            &mut status,
            found.as_mut_ptr().cast(),
            size_of_val(&found) as u32,
            FileFullDirectoryInformation,
            1,
            Some(&name),
            1,
        );
        nt(done)?;
        let found = &*found.as_ptr().cast::<FILE_FULL_DIR_INFO>();
        let has_tag = found.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
        Ok(Entry {
            attributes: found.FileAttributes,
            tag: if has_tag { found.EaSize } else { 0 },
            size: found.EndOfFile as u64,
            created: found.CreationTime as u64,
            modified: found.LastWriteTime as u64,
        })
    }
}

/// Opens the folder at `path` to be listed, a link as a link: nobody goes through one that took its place.
pub fn open_list(path: &[u16]) -> Result<OwnedHandle, u32> {
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    open(&OsString::from_wide(path), LISTED, flags)
}

/// The next piece of an open folder's list, as `FILE_FULL_DIR_INFO`, up to the end of `into`. None at the end of the list.
pub fn list<'a>(folder: &OwnedHandle, into: &'a mut [u64]) -> Result<Option<&'a [u8]>, u32> {
    let bytes = size_of_val(into);
    // What Windows does not write is not to be taken for a list.
    into[0] = 0;
    // SAFETY: no more is written than there is room for, and any bytes are bytes.
    unsafe {
        let to = into.as_mut_ptr().cast::<c_void>();
        match GetFileInformationByHandleEx(raw(folder), FileFullDirectoryInfo, to, bytes as u32) {
            Ok(()) => Ok(Some(std::slice::from_raw_parts(to.cast::<u8>(), bytes))),
            Err(error) if number(&error) == ERROR_NO_MORE_FILES.0 => Ok(None),
            Err(error) => Err(number(&error)),
        }
    }
}

/// All drives, by their letters.
pub fn drives() -> Vec<char> {
    // SAFETY: only asks.
    let there = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|n| there & 1 << n != 0)
        .map(|n| char::from(b'A' + n as u8))
        .collect()
}

/// What kind of drive `root` is, by what Windows has on record: whatever is in it is not asked for.
pub fn drive_kind(root: &str) -> DriveKind {
    // SAFETY: the path is NUL terminated.
    match unsafe { GetDriveTypeW(&HSTRING::from(root)) } {
        2 => DriveKind::Removable,
        4 => DriveKind::Network,
        5 => DriveKind::Disc,
        6 => DriveKind::Memory,
        _ => DriveKind::Fixed,
    }
}

/// How the disk at `root` is called, and what room there is on it. An error if there is none, or it is locked.
pub fn space(root: &str) -> Result<Space, u32> {
    let (mut label, mut system) = ([0; 261], [0; 261]);
    let path = HSTRING::from(root);
    let (mut available, mut allowed, mut free) = (0, 0, 0);
    // SAFETY: the path is NUL terminated, and all that is written to outlives the calls.
    unsafe {
        GetVolumeInformationW(&path, Some(&mut label), None, None, None, Some(&mut system))
            .map_err(|e| number(&e))?;
        GetDiskFreeSpaceExW(
            &path,
            Some(&mut available),
            Some(&mut allowed),
            Some(&mut free),
        )
        .map_err(|e| number(&e))?;
    }
    let text = |t: &[u16]| {
        let end = t.iter().position(|&c| c == 0).unwrap_or(t.len());
        String::from_utf16_lossy(&t[..end])
    };
    let names = (text(&label), text(&system));
    // With a quota Windows says there how large this person's part is, and not how large the disk is.
    let disk = whole_disk(&path);
    let limited = disk.is_none() && available < free;
    Ok(Space::new(names, disk, (allowed, available), limited))
}

/// How large the disk is and what is left of it, whatever this person may use. None before the Windows that says so.
/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/ns-fileapi-disk_space_information>
fn whole_disk(root: &HSTRING) -> Option<(u64, u64)> {
    type Ask = unsafe extern "system" fn(PCWSTR, *mut DISK_SPACE_INFORMATION) -> i32;
    let mut about = DISK_SPACE_INFORMATION::default();
    // SAFETY: the function is there as long as the process, is of this kind, and fills the one structure.
    let failed = unsafe {
        let library = GetModuleHandleW(windows::core::w!("kernel32.dll")).ok()?;
        let ask = GetProcAddress(library, windows::core::s!("GetDiskSpaceInformationW"))?;
        let ask: Ask = std::mem::transmute(ask);
        ask(PCWSTR(root.as_ptr()), &mut about) < 0
    };
    let unit = u64::from(about.SectorsPerAllocationUnit) * u64::from(about.BytesPerSector);
    let bytes = |units: u64| units.checked_mul(unit);
    let total = bytes(about.ActualTotalAllocationUnits)?;
    let free = bytes(about.ActualAvailableAllocationUnits)?;
    (!failed && total > 0).then_some((total, free))
}

/// What [`crate::shortcut`] does not know by itself.
pub struct Language;

impl Words for Language {
    fn old(&self, bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        let how = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
        // SAFETY: no more is written than there is room for.
        let text = unsafe {
            let length = MultiByteToWideChar(CP_ACP, how, bytes, None);
            let mut text = vec![0; length.max(0) as usize];
            MultiByteToWideChar(CP_ACP, how, bytes, Some(&mut text));
            text
        };
        String::from_utf16_lossy(&text)
    }

    fn whole(&self, path: &str) -> String {
        let path = HSTRING::from(path);
        let mut whole = vec![0; 1 << 15];
        // SAFETY: the text is NUL terminated, and no more is written than there is room for.
        let length = unsafe { ExpandEnvironmentStringsW(&path, Some(&mut whole)) } as usize;
        match whole.get(..length.saturating_sub(1)) {
            Some(whole) if !whole.is_empty() => String::from_utf16_lossy(whole),
            _ => path.to_string_lossy(),
        }
    }
}

/// What an open file says of itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Which volume and which file on it, where the file system can tell. A rename keeps it, a new file has another.
    pub id: Option<(u64, u128)>,
    pub size: u64,
    /// In units of 100 ns since 1601, as Windows counts.
    pub created: u64,
    pub modified: u64,
    pub attributes: u32,
    pub going: bool,
}

/// `Err` for what is no file on a disk or a share.
pub fn facts(file: &OwnedHandle, network: bool) -> Result<Facts, u32> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    let mut standard = FILE_STANDARD_INFO::default();
    let mut id = FILE_ID_INFO::default();
    let file = raw(file);
    // SAFETY: the handle is open during the calls, and each structure is the one its class fills.
    unsafe {
        if GetFileType(file) != FILE_TYPE_DISK {
            return Err(ERROR_BAD_DEVICE.0);
        }
        GetFileInformationByHandle(file, &mut about).map_err(|e| number(&e))?;
        ask(file, FileStandardInfo, &mut standard).map_err(|e| number(&e))?;
        // One question less for a share, whose servers may not know the longer number.
        let long = !network && ask(file, FileIdInfo, &mut id).is_ok();
        let short = join(about.nFileIndexHigh, about.nFileIndexLow);
        let id = if long {
            Some((
                id.VolumeSerialNumber,
                u128::from_le_bytes(id.FileId.Identifier),
            ))
        } else {
            (short != 0).then_some((about.dwVolumeSerialNumber.into(), short.into()))
        };
        Ok(Facts {
            id,
            size: join(about.nFileSizeHigh, about.nFileSizeLow),
            created: time(about.ftCreationTime),
            modified: time(about.ftLastWriteTime),
            attributes: about.dwFileAttributes,
            going: standard.DeletePending != 0,
        })
    }
}

fn time(t: FILETIME) -> u64 {
    join(t.dwHighDateTime, t.dwLowDateTime)
}

fn join(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// # Safety
/// `into` is what `class` fills.
unsafe fn ask<T>(
    file: HANDLE,
    class: FILE_INFO_BY_HANDLE_CLASS,
    into: &mut T,
) -> windows::core::Result<()> {
    GetFileInformationByHandleEx(
        file,
        class,
        std::ptr::from_mut(into).cast(),
        size_of::<T>() as u32,
    )
}

/// The tag of what was opened, 0 for a plain file.
pub fn tag(file: &OwnedHandle) -> u32 {
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: the structure is the one this class fills.
    match unsafe { ask(raw(file), FileAttributeTagInfo, &mut info) } {
        Ok(()) => info.ReparseTag,
        Err(_) => 0,
    }
}

/// What the reparse point of an open link says, as Windows keeps it.
pub fn reparse_data(link: &OwnedHandle) -> Result<Vec<u8>, u32> {
    let mut data = vec![0; MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize];
    let mut length = 0;
    // SAFETY: the buffer is as long as is said. The handle was not opened for overlapped use.
    unsafe {
        DeviceIoControl(
            raw(link),
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(data.as_mut_ptr().cast()),
            data.len() as u32,
            Some(&mut length),
            None,
        )
    }
    .map_err(|e| number(&e))?;
    data.truncate(length as usize);
    Ok(data)
}

/// Where an open file is, with every link on the way to it followed.
pub fn true_path(file: &OwnedHandle) -> Option<OsString> {
    final_path(file, VOLUME_NAME_DOS)
}

/// The same from the root of its volume, by the volume's own name: that way there is no mount point on it either. None on
/// another computer.
pub fn volume_path(file: &OwnedHandle) -> Option<OsString> {
    final_path(file, VOLUME_NAME_GUID)
}

fn final_path(file: &OwnedHandle, from: GETFINALPATHNAMEBYHANDLE_FLAGS) -> Option<OsString> {
    let mut path = vec![0; 1 << 15];
    // SAFETY: the function writes no more than the buffer holds, and says how much.
    let n = unsafe { GetFinalPathNameByHandleW(raw(file), &mut path, from) };
    let n = n as usize;
    (1..path.len())
        .contains(&n)
        .then(|| OsString::from_wide(&path[..n]))
}

/// Whether an open file is on another computer.
pub fn is_remote(file: &OwnedHandle) -> bool {
    let mut info = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the structure is the one this class fills. It fails for a file that is here.
    unsafe { ask(raw(file), FileRemoteProtocolInfo, &mut info) }.is_ok()
}

/// Whether drive `letter` is another computer's, by what Windows has on record: nothing is connected to.
pub fn is_network_drive(letter: char) -> bool {
    const DRIVE_REMOTE: u32 = 4;
    // SAFETY: the path is NUL terminated.
    if unsafe { GetDriveTypeW(&HSTRING::from(format!(r"{letter}:\"))) } == DRIVE_REMOTE {
        return true;
    }
    // Made with `subst`: a folder that is called a drive.
    stands_for(letter).is_some_and(|to| {
        let to = to.to_ascii_uppercase();
        to.starts_with(r"\??\UNC\")
            || to.starts_with(r"\DEVICE\MUP\")
            || to.starts_with(r"\DEVICE\LANMANREDIRECTOR\")
            || matches!(to.strip_prefix(r"\??\").map(str::as_bytes), Some([to, b':', ..]) if char::from(*to) != letter && is_network_drive(char::from(*to)))
    })
}

/// What Windows has on record for drive `letter`: a device, or for one made with `subst` a folder, after `\??\`.
pub fn stands_for(letter: char) -> Option<String> {
    let mut to = vec![0; 1 << 12];
    // SAFETY: the name is NUL terminated, and the function writes no more than the buffer holds.
    let n = unsafe { QueryDosDeviceW(&HSTRING::from(format!("{letter}:")), Some(&mut to)) };
    let to = to.get(..n as usize).filter(|_| n > 0)?;
    String::from_utf16(to.split(|&c| c == 0).next()?).ok()
}

/// What has this number in `process`, for this one as well. It may be anything: whoever uses it finds out.
pub fn take(process: &Child, number: u64) -> Option<OwnedHandle> {
    let number = usize::try_from(number).ok()?;
    let mut taken = HANDLE::default();
    // SAFETY: the process is open as long as `process` is, and what is made has one owner.
    unsafe {
        DuplicateHandle(
            HANDLE(process.as_raw_handle()),
            HANDLE(std::ptr::with_exposed_provenance_mut(number)),
            GetCurrentProcess(),
            &mut taken,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
        .ok()?;
        Some(OwnedHandle::from_raw_handle(taken.0))
    }
}

/// An event that stays set until it is reset.
pub struct Event(OwnedHandle);

impl Event {
    pub fn new() -> Result<Event, u32> {
        // SAFETY: no name and no attributes; the handle has one owner.
        unsafe {
            let event = CreateEventW(None, true, false, PCWSTR::null()).map_err(|e| number(&e))?;
            Ok(Event(OwnedHandle::from_raw_handle(event.0)))
        }
    }

    pub fn set(&self) {
        // SAFETY: the handle is open as long as this is.
        let _ = unsafe { SetEvent(raw(&self.0)) };
    }

    pub fn reset(&self) {
        // SAFETY: as above.
        let _ = unsafe { ResetEvent(raw(&self.0)) };
    }

    /// Waits for any of these, and says which: the first of those that are set.
    pub fn any(events: &[&Event]) -> usize {
        let handles: Vec<HANDLE> = events.iter().map(|e| raw(&e.0)).collect();
        // SAFETY: the handles are open as long as the events are.
        let first = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        first.0.wrapping_sub(WAIT_OBJECT_0.0) as usize
    }
}

/// Has this thread run before others that are at work. It is for one that does little and is waited for.
pub fn hurry() {
    // SAFETY: sets the priority of this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

/// Writes over what nobody is to find in memory afterwards.
pub fn wipe(bytes: &mut [u8]) {
    write_over(bytes);
}

/// The same for text as Windows has it.
pub fn wipe_wide(units: &mut [u16]) {
    write_over(units);
}

fn write_over<T: Default>(all: &mut [T]) {
    for one in all {
        // SAFETY: a place that can be written to. What is written so is written, though nobody reads it any more.
        unsafe { std::ptr::write_volatile(one, T::default()) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Has this process run as fast as it can. Without a window that has the focus Windows takes it for one that may be slow, and
/// has it run where that saves energy: what is made for somebody who watches comes too late then.
/// <https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service>
pub fn full_speed() {
    let how = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the structure is the one that is named, and outlives the call. Before Windows 10 1709 nothing comes of it.
    let _ = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&how).cast(),
            size_of_val(&how) as u32,
        )
    };
}

/// A file open to read from.
pub struct Opened {
    /// Until this is dropped.
    file: Option<OwnedHandle>,
    /// With this, Windows tells when somebody wants to do what they cannot while the file is open here, and has them wait
    /// until it is closed. Absent on a share and wherever else there is no such thing.
    oplock: Option<Oplock>,
}

/// What came of reading a piece.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Read(usize),
    /// Somebody wants the file. Close it, then look again.
    Wanted,
    /// Its disk is to be taken out. Close it.
    Leaving,
}

/// Opens the file at `path` to read from it. `itself` is for a file that has no reparse point: one that got one since is
/// not followed. `guarded` asks for the oplock.
pub fn open_to_read(
    path: &OsStr,
    itself: bool,
    guarded: bool,
    network: bool,
) -> Result<Opened, u32> {
    let mut flags = FILE_FLAG_OVERLAPPED;
    if itself {
        flags |= FILE_FLAG_OPEN_REPARSE_POINT;
    }
    // Windows would read ahead of what was asked for, and on a slow share a piece would take as long as all of that.
    flags |= if network {
        FILE_FLAG_RANDOM_ACCESS
    } else {
        FILE_FLAG_SEQUENTIAL_SCAN
    };
    let read = GENERIC_READ.0;
    guard(guarded, |told| {
        let more = if told {
            FILE_FLAG_OPEN_REQUIRING_OPLOCK
        } else {
            FILE_FLAGS_AND_ATTRIBUTES(0)
        };
        open(path, read, flags | more)
    })
}

/// The same for the file called `name` in an open folder or further down in it, with no link gone through ([`open_under`]).
pub fn open_to_read_in(folder: &OwnedHandle, name: &OsStr, guarded: bool) -> Result<Opened, u32> {
    guard(guarded, |told| {
        let mut options = FILE_NON_DIRECTORY_FILE | FILE_SEQUENTIAL_ONLY;
        if told {
            options |= FILE_OPEN_REQUIRING_OPLOCK;
        }
        open_under(folder, name, FILE_GENERIC_READ.0, options)
    })
}

/// Opens a file with `open`, which is told whether an oplock will be asked for.
fn guard(guarded: bool, open: impl Fn(bool) -> Result<OwnedHandle, u32>) -> Result<Opened, u32> {
    if guarded {
        // Between the two calls the file is open and nobody waits for it: who would replace it just then is refused. There
        // is no way to have both at once, so nothing else is done in between, which leaves some millionths of a second.
        let oplock = Oplock::prepare()?;
        match open(true) {
            Ok(file) => {
                let oplock = oplock.ask(&file);
                return Ok(Opened {
                    file: Some(file),
                    oplock,
                });
            }
            // It would have taken away another program's.
            Err(e) if e == ERROR_CANNOT_BREAK_OPLOCK.0 => {}
            Err(e) if e == ERROR_INVALID_PARAMETER.0 || e == ERROR_NOT_SUPPORTED.0 => {}
            Err(e) => return Err(e),
        }
    }
    let file = open(false)?;
    Ok(Opened {
        file: Some(file),
        oplock: None,
    })
}

/// Asked of a file, and answered later: when somebody wants it. What the answer is written to stays where it is until then.
struct Oplock {
    overlapped: Box<OVERLAPPED>,
    done: Event,
    answer: Box<REQUEST_OPLOCK_OUTPUT_BUFFER>,
}

impl Oplock {
    fn prepare() -> Result<Oplock, u32> {
        let done = Event::new()?;
        let overlapped = Box::new(OVERLAPPED {
            hEvent: raw(&done.0),
            ..OVERLAPPED::default()
        });
        let answer = Box::default();
        Ok(Oplock {
            overlapped,
            done,
            answer,
        })
    }

    /// None if there is no such thing for this file.
    fn ask(mut self, file: &OwnedHandle) -> Option<Oplock> {
        let wanted = REQUEST_OPLOCK_INPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16,
            RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE,
            Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST,
        };
        // SAFETY: both buffers are as long as is said. What Windows writes to later is in two boxes that `Opened` keeps
        // until the request is over (its `drop`).
        // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_request_oplock
        let asked = unsafe {
            DeviceIoControl(
                raw(file),
                FSCTL_REQUEST_OPLOCK,
                Some(std::ptr::from_ref(&wanted).cast()),
                size_of_val(&wanted) as u32,
                Some(std::ptr::from_mut::<REQUEST_OPLOCK_OUTPUT_BUFFER>(&mut self.answer).cast()),
                size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u32,
                None,
                Some(&mut *self.overlapped),
            )
        };
        matches!(asked, Err(e) if number(&e) == ERROR_IO_PENDING.0).then_some(self)
    }
}

impl Opened {
    fn file(&self) -> &OwnedHandle {
        self.file.as_ref().expect("open until it is dropped")
    }

    pub fn facts(&self, network: bool) -> Result<Facts, u32> {
        facts(self.file(), network)
    }

    pub fn is_link(&self) -> bool {
        is_link_tag(tag(self.file()))
    }

    /// Set when somebody wants the file, who waits until it is closed. None if nobody would tell.
    pub fn wanted(&self) -> Option<&Event> {
        self.oplock.as_ref().map(|oplock| &oplock.done)
    }

    /// Reads from `offset` on, no more than `into` holds, and waits for it, unless the file is wanted elsewhere first.
    /// Nothing is left on its way when this returns.
    pub fn read(
        &self,
        offset: u64,
        into: &mut [u8],
        leaving: Option<&Event>,
    ) -> Result<Piece, u32> {
        let done = Event::new()?;
        let file = raw(self.file());
        let mut overlapped = OVERLAPPED {
            hEvent: raw(&done.0),
            ..OVERLAPPED::default()
        };
        overlapped.Anonymous.Anonymous.Offset = offset as u32;
        overlapped.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let mut read = 0;
        // SAFETY: the buffer, the structure and the event outlive the request: below, every way out waits for its end.
        unsafe {
            match ReadFile(file, Some(into), None, Some(&mut overlapped)) {
                Ok(()) => {}
                Err(e) if number(&e) == ERROR_IO_PENDING.0 => {}
                Err(e) if number(&e) == ERROR_HANDLE_EOF.0 => return Ok(Piece::Read(0)),
                Err(e) => return Err(number(&e)),
            }
            let mut events = vec![&done];
            let mut means = vec![None];
            if let Some(wanted) = self.wanted() {
                events.push(wanted);
                means.push(Some(Piece::Wanted));
            }
            if let Some(leaving) = leaving {
                events.push(leaving);
                means.push(Some(Piece::Leaving));
            }
            // The first that is set counts: what was read is taken, though somebody wants the file by now.
            let stopped = means.into_iter().nth(Event::any(&events)).flatten();
            if stopped.is_some() {
                let _ = CancelIoEx(file, Some(&overlapped));
            }
            let ended = GetOverlappedResult(file, &overlapped, &mut read, true);
            match (ended, stopped) {
                (Ok(()), _) => Ok(Piece::Read(read as usize)),
                (Err(_), Some(why)) => Ok(why),
                (Err(e), None) if number(&e) == ERROR_HANDLE_EOF.0 => Ok(Piece::Read(0)),
                (Err(e), None) => Err(number(&e)),
            }
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // Closed with the oplock still on it: there is no moment at which the file is open and nobody is told to wait.
        self.file = None;
        if let Some(oplock) = &self.oplock {
            // That ends the request, which writes to its boxes until then.
            // SAFETY: the event is open as long as the oplock is here.
            unsafe { WaitForSingleObject(raw(&oplock.done.0), INFINITE) };
        }
    }
}

/// Hears that the disk a file is on is to be taken out, and has Windows wait until the file is closed. Registering needs
/// the file open; hearing does not, and does not hold it.
pub struct Departure {
    shared: Arc<Holding>,
    registered: HCMNOTIFICATION,
    context: *const Holding,
}

struct Holding {
    state: Mutex<Hold>,
    changed: Condvar,
    leaving: Event,
}

#[derive(Default)]
struct Hold {
    held: bool,
    leaving: bool,
}

/// How long Windows is made to wait for the file, and the reader to hear that the disk stays after all.
const DEPARTURE: Duration = Duration::from_secs(3);

impl Holding {
    fn state(&self) -> MutexGuard<'_, Hold> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait(&self, until: impl Fn(&Hold) -> bool) -> bool {
        let waited = self
            .changed
            .wait_timeout_while(self.state(), DEPARTURE, |s| !until(s));
        until(&waited.unwrap_or_else(PoisonError::into_inner).0)
    }
}

unsafe extern "system" fn departs(
    _: HCMNOTIFICATION,
    context: *const c_void,
    what: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    // SAFETY: `Departure` keeps the context until it has unregistered, which waits for a call under way.
    let holding = unsafe { &*context.cast::<Holding>() };
    let gone = [
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE,
        CM_NOTIFY_ACTION_DEVICEREMOVEPENDING,
        CM_NOTIFY_ACTION_DEVICEREMOVECOMPLETE,
    ]
    .contains(&what);
    if gone {
        holding.state().leaving = true;
        holding.leaving.set();
        holding.wait(|s| !s.held);
    } else if what == CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED {
        holding.state().leaving = false;
        holding.leaving.reset();
        holding.changed.notify_all();
    }
    ERROR_SUCCESS.0
}

impl Departure {
    /// None where Windows tells nothing of the kind.
    pub fn hear(file: &Opened) -> Option<Departure> {
        let shared = Arc::new(Holding {
            state: Mutex::new(Hold {
                held: true,
                leaving: false,
            }),
            changed: Condvar::new(),
            leaving: Event::new().ok()?,
        });
        let context = Arc::into_raw(shared.clone());
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
            ..CM_NOTIFY_FILTER::default()
        };
        filter.u.DeviceHandle.hTarget = raw(file.file());
        let mut registered = HCMNOTIFICATION::default();
        // SAFETY: the filter is of the type it says, with a handle that is open; the context lives until `drop`.
        // https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification
        let done = unsafe {
            CM_Register_Notification(
                &filter,
                Some(context.cast()),
                Some(departs),
                &mut registered,
            )
        };
        if done != CR_SUCCESS {
            // SAFETY: nobody else was given it.
            drop(unsafe { Arc::from_raw(context) });
            return None;
        }
        Some(Departure {
            shared,
            registered,
            context,
        })
    }

    /// The file is about to be opened again: false when its disk is leaving and has not come back in a while.
    pub fn hold(&self) -> bool {
        if !self.shared.wait(|s| !s.leaving) {
            return false;
        }
        let mut state = self.shared.state();
        state.held = !state.leaving;
        state.held
    }

    /// It was closed.
    pub fn release(&self) {
        self.shared.state().held = false;
        self.shared.changed.notify_all();
    }

    pub fn leaving(&self) -> &Event {
        &self.shared.leaving
    }
}

impl Drop for Departure {
    fn drop(&mut self) {
        self.release();
        // SAFETY: registered once and unregistered once, from a thread that is not the callback's. No call is under way
        // when this returns, so the context may go.
        unsafe {
            CM_Unregister_Notification(self.registered);
            drop(Arc::from_raw(self.context));
        }
    }
}

/// What a process that reads is kept in: it ends with this, it can start no other, and it cannot take all the memory there
/// is. The limit is on what it reserves, which for a decoder may be much more than it uses: it is there for one gone wild,
/// far above what is allowed in use ([`private_memory`]).
pub struct Job(OwnedHandle);

impl Job {
    pub fn around(process: &Child, reserved: usize) -> io::Result<Job> {
        // SAFETY: a job without a name, owned at once; the two structures are the ones their classes take; the process
        // handle is open as long as `process`.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | JOB_OBJECT_LIMIT_JOB_MEMORY;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.JobMemoryLimit = reserved;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            let screen = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: JOB_OBJECT_UILIMIT_READCLIPBOARD
                    | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
                    | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                    | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                    | JOB_OBJECT_UILIMIT_DESKTOP
                    | JOB_OBJECT_UILIMIT_EXITWINDOWS,
            };
            SetInformationJobObject(
                job,
                JobObjectBasicUIRestrictions,
                std::ptr::from_ref(&screen).cast(),
                size_of_val(&screen) as u32,
            )?;
            AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
            Ok(Job(owned))
        }
    }

    /// Ends what is in it now, whatever it is at.
    pub fn end(&self) {
        // SAFETY: the job is open as long as this is.
        let _ = unsafe { TerminateJobObject(raw(&self.0), 1) };
    }
}

/// The memory in use that is a process's alone, in bytes. None once it ended.
pub fn private_memory(process: &impl AsRawHandle) -> Option<u64> {
    let process = HANDLE(process.as_raw_handle());
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    let mut older = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: the function takes any of its structures, told apart by the size.
    // https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo
    unsafe {
        let size = size_of_val(&counters) as u32;
        if GetProcessMemoryInfo(process, std::ptr::from_mut(&mut counters).cast(), size).is_ok() {
            return Some(counters.PrivateWorkingSetSize as u64);
        }
        // Before Windows 10 22H2. What it shares with others is counted as well, up to what it reserved for itself.
        let size = size_of_val(&older) as u32;
        GetProcessMemoryInfo(process, &mut older, size).ok()?;
        Some(older.WorkingSetSize.min(older.PagefileUsage) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the oplock everything still reads, and others are in each other's way: nothing else would tell.
    #[test]
    fn a_file_here_is_read_with_an_oplock_on_it() {
        let folder = crate::testing::Folder::new();
        let path = folder.0.join("a");
        std::fs::write(&path, b"0123456789").unwrap();
        for guarded in [true, false] {
            let file = open_to_read(path.as_os_str(), true, guarded, false).unwrap();
            assert_eq!(file.wanted().is_some(), guarded);
            let mut into = [0; 4];
            assert_eq!(file.read(8, &mut into, None), Ok(Piece::Read(2)));
            assert_eq!(&into[..2], b"89");
            assert_eq!(file.read(10, &mut into, None), Ok(Piece::Read(0)));
        }
        // Wanted before anything was read: what is at hand is taken, or it is let go. It never hangs.
        let file = open_to_read(path.as_os_str(), true, true, false).unwrap();
        let other = path.with_extension("new");
        let (from, to) = (path.clone(), other);
        let rename = std::thread::spawn(move || std::fs::rename(from, to));
        std::thread::sleep(Duration::from_millis(100));
        let _ = file.read(0, &mut [0; 4], None).unwrap();
        drop(file);
        rename.join().unwrap().unwrap();
    }

    #[test]
    fn a_disk_that_leaves_waits_for_the_file() {
        let folder = crate::testing::Folder::new();
        let path = folder.0.join("a");
        std::fs::write(&path, b"0123456789").unwrap();
        let file = open_to_read(path.as_os_str(), true, false, false).unwrap();
        let departure = Departure::hear(&file).expect("Windows tells of it");
        let says = |what| unsafe {
            departs(
                HCMNOTIFICATION::default(),
                departure.context.cast(),
                what,
                std::ptr::null(),
                0,
            )
        };
        std::thread::scope(|threads| {
            // As Windows calls it, on a thread of its own.
            let context = departure.context as usize;
            let asked = threads.spawn(move || {
                let began = std::time::Instant::now();
                let context = context as *const c_void;
                let what = CM_NOTIFY_ACTION_DEVICEQUERYREMOVE;
                unsafe {
                    departs(
                        HCMNOTIFICATION::default(),
                        context,
                        what,
                        std::ptr::null(),
                        0,
                    )
                };
                began.elapsed()
            });
            std::thread::sleep(Duration::from_millis(200));
            assert!(!asked.is_finished(), "the file is still open");
            drop(file);
            departure.release();
            let waited = asked.join().unwrap();
            assert!(waited < DEPARTURE, "{waited:?}");
        });
        assert!(departure.shared.state().leaving);
        // It stays after all.
        says(CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED);
        assert!(departure.hold());
        drop(departure);
    }
}

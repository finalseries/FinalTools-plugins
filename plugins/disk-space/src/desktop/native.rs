//! [`Desktop`] as Windows does it.
//!
//! Nothing here deletes. `IFileOperation`, which others use, does: a file too large for the recycle bin it deletes for
//! good without asking, although its flags say "recycle" (seen on Windows 11 26300), and a folder it cannot recycle it
//! takes apart and deletes file by file. So [`send`] uses the step below it, `ITransferSource::RecycleItem`: one move into
//! the bin, whole or not at all, and an error where there is no such move. A folder in which a file is in use stays as it
//! was; nothing is ever half gone.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::{w, Error, Result, HRESULT, HSTRING, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, E_CHANGED_STATE, HANDLE, HWND,
};
use windows::Win32::Storage::CloudFilters::{
    CfGetSyncRootInfoByPath, CF_SYNC_ROOT_BASIC_INFO, CF_SYNC_ROOT_INFO_BASIC,
};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileStandardInfo, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    GetLogicalDrives, GetLongPathNameW, GetVolumeInformationW, GetVolumePathNameW, QueryDosDeviceW,
    SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO,
    GETFINALPATHNAMEBYHANDLE_FLAGS,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Diagnostics::Debug::{
    SetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, THREAD_ERROR_MODE,
};
use windows::Win32::UI::Shell::{
    BHID_Transfer, FOLDERID_RecycleBinFolder, FileOpenDialog, IFileOpenDialog, ILCreateFromPathW,
    ILFree, IShellItem, ITransferSource, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    SHOpenFolderAndSelectItems, COPYENGINE_E_ACCESS_DENIED_DEST, COPYENGINE_E_ACCESS_DENIED_SRC,
    COPYENGINE_E_RECYCLE_BIN_NOT_FOUND, COPYENGINE_E_RECYCLE_FORCE_NUKE,
    COPYENGINE_E_RECYCLE_PATH_TOO_LONG, COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
    COPYENGINE_E_SHARING_VIOLATION_DEST, COPYENGINE_E_SHARING_VIOLATION_SRC, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use lang::{tr, Text};

use super::recycle::on_a_thread;
use super::{Binned, Desktop, Drive, Kind, Seen, Windows};
use crate::guard::{self, Parts, Places, Verdict};

#[cfg(test)]
mod tests;

const UNSURE: Text = Text::new(
    "没能确认它在磁盘上的真实位置，不能删除。",
    "Its actual location on the drive couldn’t be confirmed. It can’t be deleted.",
);
const A_LINK_OF_WINDOWS: Text = Text::new(
    "这是 Windows 自己用的链接，不能删除。",
    "This is a link that Windows uses. It can’t be deleted.",
);
const A_DRIVE_HERE: Text = Text::new(
    "这里连着另一个磁盘，不能删除。",
    "Another drive is connected here. It can’t be deleted.",
);
const A_SYNC_ROOT: Text = Text::new("这是网盘的同步文件夹，不能整个删除。要停止同步，请在网盘的设置里操作。", "This is the folder a cloud service syncs. It can’t be deleted as a whole. To stop syncing, go to the settings of that service.");
const ONLINE: Text = Text::new("它只在云端，没有下载到这台电脑，移到回收站后还原不了。请先下载，或到网盘里删除。", "This is only in the cloud, not on this PC, so it couldn’t be restored from the Recycle Bin. Download it first, or delete it in the cloud service.");

/// Opens a link, not what it leads to.
const ITSELF: u32 = FILE_FLAG_OPEN_REPARSE_POINT.0;

/// The longest path there is, with its zero.
const LONGEST: usize = 0x8000;

impl Desktop for Windows {
    fn drives(&self) -> Vec<Drive> {
        drives()
    }

    fn choose_folder(&self) -> Option<PathBuf> {
        let chosen = on_a_thread(|| choose().ok()).flatten()?;
        // Reached through a link or a drive made by `subst`, nothing in it could go to the bin: only real paths may.
        Some(real_path(&chosen).unwrap_or(chosen))
    }

    fn reveal(&self, path: &Path) {
        let path = HSTRING::from(path);
        on_a_thread(move || {
            // SAFETY: the list is this thread's own, freed once after its use.
            unsafe {
                let item = ILCreateFromPathW(&path);
                if !item.is_null() {
                    let _ = SHOpenFolderAndSelectItems(item, None, 0);
                    ILFree(Some(item));
                }
            }
        });
    }

    fn verdict(&self, path: &Path) -> Verdict {
        let asked = match Parts::of(path) {
            Ok(asked) => asked,
            Err(why) => return Verdict::Never(why),
        };
        if is_remote(&asked) {
            return Verdict::Never(guard::NETWORK);
        }
        let found = open(&asked, FILE_READ_ATTRIBUTES.0, ITSELF);
        match found.ok().and_then(|file| Some((place(&file)?, file))) {
            Some((real, file)) => judge(&file, &real, &Places::of_this_computer()),
            // Windows shows some of its own to nobody, such as `pagefile.sys`: the name alone may tell why.
            None => match guard::verdict(path, &Places::of_this_computer()) {
                Verdict::Never(why) => Verdict::Never(why),
                _ => Verdict::Never(UNSURE),
            },
        }
    }

    fn seen(&self, path: &Path) -> Option<Seen> {
        let at = Parts::of(path).ok().filter(|at| !is_remote(at))?;
        see(&open(&at, FILE_READ_ATTRIBUTES.0, ITSELF).ok()?)
    }

    fn recycle(&self, path: &Path, seen: &Seen, told: Option<Text>) -> Binned {
        on_a_thread(|| put_in_bin(path, seen, told).0).unwrap_or(Binned::Refused)
    }
}

/// Where a path leads to, links followed, or `None` where that is not a path on a drive of this computer.
pub(crate) fn real_path(path: &Path) -> Option<PathBuf> {
    let at = Parts::of(path).ok()?;
    // A drive on the network may keep the caller waiting, and nothing there may go to the bin anyway.
    if is_remote(&at) {
        return None;
    }
    let file = open(&at, FILE_READ_ATTRIBUTES.0, 0).ok()?;
    Some(place(&file)?.path())
}

fn is_remote(at: &Parts) -> bool {
    const REMOTE: u32 = 4;
    let root = HSTRING::from(format!(r"{}:\", at.drive));
    // SAFETY: the string lives through the call.
    unsafe { GetDriveTypeW(&root) == REMOTE }
}

/// Opens a file or folder in a way that stands in nobody's way.
fn open(at: &Parts, access: u32, flags: u32) -> io::Result<File> {
    open_beside(at, access, flags, FILE_SHARE_WRITE.0)
}

/// Opens a file so that nobody can write to it until this is closed. Fails while somebody has it open to write. It may
/// still be moved, and the right to move it is all this asks for.
fn hold(at: &Parts) -> io::Result<File> {
    open_beside(at, FILE_READ_ATTRIBUTES.0 | DELETE.0, ITSELF, 0)
}

/// `writers`: whether others may write to it meanwhile.
fn open_beside(at: &Parts, access: u32, flags: u32, writers: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0 | writers)
        // A folder opens only with the first.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | flags)
        .open(at.verbatim())
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

/// The real path of what is open, with long names, as it is now: also after it was moved.
fn place(file: &File) -> Option<Parts> {
    let mut name = vec![0; LONGEST];
    // SAFETY: the file is open through the call, and the name is as long as its slice says.
    let length = unsafe {
        GetFinalPathNameByHandleW(handle(file), &mut name, GETFINALPATHNAMEBYHANDLE_FLAGS(0))
    };
    parts(&name, length)
}

/// The path asked about, with long names. Links in it stay.
fn long(at: &Parts) -> Option<Parts> {
    let short = HSTRING::from(at.verbatim().as_path());
    let mut name = vec![0; LONGEST];
    // SAFETY: both live through the call.
    let length = unsafe { GetLongPathNameW(&short, Some(&mut name)) };
    parts(&name, length)
}

/// Of the first `length` letters; with none Windows says that it failed.
fn parts(name: &[u16], length: u32) -> Option<Parts> {
    let name = name.get(..length as usize).filter(|n| !n.is_empty())?;
    Parts::of(Path::new(&OsString::from_wide(name))).ok()
}

/// The guard's rules, and what only the disk tells: some links are Windows' own, and some folders are another drive.
fn judge(file: &File, real: &Parts, places: &Places) -> Verdict {
    let Ok(about) = file.metadata() else {
        return Verdict::Never(UNSURE);
    };
    if about.file_type().is_symlink() {
        // `C:\Documents and Settings`, `Application Data` and the like, kept for old programs.
        let hidden = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
        if about.file_attributes() & hidden == hidden {
            return Verdict::Never(A_LINK_OF_WINDOWS);
        }
        match std::fs::read_link(real.verbatim()) {
            Ok(to) if to.to_string_lossy().contains("Volume{") => {
                return Verdict::Never(A_DRIVE_HERE)
            }
            Ok(_) => {}
            Err(_) => return Verdict::Never(UNSURE),
        }
    }
    let told = guard::verdict(&real.path(), places);
    if let Verdict::Never(_) = told {
        return told;
    }
    let online = FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
    if about.file_attributes() & online != 0 {
        return Verdict::Never(ONLINE);
    }
    // A link belongs to where it is, not to where it leads.
    let link = about.file_type().is_symlink();
    let asked = if link { real.parent() } else { real.clone() };
    match sync_root(&asked) {
        Some(root) if !link && see(file).is_some_and(|seen| seen.number == root) => {
            Verdict::Never(A_SYNC_ROOT)
        }
        Some(_) => Verdict::Careful(guard::CLOUD),
        // It makes a drive of its own, which knows nothing of Windows' way to sync.
        None if label(real.drive).is_some_and(|name| name.starts_with("Google Drive")) => {
            Verdict::Careful(guard::CLOUD)
        }
        None => told,
    }
}

/// The number of the folder that is synced, for what is in one. Any provider that has files online only tells Windows.
fn sync_root(at: &Parts) -> Option<u64> {
    let path = HSTRING::from(at.path().as_path());
    let mut about = CF_SYNC_ROOT_BASIC_INFO::default();
    // SAFETY: both live through the call, and this is given as long as it is.
    unsafe {
        let (to, size) = ((&raw mut about).cast(), size_of_val(&about) as u32);
        CfGetSyncRootInfoByPath(&path, CF_SYNC_ROOT_INFO_BASIC, to, size, None).ok()?;
    }
    Some(about.SyncRootFileId as u64)
}

/// Moves the thing itself, never what a link leads to, and says where in the bin it is. Needs a thread with an apartment.
fn put_in_bin(path: &Path, seen: &Seen, told: Option<Text>) -> (Binned, Option<Parts>) {
    let stays = |why| (why, None);
    let Ok(asked) = Parts::of(path) else {
        return stays(Binned::Refused);
    };
    if is_remote(&asked) {
        return stays(Binned::Refused);
    }
    // It stays open to the end: that tells where the thing went, whatever is at its old place by then.
    let file = open(&asked, FILE_READ_ATTRIBUTES.0 | DELETE.0, ITSELF)
        .or_else(|_| open(&asked, FILE_READ_ATTRIBUTES.0, ITSELF));
    let file = match file {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return stays(Binned::Gone),
        Err(_) => return stays(Binned::Refused),
    };
    let Some(real) = place(&file) else {
        return stays(Binned::Refused);
    };
    if long(&asked).unwrap_or(asked) != real || see(&file).as_ref() != Some(seen) {
        return stays(Binned::Changed);
    }
    match judge(&file, &real, &Places::of_this_computer()) {
        Verdict::Never(_) => return stays(Binned::Refused),
        Verdict::Careful(why) if told != Some(why) => return stays(Binned::Warned),
        Verdict::Careful(_) | Verdict::Allowed => {}
    }

    let mut sent = send(seen, &real);
    // A virus scanner, or the plug-in's own scan that is just ending, lets go of it in a moment.
    for _ in 0..4 {
        if !sent.as_ref().is_err_and(|e| is_in_use(e.code())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        sent = send(seen, &real);
    }
    what_became(&file, &real, sent)
}

/// Asks the thing itself, after [`send`]: the shell's word alone is not enough for either answer.
fn what_became(file: &File, real: &Parts, sent: Result<()>) -> (Binned, Option<Parts>) {
    let doomed = is_doomed(file);
    // Works for a deletion that waits for the last one to close the file. Most, `DeleteFile`'s too, take the name away at
    // once, and then nothing brings it back.
    if doomed {
        keep(file);
    }
    let now = place(file);
    if let Some(now) = now.filter(|at| is_binned(at, &volume(at))) {
        return (Binned::Done, Some(now));
    }
    let changed = |e: &Error| e.code() == E_CHANGED_STATE;
    let how = if is_still(file, real) {
        match sent {
            _ if doomed => Binned::WouldDelete,
            Err(e) if would_delete(e.code()) => Binned::WouldDelete,
            Err(e) if changed(&e) => Binned::Changed,
            _ => Binned::Refused,
        }
    } else if !doomed {
        // Another program moved it.
        Binned::Changed
    } else if sent.is_err_and(|e| changed(&e)) {
        // Deleted before anything was done here.
        Binned::Gone
    } else {
        Binned::Deleted
    };
    (how, None)
}

/// One move into the bin of its drive, of what was `seen` and nothing else. Needs a thread with an apartment.
fn send(seen: &Seen, real: &Parts) -> Result<()> {
    let path = HSTRING::from(real.path().as_path());
    // SAFETY: COM is there on this thread, and every string given lives through its call.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&path, None)?;
        let source: ITransferSource = item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let named = Parts::of(&file_path(item.GetDisplayName(SIGDN_FILESYSPATH)?)).ok();
        if named.as_ref() != Some(real) {
            // A path that is too long for the shell it takes by its short names. The bin would remember those, and what
            // is restored from there would have lost its name.
            let same = named.and_then(|named| long(&named)).as_ref() == Some(real);
            return Err(if same {
                COPYENGINE_E_RECYCLE_PATH_TOO_LONG.into()
            } else {
                E_CHANGED_STATE.into()
            });
        }
        // The shell goes by the name again: at the last moment, that is still what was looked at, and as it was then.
        // Somebody may have written to it while it was waited for.
        let is_as_seen = |there: &File| see(there).as_ref() == Some(seen);
        let there = open(real, FILE_READ_ATTRIBUTES.0, ITSELF);
        if !there.is_ok_and(|there| is_as_seen(&there)) {
            return Err(E_CHANGED_STATE.into());
        }
        // The shell takes its time, and may be waiting for whoever writes to it: what they wrote would go along. So a
        // file is held until it is moved, and looked at once more. What is in a folder was never compared.
        let _held = match seen.kind {
            Kind::File => match hold(real).map_err(Error::from) {
                Ok(held) if is_as_seen(&held) => Some(held),
                Err(e) if is_in_use(e.code()) => return Err(e),
                _ => return Err(E_CHANGED_STATE.into()),
            },
            Kind::Folder | Kind::Link => None,
        };
        source.RecycleItem(&item, &bin, TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32)?;
    }
    Ok(())
}

/// What the shell says instead of recycling where Explorer would ask whether to delete for good: too large, too long a
/// path, a drive without a bin, or a bin that is switched off.
fn would_delete(code: HRESULT) -> bool {
    [
        COPYENGINE_E_RECYCLE_FORCE_NUKE,
        COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
        COPYENGINE_E_RECYCLE_PATH_TOO_LONG,
        COPYENGINE_E_RECYCLE_BIN_NOT_FOUND,
    ]
    .contains(&code)
}

/// The shell's answers for a thing somebody has open. For a folder with an open file in it, it says "denied", as it does
/// where the person may not: waiting a moment for nothing does no harm.
fn is_in_use(code: HRESULT) -> bool {
    [
        COPYENGINE_E_SHARING_VIOLATION_SRC,
        COPYENGINE_E_SHARING_VIOLATION_DEST,
        COPYENGINE_E_ACCESS_DENIED_SRC,
        COPYENGINE_E_ACCESS_DENIED_DEST,
        ERROR_SHARING_VIOLATION.to_hresult(),
        ERROR_ACCESS_DENIED.to_hresult(),
    ]
    .contains(&code)
}

fn standard(file: &File) -> Option<FILE_STANDARD_INFO> {
    let mut about = FILE_STANDARD_INFO::default();
    // SAFETY: the file is open through the call, and this is given as long as it is.
    let told = unsafe {
        let (to, size) = ((&raw mut about).cast(), size_of_val(&about) as u32);
        GetFileInformationByHandleEx(handle(file), FileStandardInfo, to, size)
    };
    told.is_ok().then_some(about)
}

/// The thing was deleted, or is as soon as nobody has it open.
fn is_doomed(file: &File) -> bool {
    standard(file).is_none_or(|about| about.DeletePending != 0 || about.NumberOfLinks == 0)
}

/// Calls a deletion off that waits for the last one to close the file. Needs the right to delete.
fn keep(file: &File) {
    let keep = FILE_DISPOSITION_INFO { DeleteFile: 0 };
    // SAFETY: the file is open through the call, and this is given as long as it is.
    let _ = unsafe {
        let (from, size) = ((&raw const keep).cast(), size_of_val(&keep) as u32);
        SetFileInformationByHandle(handle(file), FileDispositionInfo, from, size)
    };
}

/// What is open, to be compared later.
fn see(file: &File) -> Option<Seen> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the file is open through the call.
    unsafe { GetFileInformationByHandle(handle(file), &mut about) }.ok()?;
    let whole = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let kind = match file.metadata().ok()?.file_type() {
        kind if kind.is_symlink() => Kind::Link,
        kind if kind.is_dir() => Kind::Folder,
        _ => Kind::File,
    };
    let time = about.ftLastWriteTime;
    let is_file = kind == Kind::File;
    let about_file = is_file.then(|| standard(file)).flatten();
    Some(Seen {
        volume: about.dwVolumeSerialNumber,
        number: whole(about.nFileIndexHigh, about.nFileIndexLow),
        kind,
        takes: about_file.map(|a| a.AllocationSize as u64),
        names: about_file.map_or(0, |a| a.NumberOfLinks),
        written: is_file.then(|| {
            (
                whole(about.nFileSizeHigh, about.nFileSizeLow),
                whole(time.dwHighDateTime, time.dwLowDateTime),
            )
        }),
    })
}

/// The path still means the same thing.
fn is_still(file: &File, at: &Parts) -> bool {
    let there = open(at, FILE_READ_ATTRIBUTES.0, ITSELF);
    let there = there.ok().and_then(|there| see(&there));
    let which = |seen: Seen| (seen.volume, seen.number);
    there.is_some_and(|there| Some(which(there)) == see(file).map(which))
}

/// The path is a thing in the recycle bin of its drive, which begins at `volume`: `C:\$Recycle.Bin\<account>\$R…`. Anybody may
/// call a folder of their own the same.
fn is_binned(at: &Parts, volume: &Path) -> bool {
    let path = at.path();
    let names: Option<Vec<_>> = path.strip_prefix(volume).ok().map(|below| {
        let names = below.iter();
        names.map(|n| n.to_string_lossy().to_uppercase()).collect()
    });
    let names = names.unwrap_or_default();
    matches!(&names[..], [bin, account, name] if bin == "$RECYCLE.BIN" && account.starts_with("S-1-") && name.starts_with("$R"))
}

/// Where the drive that has it begins, which may be in a folder. The letter's where Windows does not say.
fn volume(at: &Parts) -> PathBuf {
    let path = HSTRING::from(at.verbatim().as_path());
    let mut root = vec![0; LONGEST];
    // SAFETY: both live through the call.
    let told = unsafe { GetVolumePathNameW(&path, &mut root) };
    let length = root.iter().position(|c| *c == 0).unwrap_or(0);
    let found = told.ok().and_then(|()| parts(&root, length as u32));
    found.map_or_else(|| format!(r"{}:\", at.drive).into(), |root| root.path())
}

/// Takes the shell's string over.
///
/// # Safety
/// `name` is one the shell gave to its caller to free.
unsafe fn file_path(name: PWSTR) -> PathBuf {
    let path = OsString::from_wide(name.as_wide()).into();
    CoTaskMemFree(Some(name.0.cast()));
    path
}

/// While it lives Windows shows no "insert a disk" for this thread's calls, as it does for an empty card reader.
struct Quiet(THREAD_ERROR_MODE);

impl Quiet {
    fn new() -> Quiet {
        let quiet = SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
        let mut before = THREAD_ERROR_MODE::default();
        // SAFETY: it changes this thread only, and `drop` changes it back.
        let _ = unsafe { SetThreadErrorMode(quiet, Some(&mut before)) };
        Quiet(before)
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: what `new` found.
        let _ = unsafe { SetThreadErrorMode(self.0, None) };
    }
}

fn drives() -> Vec<Drive> {
    let _quiet = Quiet::new();
    // SAFETY: it takes nothing and has no conditions.
    let there = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate();
    letters
        .filter(|(i, _)| (there >> i) & 1 == 1)
        .filter_map(|(_, letter)| drive(letter))
        .collect()
}

/// `None`: it is on the network, a disc, not ready, or only another name for a folder.
fn drive(letter: char) -> Option<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let root = format!(r"{letter}:\");
    let name = HSTRING::from(&root);
    // SAFETY: the string lives through the call.
    let kind = unsafe { GetDriveTypeW(&name) };
    if ![REMOVABLE, FIXED].contains(&kind) || is_subst(letter) {
        return None;
    }
    // Fails quickly for a reader without a card and a drive that is locked.
    let label = label(letter)?;
    let (mut total, mut free) = (0, 0);
    // SAFETY: the string and the numbers live through the call.
    unsafe { GetDiskFreeSpaceExW(&name, Some(&mut free), Some(&mut total), None) }.ok()?;
    Some(Drive {
        root: root.into(),
        label,
        total,
        free,
    })
}

/// The name of a drive, empty when it has none. `None`: it is not ready.
fn label(letter: char) -> Option<String> {
    let root = HSTRING::from(format!(r"{letter}:\"));
    let mut label = [0; 261];
    // SAFETY: the string lives through the call, and the name is as long as its slice says.
    unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) }.ok()?;
    let label = label.split(|c| *c == 0).next().unwrap_or_default();
    Some(String::from_utf16_lossy(label))
}

/// The letter was given to a folder with `subst`: what is in it is on another drive.
fn is_subst(letter: char) -> bool {
    let device = HSTRING::from(format!("{letter}:"));
    let mut to = vec![0; LONGEST];
    // SAFETY: both live through the call.
    let length = unsafe { QueryDosDeviceW(&device, Some(&mut to)) } as usize;
    String::from_utf16_lossy(&to[..length]).starts_with(r"\??\")
}

/// An unseen window for the dialog to belong to. It is topmost, as the panel is, so that the dialog is not behind the
/// panel; and it is this process's own, so that no window of FinalTools is left disabled when the plug-in ends.
struct Owner(HWND);

impl Owner {
    fn new() -> Result<Owner> {
        // SAFETY: plain calls; the class is the system's.
        unsafe {
            let mut at = Default::default();
            // The dialog opens on the panel's screen.
            let _ = GetWindowRect(GetForegroundWindow(), &mut at);
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("DiskSpace"),
                WS_POPUP,
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                None,
                None,
                None,
                None,
            )
            .map(Owner)
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: made on this thread by `new`.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn choose() -> Result<PathBuf> {
    let owner = Owner::new()?;
    // SAFETY: COM is there on this thread, and every string given lives through its call.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(&HSTRING::from(tr!(
            "选择要查看的文件夹",
            "Choose a Folder to Scan"
        )))?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.Show(Some(owner.0))?;
        let chosen = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        Ok(file_path(chosen))
    }
}

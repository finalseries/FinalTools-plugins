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

use windows::core::{w, Result, HRESULT, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_CHANGED_STATE, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileStandardInfo, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    GetLogicalDrives, GetLongPathNameW, GetVolumeInformationW, QueryDosDeviceW,
    SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_SYSTEM, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, GETFINALPATHNAMEBYHANDLE_FLAGS,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Diagnostics::Debug::{
    SetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, THREAD_ERROR_MODE,
};
use windows::Win32::UI::Shell::{
    BHID_Transfer, FOLDERID_RecycleBinFolder, FileOpenDialog, IFileOpenDialog, ILCreateFromPathW,
    ILFree, IShellItem, ITransferSource, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    SHOpenFolderAndSelectItems, COPYENGINE_E_RECYCLE_BIN_NOT_FOUND,
    COPYENGINE_E_RECYCLE_FORCE_NUKE, COPYENGINE_E_RECYCLE_PATH_TOO_LONG,
    COPYENGINE_E_RECYCLE_SIZE_TOO_BIG, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, KF_FLAG_DEFAULT,
    SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use super::recycle::on_a_thread;
use super::{Binned, Desktop, Drive, Windows};
use crate::guard::{self, Parts, Places, Verdict};

#[cfg(test)]
mod tests;

const UNSURE: &str = "没能确认它在磁盘上的真实位置，不能删除。";
const A_LINK_OF_WINDOWS: &str = "这是 Windows 自己用的链接，不能删除。";
const A_DRIVE_HERE: &str = "这里连着另一个磁盘，不能删除。";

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
        let found = open(
            &asked,
            FILE_READ_ATTRIBUTES.0,
            FILE_FLAG_OPEN_REPARSE_POINT.0,
        );
        match found.ok().and_then(|file| Some((place(&file)?, file))) {
            Some((real, file)) => judge(&file, &real, &Places::of_this_computer()),
            // Windows shows some of its own to nobody, such as `pagefile.sys`: the name alone may tell why.
            None => match guard::verdict(path, &Places::of_this_computer()) {
                Verdict::Never(why) => Verdict::Never(why),
                _ => Verdict::Never(UNSURE),
            },
        }
    }

    fn recycle(&self, path: &Path) -> Binned {
        on_a_thread(|| put_in_bin(path).0).unwrap_or(Binned::Refused)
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
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0)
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
    guard::verdict(&real.path(), places)
}

/// Moves the thing itself, never what a link leads to, and says where in the bin it is. Needs a thread with an apartment.
fn put_in_bin(path: &Path) -> (Binned, Option<Parts>) {
    let stays = |why| (why, None);
    let Ok(asked) = Parts::of(path) else {
        return stays(Binned::Refused);
    };
    if is_remote(&asked) {
        return stays(Binned::Refused);
    }
    let itself = FILE_FLAG_OPEN_REPARSE_POINT.0;
    // It stays open to the end: that tells where the thing went, whatever is at its old place by then. With the right to
    // delete, a deletion could be taken back too; without it, as with a file in use, the rest has to do.
    let file = open(&asked, FILE_READ_ATTRIBUTES.0 | DELETE.0, itself)
        .or_else(|_| open(&asked, FILE_READ_ATTRIBUTES.0, itself));
    let file = match file {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return stays(Binned::Gone),
        Err(_) => return stays(Binned::Refused),
    };
    let Some(real) = place(&file) else {
        return stays(Binned::Refused);
    };
    if long(&asked).unwrap_or(asked) != real {
        return stays(Binned::Changed);
    }
    if let Verdict::Never(_) = judge(&file, &real, &Places::of_this_computer()) {
        return stays(Binned::Refused);
    }

    let sent = send(&file, &real);
    let saved = take_back(&file);
    match place(&file) {
        // Only the thing itself says that it is in the bin, and so not at its old place any more.
        Some(now) if is_binned(&now) => (Binned::Done, Some(now)),
        _ if saved == Some(true) => stays(Binned::WouldDelete),
        _ if saved == Some(false) => stays(Binned::Gone),
        Some(now) if now == real => stays(match sent {
            Err(e) if would_delete(e.code()) => Binned::WouldDelete,
            Err(e) if e.code() == E_CHANGED_STATE => Binned::Changed,
            _ => Binned::Refused,
        }),
        // Another program was faster.
        _ => match open(&real, FILE_READ_ATTRIBUTES.0, itself) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => stays(Binned::Gone),
            _ => stays(Binned::Changed),
        },
    }
}

/// One move into the bin of its drive. Needs a thread with an apartment.
fn send(file: &File, real: &Parts) -> Result<()> {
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
        // The shell goes by the name again: at the last moment, that is still what was looked at.
        if !is_still(file, real) {
            return Err(E_CHANGED_STATE.into());
        }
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

/// If the thing is about to be deleted, which nothing here asks for, stops that: it is only gone when the last one closes
/// it. `Some(true)`: it was, and it stays. `None`: it was not.
fn take_back(file: &File) -> Option<bool> {
    let mut about = FILE_STANDARD_INFO::default();
    let keep = FILE_DISPOSITION_INFO { DeleteFile: 0 };
    // SAFETY: the file is open through the calls, and both are given as long as they are.
    unsafe {
        let (to, size) = ((&raw mut about).cast(), size_of_val(&about) as u32);
        GetFileInformationByHandleEx(handle(file), FileStandardInfo, to, size).ok()?;
        (about.DeletePending != 0).then(|| {
            let (from, size) = ((&raw const keep).cast(), size_of_val(&keep) as u32);
            SetFileInformationByHandle(handle(file), FileDispositionInfo, from, size).is_ok()
        })
    }
}

/// The path still means the same thing.
fn is_still(file: &File, at: &Parts) -> bool {
    // The drive, and the number the file has there.
    let identity = |file: &File| {
        let mut about = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the file is open through the call.
        unsafe { GetFileInformationByHandle(handle(file), &mut about) }.ok()?;
        Some((
            about.dwVolumeSerialNumber,
            about.nFileIndexHigh,
            about.nFileIndexLow,
        ))
    };
    let there = open(at, FILE_READ_ATTRIBUTES.0, FILE_FLAG_OPEN_REPARSE_POINT.0);
    let there = there.ok().and_then(|file| identity(&file));
    there.is_some() && there == identity(file)
}

/// The path is in a recycle bin: `C:\$Recycle.Bin\<account>\$R…`, and of a drive in a folder, that folder's.
fn is_binned(at: &Parts) -> bool {
    let path = at.path();
    let folder = path.parent();
    folder.is_some_and(|f| f.iter().any(|n| n.eq_ignore_ascii_case("$Recycle.Bin")))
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
    let mut label = [0; 261];
    let (mut total, mut free) = (0, 0);
    // SAFETY: every string and number lives through its call, and is as long as its slice says.
    unsafe {
        if ![REMOVABLE, FIXED].contains(&GetDriveTypeW(&name)) || is_subst(letter) {
            return None;
        }
        // Fails quickly for a reader without a card and a drive that is locked.
        GetVolumeInformationW(&name, Some(&mut label), None, None, None, None).ok()?;
        GetDiskFreeSpaceExW(&name, Some(&mut free), Some(&mut total), None).ok()?;
    }
    let label = label.split(|c| *c == 0).next().unwrap_or_default();
    Some(Drive {
        root: root.into(),
        label: String::from_utf16_lossy(label),
        total,
        free,
    })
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
        dialog.SetTitle(w!("选择要查看的文件夹"))?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.Show(Some(owner.0))?;
        let chosen = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        Ok(file_path(chosen))
    }
}

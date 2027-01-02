//! What is asked of Windows about the window, the keyboard and the time.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

use lang::tr;
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The plug-in's window, and the one that has the keyboard for it: FinalTools' input window, for ours is never active. As
/// numbers, for other threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub own: isize,
    pub front: isize,
}

/// Whether this letter stands for a drive now. The drive is not asked: one of the network may take long to answer.
pub fn has_drive(letter: char) -> bool {
    // SAFETY: only asks.
    let all = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    let number = u32::from(letter.to_ascii_uppercase()).wrapping_sub(u32::from('A'));
    number < 26 && all & 1 << number != 0
}

/// What runs now: what its program is called, in small letters, and the number of what started it.
pub fn processes() -> Vec<(String, u32)> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut found = Vec::new();
    // SAFETY: what is made is closed, and the entry is as large as it says.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut there = Process32FirstW(all, &mut one).is_ok();
        while there {
            let name = one.szExeFile.split(|c| *c == 0).next().unwrap_or_default();
            let name = String::from_utf16_lossy(name).to_lowercase();
            found.push((name, one.th32ParentProcessID));
            there = Process32NextW(all, &mut one).is_ok();
        }
        let _ = CloseHandle(all);
    }
    found
}

/// Whether a program of this name runs, which is in small letters.
pub fn runs(program: &str) -> bool {
    processes().iter().any(|(name, _)| name == program)
}

fn prefix(place: &Path) -> Option<std::path::Prefix<'_>> {
    match place.components().next() {
        Some(std::path::Component::Prefix(on)) => Some(on.kind()),
        _ => None,
    }
}

/// The letter of the drive that a path is on.
fn letter(place: &Path) -> Option<char> {
    use std::path::Prefix;
    match prefix(place)? {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter.into()),
        // `\\.\C:`
        Prefix::DeviceNS(name) => match name.as_encoded_bytes() {
            [letter, b':'] if letter.is_ascii_alphabetic() => Some((*letter).into()),
            _ => None,
        },
        _ => None,
    }
}

/// Whether it is on the network, where to ask for anything may take long.
pub fn is_far(place: &Path) -> bool {
    use std::path::Prefix;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    /// `DRIVE_REMOTE`.
    const FAR: u32 = 4;
    match prefix(place) {
        Some(Prefix::UNC(..) | Prefix::VerbatimUNC(..)) => return true,
        Some(Prefix::DeviceNS(name)) if name.eq_ignore_ascii_case("UNC") => return true,
        _ => {}
    }
    // A drive without a letter is one of this computer.
    letter(place).is_some_and(|letter| {
        let root = windows::core::HSTRING::from(format!("{letter}:\\"));
        // SAFETY: the name lives through the call.
        unsafe { GetDriveTypeW(&root) == FAR }
    })
}

/// Whether a folder is known not to be there. One of the network is not asked: to wait for it would hold up the page.
pub fn is_gone(place: &Path) -> bool {
    letter(place).is_some_and(|l| !has_drive(l) || !is_far(place) && !place.is_dir())
}

/// A path that Windows gave, which is freed.
///
/// # Safety
/// It is one that is freed with `CoTaskMemFree`, and is not used after this.
unsafe fn taken(name: PWSTR) -> PathBuf {
    // SAFETY: as above.
    unsafe {
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        path.into()
    }
}

/// Gives this file another place on the same drive, whatever it is called by now. An error when something is there already.
pub fn rename(file: &std::fs::File, to: &Path) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Storage::FileSystem::*;
    let mut name = OsString::new();
    // Longer ones are only taken so.
    if to.as_os_str().len() > 240 && !to.to_string_lossy().starts_with(r"\\") && to.is_absolute() {
        name.push(r"\\?\");
    }
    name.push(to);
    let name: Vec<u16> = name.encode_wide().collect();
    let begins = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    // With a nought at its end.
    let long = (begins + (name.len() + 1) * 2).max(size_of::<FILE_RENAME_INFO>());
    let mut room = vec![0u64; long.div_ceil(8)];
    let about = room.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: there is room for it and for the name behind it, where it is as its kind has to be, and all of it was nought: then
    // nothing is written over. The handle is this file's, and all lives through the call.
    unsafe {
        (*about).FileNameLength = (name.len() * 2) as u32;
        let at = about.cast::<u8>().add(begins).cast::<u16>();
        at.copy_from_nonoverlapping(name.as_ptr(), name.len());
        let own = HANDLE(file.as_raw_handle());
        SetFileInformationByHandle(own, FileRenameInfo, about.cast(), long as u32)
    }
    // Windows' own number is in the lower half.
    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
}

/// Makes a folder that is only another way to `there`, a folder of this computer. Whoever removes it does nothing to that one.
/// It is of the kind that needs no rights of its own.
pub fn link(link: &Path, there: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    use windows::Win32::System::IO::DeviceIoControl;
    /// `IO_REPARSE_TAG_MOUNT_POINT`.
    const KIND: u32 = 0xa000_0003;
    if !matches!(prefix(there), Some(std::path::Prefix::Disk(_))) || !there.is_absolute() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let there = there.as_os_str().encode_wide();
    // Windows knows no other line here.
    let there = there.map(|c| {
        if c == u16::from(b'/') {
            u16::from(b'\\')
        } else {
            c
        }
    });
    let name: Vec<u16> = r"\??\".encode_utf16().chain(there).collect();
    // The name, and another to be shown, which is none. Each has a nought at its end.
    let bytes = u16::try_from(name.len() * 2).ok().filter(|b| *b < 16_000);
    let bytes = bytes.ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut all = KIND.to_le_bytes().to_vec();
    for number in [8 + bytes + 4, 0, 0, bytes, bytes + 2, 0].into_iter() {
        all.extend(number.to_le_bytes());
    }
    for letter in name.into_iter().chain([0, 0]) {
        all.extend(letter.to_le_bytes());
    }
    std::fs::create_dir(link)?;
    let made = (|| {
        let mut how = std::fs::OpenOptions::new();
        how.write(true)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0);
        let own = how.open(link)?;
        let (from, long) = (all.as_ptr().cast(), all.len() as u32);
        let mut wrote = 0;
        // SAFETY: it is as long as it says and lives through the call, as does the handle.
        unsafe {
            let own = HANDLE(own.as_raw_handle());
            let wrote = Some(&raw mut wrote);
            DeviceIoControl(
                own,
                FSCTL_SET_REPARSE_POINT,
                Some(from),
                long,
                None,
                0,
                wrote,
                None,
            )
        }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir(link);
    }
    made
}

/// The very file that is called so, which nobody else changes, moves or deletes for as long as this is there; and whether we may.
fn itself(path: &Path) -> std::io::Result<(std::fs::File, bool)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    };
    let open = |access: u32| {
        let mut how = std::fs::OpenOptions::new();
        how.access_mode(access).share_mode(FILE_SHARE_READ.0);
        // A link itself, not what it leads to.
        how.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
        how.open(path)
    };
    let (own, may) = match open(GENERIC_READ.0 | DELETE.0) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            (open(GENERIC_READ.0)?, false)
        }
        own => (own?, true),
    };
    if !own.metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    Ok((own, may))
}

/// Takes hold of a file, to give it another place.
pub fn take(path: &Path) -> std::io::Result<std::fs::File> {
    let (own, may) = itself(path)?;
    may.then_some(own)
        .ok_or(std::io::ErrorKind::PermissionDenied.into())
}

/// A file that nobody else changes, moves or deletes for as long as this is there.
pub struct Held {
    pub file: std::fs::File,
    /// The very thing that is called so, which is what is deleted.
    own: std::fs::File,
    /// It may be deleted.
    may: bool,
}

impl Held {
    pub fn new(path: &Path) -> std::io::Result<Held> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Foundation::GENERIC_READ;
        use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
        let (own, may) = itself(path)?;
        // What a cloud has yet to bring is only read in the usual way.
        let mut how = std::fs::OpenOptions::new();
        how.access_mode(GENERIC_READ.0);
        how.share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0);
        let file = how.open(path)?;
        // A folder on the way may lead elsewhere since. What is read has to be what is deleted.
        if number(&own)? != number(&file)? {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        Ok(Held { file, own, may })
    }

    /// Whether it is gone.
    pub fn delete(self) -> bool {
        // Not every drive lets go of one that is open twice.
        drop(self.file);
        self.may && delete(self.own)
    }
}

/// What tells a file from every other one, and a link from what it leads to.
fn number(file: &std::fs::File) -> std::io::Result<[u32; 3]> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Storage::FileSystem::*;
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is this file's, and what is written to lives through the call.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut about) }
        .map_err(|e| std::io::Error::other(e.message()))?;
    let (high, low) = (about.nFileIndexHigh, about.nFileIndexLow);
    Ok([about.dwVolumeSerialNumber, high, low])
}

/// What tells a file as it is now from any other one, and from what it was before: not only when it was written to, which whoever
/// copies may set as they like, but also when anything of it changed at all.
pub fn mark(path: &Path) -> std::io::Result<String> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Storage::FileSystem::*;
    let mut how = std::fs::OpenOptions::new();
    // Also while another program has it.
    how.access_mode(FILE_READ_ATTRIBUTES.0);
    let file = how.open(path)?;
    let mut about = FILE_BASIC_INFO::default();
    let long = size_of_val(&about) as u32;
    let to = (&raw mut about).cast();
    // SAFETY: the handle is this file's, and what is written to is as long as it says and lives through the call.
    unsafe { GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), FileBasicInfo, to, long) }
        .map_err(|e| std::io::Error::other(e.message()))?;
    let times = (about.CreationTime, about.LastWriteTime, about.ChangeTime);
    Ok(format!(
        "{:?} {times:?} {}",
        number(&file)?,
        file.metadata()?.len()
    ))
}

/// A new file that nobody else changes, moves or deletes for as long as this is there.
pub fn create(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_READ};
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    how.access_mode(GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0);
    how.share_mode(FILE_SHARE_READ.0);
    how.open(path)
}

/// Deletes this file, wherever it is by now. Whether it is gone.
pub fn delete(file: std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Storage::FileSystem::*;
    let own = HANDLE(file.as_raw_handle());
    let new = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    let old = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let set = |kind, what: *const std::ffi::c_void, long: usize| {
        // SAFETY: the handle is this file's, and what is given is as long as it says and lives through the call.
        unsafe { SetFileInformationByHandle(own, kind, what, long as u32) }.is_ok()
    };
    // Not every drive knows the first.
    set(
        FileDispositionInfoEx,
        (&raw const new).cast(),
        size_of_val(&new),
    ) || set(
        FileDispositionInfo,
        (&raw const old).cast(),
        size_of_val(&old),
    )
}

/// The person's documents, wherever they moved them.
pub fn documents() -> Option<PathBuf> {
    known(&FOLDERID_Documents)
}

pub fn desktop() -> Option<PathBuf> {
    known(&FOLDERID_Desktop)
}

fn known(folder: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: what it gives is taken once.
    unsafe {
        let name = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        Some(taken(name))
    }
}

/// Whether there is a drive of this letter that stays in the computer.
pub fn is_fixed(letter: char) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    /// `DRIVE_FIXED`.
    const FIXED: u32 = 3;
    let root = windows::core::HSTRING::from(format!("{letter}:\\"));
    // SAFETY: the name lives through the call.
    has_drive(letter) && unsafe { GetDriveTypeW(&root) == FIXED }
}

/// Does something that needs COM, on a thread that may not have it.
fn with_com<T>(what: impl FnOnce() -> T) -> T {
    // SAFETY: paired below, after all that was made in between is gone.
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let done = what();
    if entered.is_ok() {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    done
}

/// What shortcuts lead to, as it is written in them: nothing is looked for when it is not there any more.
pub fn lead_to(links: &[PathBuf]) -> Vec<PathBuf> {
    use windows::core::{Interface, HSTRING};
    let all = || -> windows::core::Result<Vec<PathBuf>> {
        // SAFETY: COM is there on this thread, and every string lives through its call.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            let lead = |path: &PathBuf| {
                let mut name = [0; 1024];
                file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
                    .ok()?;
                link.GetPath(&mut name, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                    .ok()?;
                let long = name.iter().position(|c| *c == 0)?;
                let name = filled(&OsString::from_wide(&name[..long]))?;
                (!name.as_os_str().is_empty()).then_some(name)
            };
            Ok(links.iter().filter_map(lead).collect())
        }
    };
    with_com(all).unwrap_or_default()
}

/// A path with the names between two `%` in it filled in by Windows.
fn filled(path: &std::ffi::OsStr) -> Option<PathBuf> {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let mut filled = [0; 1024];
    // SAFETY: the name lives through the call, and no more is written than there is room for.
    let long = unsafe {
        ExpandEnvironmentStringsW(&windows::core::HSTRING::from(path), Some(&mut filled))
    } as usize;
    // With the nought at its end.
    let name = filled.get(..long.checked_sub(1)?)?;
    Some(OsString::from_wide(name).into())
}

/// Has the person choose a folder, or `several`, and waits for it. None when they think better of it. For a thread of its own.
pub fn ask_for_folders(several: bool) -> Vec<PathBuf> {
    with_com(|| choose(several)).unwrap_or_default()
}

fn choose(several: bool) -> windows::core::Result<Vec<PathBuf>> {
    // SAFETY: COM is there on this thread, every string lives through its call, and what is given is taken once.
    unsafe {
        let mut at = RECT::default();
        // On the screen where the person is. It belongs to an unseen window of ours, in front as FinalTools' may be.
        let _ = GetWindowRect(GetForegroundWindow(), &mut at);
        let name = windows::core::HSTRING::from(tr!("复古游戏", "Retro Games"));
        let owner = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            &name,
            WS_POPUP,
            at.left,
            at.top,
            at.right - at.left,
            at.bottom - at.top,
            None,
            None,
            None,
            None,
        )?;
        let ask = || {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&windows::core::HSTRING::from(tr!(
                "选择放游戏的文件夹",
                "Choose a Folder with Games"
            )))?;
            let mut how = FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM;
            if several {
                how |= FOS_ALLOWMULTISELECT;
            }
            dialog.SetOptions(dialog.GetOptions()? | how)?;
            dialog.Show(Some(owner))?;
            let chosen = dialog.GetResults()?;
            (0..chosen.GetCount()?)
                .map(|n| {
                    Ok(taken(
                        chosen.GetItemAt(n)?.GetDisplayName(SIGDN_FILESYSPATH)?,
                    ))
                })
                .collect()
        };
        let chosen = ask();
        let _ = DestroyWindow(owner);
        chosen
    }
}

impl Place {
    /// The window that `own` stands in, if it is in front: FinalTools puts `own` under the input row, as wide as its input
    /// window and within it.
    pub fn of(own: u64) -> Option<Place> {
        let own = HWND(own as usize as _);
        let place = |window| {
            let mut place = RECT::default();
            // SAFETY: only asks, and the place outlives the call.
            let asked = unsafe { GetWindowRect(window, &mut place) };
            asked.ok().map(|()| place)
        };
        // SAFETY: only asks.
        let (front, seen) = unsafe { (GetForegroundWindow(), IsWindowVisible(own).as_bool()) };
        if !seen || front == own || front.is_invalid() {
            return None;
        }
        is_within(place(own)?, place(front)?).then_some(Place {
            own: own.0 as isize,
            front: front.0 as isize,
        })
    }

    /// Whether the keyboard is there now, and the person sees what is done with it. Nothing is asked of it otherwise.
    pub fn holds(self) -> bool {
        // SAFETY: only asks. A window that is gone is not visible.
        unsafe {
            GetForegroundWindow().0 as isize == self.front
                && IsWindowVisible(HWND(self.own as _)).as_bool()
        }
    }
}

fn is_within(own: RECT, input: RECT) -> bool {
    (own.left, own.right) == (input.left, input.right)
        && own.left < own.right
        && own.top > input.top
        && own.top < own.bottom
        && own.bottom <= input.bottom
}

/// Whether a key is down now, by Windows' number for it.
pub fn is_down(key: u16) -> bool {
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// What is written on a key with a character of its own on this keyboard.
pub fn written(key: u16) -> Option<char> {
    // SAFETY: only asks. The highest bit is of an accent that waits for its letter.
    let says = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_CHAR) } & 0x7fff_ffff;
    char::from_u32(says).filter(|c| !c.is_control() && !c.is_whitespace())
}

/// Whether the screen is kept on: nobody touches the computer while a pad is played with.
pub fn stay_awake(on: bool) {
    use windows::Win32::System::Power::*;
    let how = if on {
        ES_CONTINUOUS | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: no pointers. It is of this thread, and ends with it.
    unsafe { SetThreadExecutionState(how) };
}

/// The other programs go first.
pub fn go_last() {
    // SAFETY: this thread's own.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Wakes a thread at a time. An ordinary sleep ends up to 16 milliseconds late.
pub struct Alarm(Option<HANDLE>);

impl Alarm {
    pub fn new() -> Alarm {
        let how = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
        // SAFETY: a timer of this process, closed below.
        Alarm(unsafe { CreateWaitableTimerExW(None, None, how, TIMER_ALL_ACCESS.0) }.ok())
    }

    pub fn wait(&self, until: Instant) {
        let rest = until.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return;
        }
        // In units of 100 nanoseconds, and from now on when it is below zero.
        let due = -(rest.as_nanos() as i64 / 100).max(1);
        // SAFETY: the time is read during the call, and the timer lives as long as this.
        let set = self.0.filter(|timer| unsafe {
            SetWaitableTimer(*timer, &due, 0, None, None, false).is_ok()
        });
        match set {
            // SAFETY: as above.
            Some(timer) => unsafe {
                WaitForSingleObject(timer, rest.as_millis() as u32 + 20);
            },
            None => std::thread::sleep(rest),
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            // SAFETY: made above, and not used after this.
            let _ = unsafe { CloseHandle(timer) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_the_network_is_told_by_its_path() {
        for far in [
            r"\\nas\games",
            r"\\?\UNC\nas\games\gba",
            r"\\.\UNC\nas\games",
        ] {
            assert!(is_far(Path::new(far)) && !is_gone(Path::new(far)));
        }
        let letters = [r"C:\games", r"\\?\c:\games", r"\\.\C:\games"].map(|p| letter(Path::new(p)));
        assert!(letters
            .iter()
            .all(|l| l.unwrap().eq_ignore_ascii_case(&'c')));
        let volume = r"\\?\Volume{00000000-0000-0000-0000-000000000000}\games";
        for near in [volume, "games"] {
            assert!(!is_far(Path::new(near)));
        }
    }
    use std::time::Duration;

    #[test]
    fn only_the_input_window_is_what_the_panel_stands_in() {
        let place = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let own = place(100, 272, 1570, 1160);
        assert!(is_within(own, place(100, 200, 1570, 1160)));
        assert!(!is_within(own, place(0, 0, 2560, 1440)));
        assert!(!is_within(own, own));
        assert!(!is_within(RECT::default(), RECT::default()));
        assert_eq!(Place::of(0), None);
    }

    #[test]
    fn an_alarm_is_never_early() {
        let alarm = Alarm::new();
        for millis in [0, 1, 5, 17] {
            let until = Instant::now() + Duration::from_millis(millis);
            alarm.wait(until);
            assert!(Instant::now() + Duration::from_micros(300) >= until);
        }
    }
}

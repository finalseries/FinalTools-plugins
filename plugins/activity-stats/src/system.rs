//! What is asked of Windows itself.

use std::ffi::c_void;
use std::fs::File;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, OnceLock, PoisonError};

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::{w, Free, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Authentication::Identity::{
    LsaFreeReturnBuffer, LsaGetLogonSessionData,
};
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::{CreateDirectoryW, WRITE_DAC};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_HANDLE};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::disk::held::Held;
use crate::frame::{Area, Screen};

/// `%LOCALAPPDATA%` of the account the program runs as.
pub fn local_data() -> Option<PathBuf> {
    // SAFETY: the text is the caller's to free, once, after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as _));
        text.ok().map(PathBuf::from)
    }
}

fn token() -> windows::core::Result<Owned> {
    let mut token = HANDLE::default();
    // SAFETY: the handle is closed by `Owned`, once.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)? };
    Ok(Owned(token))
}

/// Closed when it is dropped.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        unsafe { self.0.free() };
    }
}

/// What the program may do, which it has from the FinalTools that starts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    /// Those of a person's programs.
    Usual,
    /// Any others: an administrator's, or fewer than the usual.
    Other,
    /// Windows does not say, and then it is not taken for the usual ones (AS-SAFE-11).
    Unknown,
}

/// By both, as an account whose programs all are an administrator's has no other token, and one of the system's has neither.
pub fn rights() -> Rights {
    let of = || -> windows::core::Result<Rights> {
        let token = token()?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        // SAFETY: it is of the length said and outlives the call.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                Some((&raw mut elevation).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )?;
        }
        Ok(match (elevation.TokenIsElevated, level(&token)) {
            (_, None) => Rights::Unknown,
            (0, Some(MEDIUM)) => Rights::Usual,
            _ => Rights::Other,
        })
    };
    of().unwrap_or(Rights::Unknown)
}

/// How much whoever has that token may do: a number that is higher for more. None where Windows does not say.
pub fn level(token: &Owned) -> Option<u32> {
    // The label, and its number behind it.
    let mut label = [0u64; 16];
    let mut length = 0;
    // SAFETY: it is of the length said and outlives the call; the number in it points into the same buffer, and is read while
    // that is there.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(label.as_mut_ptr().cast()),
            size_of_val(&label) as u32,
            &mut length,
        )
        .ok()?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}

/// `SECURITY_MANDATORY_MEDIUM_RID`
const MEDIUM: u32 = 0x2000;

/// The person's sign-in, which no other has, also not after the computer was started again.
pub fn login() -> Option<String> {
    let token = token().ok()?;
    let mut of = TOKEN_STATISTICS::default();
    let mut length = 0;
    let mut data = std::ptr::null_mut();
    // SAFETY: the structure is of the length said; what Windows gives is read before it is given back, once.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenStatistics,
            Some((&raw mut of).cast()),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut length,
        )
        .ok()?;
        let id = of.AuthenticationId;
        LsaGetLogonSessionData(&id, &mut data).ok().ok()?;
        // To the minute, as every time that is kept (AS-REQ-201).
        let since = (*data).LogonTime / 600_000_000;
        let _ = LsaFreeReturnBuffer(data.cast());
        Some(format!("{:x}-{:x}-{since:x}", id.HighPart, id.LowPart))
    }
}

/// The account's number, as text. A process has the same one until it ends.
pub fn account() -> windows::core::Result<String> {
    static ACCOUNT: OnceLock<String> = OnceLock::new();
    if let Some(of) = ACCOUNT.get() {
        return Ok(of.clone());
    }
    let of = read_account()?;
    Ok(ACCOUNT.get_or_init(|| of).clone())
}

fn read_account() -> windows::core::Result<String> {
    let token = token()?;
    // The longest there is, with the pointer to it in front, on a boundary for that.
    let mut user = [0u64; 32];
    let mut length = 0;
    // SAFETY: the buffer is as long as said and holds what the pointer in it points to; the text is copied before it is freed.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            size_of_val(&user) as u32,
            &mut length,
        )?;
        sid_text((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// SAFETY: `sid` is one, and lives.
unsafe fn sid_text(sid: PSID) -> windows::core::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: the text is copied before it is freed, once.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let sid = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        sid.map_err(|_| windows::core::Error::from(E_FAIL))
    }
}

/// Who owns something and who may do what with it, as Windows gave it. Freed once, when it is dropped.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: nothing else frees it, and what was read of it is not kept.
        unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
    }
}

impl Descriptor {
    fn new(text: &str) -> windows::core::Result<Descriptor> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text outlives the call, and what Windows makes is this one's to free.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        Ok(Descriptor(descriptor))
    }

    /// Of what is open with the right to be asked for it.
    fn of(it: HANDLE) -> Option<Descriptor> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: as above, and the handle is open.
        let asked = unsafe {
            GetSecurityInfo(
                it,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&mut descriptor),
            )
        };
        (asked == ERROR_SUCCESS).then(|| Descriptor(descriptor))
    }

    /// For what is made with it while this lives.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0 .0,
            bInheritHandle: false.into(),
        }
    }

    /// The list of who may do what. Null where there is none.
    fn list(&self) -> windows::core::Result<*mut ACL> {
        let (mut list, mut has, mut by_default) =
            (std::ptr::null_mut(), false.into(), false.into());
        // SAFETY: the descriptor lives, and so does the list, as it is a part of that.
        unsafe { GetSecurityDescriptorDacl(self.0, &mut has, &mut list, &mut by_default)? };
        Ok(if has.as_bool() {
            list
        } else {
            std::ptr::null_mut()
        })
    }

    /// Whether what the folder it is in allows is not allowed by that here as well.
    fn is_protected(&self) -> bool {
        let (mut control, mut revision) = (SECURITY_DESCRIPTOR_CONTROL::default(), 0);
        // SAFETY: the descriptor lives, and both outlive the call.
        let read = unsafe { GetSecurityDescriptorControl(self.0, &mut control.0, &mut revision) };
        read.is_ok() && control.contains(SE_DACL_PROTECTED)
    }

    /// Whether it belongs to the account `own`, Windows or administrators. Not where Windows does not say.
    fn is_owned_by(&self, own: &str) -> bool {
        let (mut owner, mut by_default) = (PSID::default(), false.into());
        // SAFETY: the descriptor lives, and so does the number of the account in it.
        unsafe {
            GetSecurityDescriptorOwner(self.0, &mut owner, &mut by_default).is_ok()
                && is_one_of_us(owner, own)
        }
    }

    /// Whether nobody but the account `own`, Windows and administrators has any right, or can give themselves one, as
    /// the owner of a thing can.
    fn is_of_one(&self, own: &str) -> bool {
        // Without a list everybody may do everything.
        let Some(list) = self.list().ok().filter(|l| !l.is_null()) else {
            return false;
        };
        // SAFETY: the list lives as the descriptor does. Every entry begins with its header, and one that allows
        // something has the account's number where `SidStart` is.
        let is_allowed = |n: u32| unsafe {
            let mut entry: *mut c_void = std::ptr::null_mut();
            if GetAce(list, n, &mut entry).is_err() {
                return false;
            }
            match (*entry.cast::<ACE_HEADER>()).AceType {
                ALLOWED => {
                    let start = &raw mut (*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart;
                    is_one_of_us(PSID(start.cast()), own)
                }
                DENIED => true,
                _ => false,
            }
        };
        // SAFETY: as above.
        let count: u32 = unsafe { (*list).AceCount.into() };
        self.is_owned_by(own) && (0..count).all(is_allowed)
    }
}

/// SAFETY: `of` is the number of an account or nothing, and lives.
unsafe fn is_one_of_us(of: PSID, own: &str) -> bool {
    // SAFETY: as said above.
    unsafe {
        !of.is_invalid()
            && (IsWellKnownSid(of, WinLocalSystemSid).as_bool()
                || IsWellKnownSid(of, WinBuiltinAdministratorsSid).as_bool()
                || sid_text(of).is_ok_and(|t| t == own))
    }
}

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE`.
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;

/// Makes the folder, which this account alone may use, whatever the folder it is in allows. One that is there gets
/// the same, unless it has nothing of this program in it and is another's. What belongs to another account is not changed. It fails when somebody else may still read what
/// will be in it, or it is only a way to another folder.
pub fn make_private(folder: &Path, own: &[&str]) -> std::io::Result<()> {
    let account = account()?;
    // Nothing from above; all for the account, for what is in it too.
    let wanted = Descriptor::new(&format!("D:P(A;OICI;FA;;;{account})"))?;
    // SAFETY: all lives through the call.
    match unsafe { CreateDirectoryW(&HSTRING::from(folder), Some(&wanted.attributes())) } {
        Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => {}
        done => done?,
    }
    // It stays the one that is looked at until all is done.
    let held = Held::with(folder, None, WRITE_DAC.0)?;
    let is =
        |of: &dyn Fn(&Descriptor) -> bool| Descriptor::of(held.handle()).is_some_and(|d| of(&d));
    if !is(&|d| d.is_owned_by(&account)) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    if !is(&|d| d.is_protected() && d.is_of_one(&account)) {
        // That it cannot be said what is in it is not that there is nothing.
        let names = std::fs::read_dir(folder)?
            .map(|e| Ok(e?.file_name()))
            .collect::<std::io::Result<Vec<_>>>()?;
        let is_ours = names.iter().any(|n| own.iter().any(|o| n == *o));
        if is_ours || names.is_empty() {
            restrict(&held, &wanted)?;
        }
    }
    match is(&|d| d.is_of_one(&account)) {
        true => Ok(()),
        false => Err(std::io::ErrorKind::PermissionDenied.into()),
    }
}

/// Whether nobody but this account, Windows and administrators has any right to the folder.
pub fn is_private(folder: &Path) -> bool {
    Held::new(folder, None).is_ok_and(|held| is_of_one(held.handle()))
}

/// The same of a file or folder that is open with `READ_CONTROL`. Not where Windows does not say.
pub fn is_of_one(it: HANDLE) -> bool {
    let of = Descriptor::of(it).zip(account().ok());
    of.is_some_and(|(of, own)| of.is_of_one(&own))
}

/// For what is in it as well, as far as that has its rights from there.
fn restrict(folder: &Held, to: &Descriptor) -> windows::core::Result<()> {
    let list = to.list()?;
    // SAFETY: the list lives as the descriptor does, and the handle is open with the right for it.
    unsafe {
        SetSecurityInfo(
            folder.handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(list),
            None,
        )
        .ok()
    }
}

/// One of the two pipes the other process of this program is spoken to by. It is taken out of its place, so that nothing else
/// writes into it, and no program started from here holds it open.
/// Only the first who asks gets it.
pub fn take_pipe(of: STD_HANDLE) -> Option<File> {
    static TAKES: Mutex<()> = Mutex::new(());
    let _one = TAKES.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: the handle is the process's own, taken out of its place before the one `File` that closes it is made, also when
    // the last step fails.
    unsafe {
        let pipe = GetStdHandle(of).ok().filter(|h| !h.is_invalid())?;
        SetStdHandle(of, HANDLE::default()).ok()?;
        let file = File::from_raw_handle(pipe.0);
        SetHandleInformation(pipe, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).ok()?;
        Some(file)
    }
}

/// Until that process is gone.
pub fn wait_for(process: &OwnedHandle) {
    // SAFETY: the handle lives, and is one that may be waited for.
    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), INFINITE) };
}

/// Passes on what this process has: that it may bring a window to the front, for the person did something here last.
pub fn let_come_forward(process: u32) {
    // SAFETY: a call by value. When this process may not, neither may that one, and its button in the taskbar flashes.
    let _ = unsafe { AllowSetForegroundWindow(process) };
}

/// The build of Windows, such as 26100.
pub fn build() -> u32 {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its length and outlives the call.
    let _ = unsafe { RtlGetVersion(&mut version) };
    version.dwBuildNumber
}

/// Whether the computer itself is x64, and not one that only acts as if. Not where Windows does not say.
pub fn is_x64() -> bool {
    let (mut of_process, mut of_computer) =
        (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    // SAFETY: both outlive the call.
    let asked =
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut of_process, Some(&mut of_computer)) };
    asked.is_ok() && of_computer == IMAGE_FILE_MACHINE_AMD64
}

/// Says why there is no window, and waits for it to be read.
pub fn explain(title: &str, text: &str) {
    // SAFETY: both texts outlive the call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        )
    };
}

/// Windows asks programs to end by these numbers, the highest first. FinalTools has the usual one, and ends this one with
/// itself: this one is to have heard of it before.
pub fn hear_of_the_end_first() {
    // SAFETY: a call by value.
    let _ = unsafe { SetProcessShutdownParameters(0x3ff, 0) };
}

/// The program is there once for each account in a session.
pub enum Instance {
    /// This one. It is told when it is chosen again from another FinalTools.
    First(Receiver<()>),
    /// There is one, and it was told if it was to be.
    Told,
    /// There is one that cannot be told, or nobody can say that there is none.
    NotTold,
}

/// The one that is there stays it until its process ends, whatever becomes of what it is given here. `name` tells the ones for
/// tests apart. `tells` is whether the one that is there comes forward because of this one.
pub fn claim(name: &str, tells: bool) -> Instance {
    let Ok(sid) = account() else {
        return Instance::NotTold;
    };
    // The one that is there may have an administrator's rights, and this one not. So the account may use
    // both from there: all that can be done with them is to have the window come forward.
    let Ok(rights) = Descriptor::new(&format!("D:(A;;GA;;;{sid})S:(ML;;NW;;;ME)")) else {
        return Instance::NotTold;
    };
    let attributes = rights.attributes();
    let mutex = HSTRING::from(format!(r"Local\{name}-{sid}"));
    let event = HSTRING::from(format!(r"Local\{name}-{sid}-show"));
    // SAFETY: the handles stay open as long as the process, which is what they are for. The rights and the texts outlive
    // the calls.
    unsafe {
        // First what the others are told by: whoever finds that there is one can tell it from then on, and it hears that
        // even if it does not listen yet.
        let event = CreateEventW(Some(&attributes), false, false, &event);
        let taken = match CreateMutexW(Some(&attributes), false, &mutex) {
            Ok(mut mutex) => {
                let taken = GetLastError() == ERROR_ALREADY_EXISTS;
                if taken || event.is_err() {
                    // Or this one would be there itself for whoever comes next: one that is there already, or that nobody
                    // could tell.
                    mutex.free();
                }
                taken
            }
            // There is one that this program may not even ask for.
            Err(_) => return Instance::NotTold,
        };
        if taken && !tells {
            Instance::Told
        } else if taken {
            // The person has just chosen this one, so it may pass on the right to come forward.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            match event.and_then(|e| SetEvent(e)) {
                Ok(()) => Instance::Told,
                Err(_) => Instance::NotTold,
            }
        } else if let Ok(event) = event {
            let (tx, rx) = channel();
            let event = event.0 as usize;
            std::thread::spawn(move || {
                while WaitForSingleObject(HANDLE(event as _), INFINITE) == WAIT_OBJECT_0
                    && tx.send(()).is_ok()
                {}
            });
            Instance::First(rx)
        } else {
            Instance::NotTold
        }
    }
}

/// The screens, each with its number.
pub fn screens() -> Vec<(u64, Screen)> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut x, mut y) = (96, 96);
        // SAFETY: `all` is the list below, which lives until the enumeration returns; the rest outlives its call.
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                let work = info.rcWork;
                let work = Area {
                    x: work.left as f32,
                    y: work.top as f32,
                    width: (work.right - work.left) as f32,
                    height: (work.bottom - work.top) as f32,
                };
                let border = GetSystemMetricsForDpi(SM_CYSIZEFRAME, x)
                    + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, x);
                let frame = GetSystemMetricsForDpi(SM_CYCAPTION, x) + 2 * border;
                let screen = Screen {
                    work,
                    scale: x as f32 / 96.,
                    // GPUI takes one half of the title bar and the edges as above and the other as below. Of the lower
                    // edge one pixel is drawn.
                    above: (frame / 2) as f32,
                    below: (frame - frame / 2 - border + 1) as f32,
                    is_first: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                };
                (*(all.0 as *mut Vec<(u64, Screen)>)).push((monitor.0 as u64, screen));
            }
        }
        TRUE
    }
    let mut all: Vec<(u64, Screen)> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// How long the computer has been on, in milliseconds, with the time it slept and without it. Nobody can set either.
pub fn on_and_awake() -> (i64, i64) {
    let mut awake = 0;
    // SAFETY: the number outlives the call.
    let (on, _) = unsafe { (GetTickCount64(), QueryUnbiasedInterruptTime(&mut awake)) };
    (on as i64, (awake / 10_000) as i64)
}

/// The same point in time in the person's zone, as [`crate::time::text`] takes it.
pub fn local(milliseconds: i64) -> i64 {
    // From 1601 to 1970, in tenths of microseconds.
    const EPOCH: i64 = 116_444_736_000_000_000;
    let ticks = milliseconds
        .saturating_mul(10_000)
        .saturating_add(EPOCH)
        .max(0) as u64;
    let of = |t: u64| FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    let (mut there, mut here, mut time) = Default::default();
    // SAFETY: all outlive the calls.
    let done = unsafe {
        FileTimeToSystemTime(&of(ticks), &mut there)
            .and_then(|()| SystemTimeToTzSpecificLocalTime(None, &there, &mut here))
            .and_then(|()| SystemTimeToFileTime(&here, &mut time))
    };
    if done.is_err() {
        return milliseconds;
    }
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (ticks as i64 - EPOCH) / 10_000
}

pub fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// Brings the window up from the task bar and to the front. Where Windows does not allow that, its button there flashes
///.
pub fn bring_forward(window: HWND) {
    // SAFETY: the window may be gone by now, and then nothing happens; the structure outlives the call.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        if !SetForegroundWindow(window).as_bool() {
            let flash = FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: window,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 5,
                dwTimeout: 0,
            };
            let _ = FlashWindowEx(&flash);
        }
    }
}

/// The colours of a contrast theme of Windows, when one is on: 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contrast {
    pub window: u32,
    pub text: u32,
    pub highlight: u32,
    pub on_highlight: u32,
}

/// How the person has set Windows to look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub contrast: Option<Contrast>,
    /// How much larger than usual text is to be: 1 to 2.25.
    pub text: f32,
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut length = size_of::<u32>() as u32;
    // SAFETY: a place for one number, of the length said.
    let asked = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut length),
        )
    };
    (asked == ERROR_SUCCESS).then_some(value)
}

/// Whether the taskbar is light, which is chosen apart from the rest.
pub fn is_taskbar_light() -> bool {
    let light = number(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("SystemUsesLightTheme"),
    );
    light == Some(1)
}

impl Look {
    /// A menu of Windows' own has the colours of a contrast theme, and otherwise is light.
    pub fn is_dark_menu(&self) -> bool {
        self.dark && self.contrast.is_none()
    }

    pub fn now() -> Look {
        let light = number(
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
        );
        let text = number(
            w!(r"Software\Microsoft\Accessibility"),
            w!("TextScaleFactor"),
        );
        #[cfg(feature = "trial")]
        if let Some(look) = crate::trial::look() {
            return look;
        }
        Look {
            dark: light == Some(0),
            contrast: contrast(),
            text: (text.unwrap_or(100) as f32 / 100.).clamp(1., 2.25),
        }
    }
}

fn contrast() -> Option<Contrast> {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its length and outlives the call; the name in it is Windows' own and not read.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if asked.is_err() || !contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    let color = |of| {
        // SAFETY: a call by value.
        let bgr = unsafe { GetSysColor(of) };
        (bgr & 0xff) << 16 | bgr & 0xff00 | bgr >> 16 & 0xff
    };
    Some(Contrast {
        window: color(COLOR_WINDOW),
        text: color(COLOR_WINDOWTEXT),
        highlight: color(COLOR_HIGHLIGHT),
        on_highlight: color(COLOR_HIGHLIGHTTEXT),
    })
}

/// What Windows tells the window and GPUI does not pass on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// Colours, a contrast theme or the size of text may be other ones.
    Look,
    /// The person signs out or turns the computer off. The program may be ended when this returns.
    SessionEnds,
}

type Listener = Box<dyn Fn(News)>;

/// Tells `listener` of each. It is called on the window's thread, at any time that messages are handled.
pub fn listen(window: HWND, listener: impl Fn(News) + 'static) {
    unsafe extern "system" fn heard(
        window: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        listener: usize,
    ) -> LRESULT {
        // SAFETY: the box made below, which is never let go: there is one window for as long as the process.
        let listener = unsafe { &*(listener as *const Listener) };
        match message {
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => listener(News::Look),
            WM_QUERYENDSESSION => {
                listener(News::SessionEnds);
                return LRESULT(1);
            }
            WM_PAINT => rest_if_minimized(window),
            _ => {}
        }
        // SAFETY: passed on as it came.
        unsafe { DefSubclassProc(window, message, w, l) }
    }
    let listener: Box<Listener> = Box::new(Box::new(listener));
    // SAFETY: the window is this thread's.
    let _ = unsafe { SetWindowSubclass(window, Some(heard), 1, Box::into_raw(listener) as usize) };
}

/// GPUI has a window painted at every refresh of the screen, a minimized one too, which costs as much as an open one.
/// Those that come while this waits become one. Anything but a painting ends the wait at once.
fn rest_if_minimized(window: HWND) {
    const REST_MS: u32 = 100;
    let others = QUEUE_STATUS_FLAGS(QS_ALLINPUT.0 & !QS_PAINT.0);
    // SAFETY: calls by value, on the window's thread.
    unsafe {
        if IsIconic(window).as_bool() {
            MsgWaitForMultipleObjectsEx(None, REST_MS, others, MWMO_INPUTAVAILABLE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::{leads, Temp};

    #[test]
    fn the_folder_is_this_accounts_alone() {
        let temp = Temp::new();
        let private = temp.0.join("private");
        make_private(&private, &[]).unwrap();
        assert!(is_private(&private));
        std::fs::write(private.join("settings.json"), "x").unwrap();
        assert_eq!(std::fs::read(private.join("settings.json")).unwrap(), b"x");
        make_private(&private, &["settings.json"]).unwrap();

        // Made by something else, and somebody else was let in. Nothing of it comes from above.
        let other = temp.0.join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("strange"), "").unwrap();
        let held = |of: &Path| Held::with(of, None, WRITE_DAC.0).unwrap();
        let of = |path: &Path| Descriptor::of(held(path).handle()).unwrap();
        let account = account().unwrap();
        let everyone = format!("D:P(A;OICI;FA;;;{account})(A;OICI;FR;;;WD)");
        restrict(&held(&other), &Descriptor::new(&everyone).unwrap()).unwrap();
        assert!(!is_private(&other) && !of(&other.join("strange")).is_of_one(&account));
        // It may be a folder of theirs, which is not touched, and then not used either.
        let why = make_private(&other, &["settings.json"]).unwrap_err();
        assert_eq!(why.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!is_private(&other));
        std::fs::write(other.join("settings.json"), "").unwrap();
        make_private(&other, &["settings.json"]).unwrap();
        assert!(is_private(&other));
        for name in ["strange", "settings.json"] {
            assert!(of(&other.join(name)).is_of_one(&account), "{name}");
            std::fs::read(other.join(name)).unwrap();
        }

        // Of a folder that is somewhere else nothing is changed.
        let (elsewhere, way) = (temp.0.join("elsewhere"), temp.0.join("way"));
        std::fs::create_dir(&elsewhere).unwrap();
        leads(&way, &elsewhere);
        assert!(make_private(&way, &[]).is_err());
        assert!(!of(&elsewhere).is_protected());
        std::fs::remove_dir(&way).unwrap();
    }

    /// Who owns a thing can let themselves in.
    #[test]
    fn what_another_one_owns_is_not_private() {
        let own = account().unwrap();
        let is = |text: &str| Descriptor::new(text).unwrap().is_of_one(&own);
        let all = format!("D:P(A;;FA;;;{own})(A;;FA;;;SY)(A;;FA;;;BA)");
        // Whose it is counts for itself: before anything is changed there is nothing else to go by.
        let is_ours = |text: &str| Descriptor::new(text).unwrap().is_owned_by(&own);
        for owner in [&*own, "SY", "BA"] {
            assert!(is(&format!("O:{owner}{all}")), "{owner}");
            assert!(is_ours(&format!("O:{owner}D:P(A;;FA;;;WD)")), "{owner}");
        }
        for owner in ["BU", "WD", "S-1-5-21-1-2-3-1001"] {
            assert!(!is(&format!("O:{owner}{all}")), "{owner}");
            assert!(!is_ours(&format!("O:{owner}{all}")), "{owner}");
        }
        assert!(!is_ours(&all));
        assert!(!is(&all), "nobody knows whose it is");
        assert!(!is(&format!("O:{own}D:P(A;;FR;;;BU)")));
        assert!(!is(&format!("O:{own}")), "everybody may do everything");
    }

    #[test]
    fn a_sign_in_is_the_same_each_time() {
        assert!(login().is_some());
        assert_eq!(login(), login());
        assert_ne!(rights(), Rights::Unknown);
    }

    #[test]
    fn the_second_one_tells_the_first() {
        let name = format!("as-test-{}", std::process::id());
        let Instance::First(shown) = claim(&name, true) else {
            panic!()
        };
        assert!(matches!(claim(&name, true), Instance::Told));
        let long = std::time::Duration::from_secs(10);
        shown.recv_timeout(long).unwrap();
        // One that comes without the person says nothing.
        assert!(matches!(claim(&name, false), Instance::Told));
        let short = std::time::Duration::from_millis(300);
        assert!(shown.recv_timeout(short).is_err());
    }

    #[test]
    fn one_that_could_not_be_told_is_not_the_first() {
        let name = format!("as-test-{}-deaf", std::process::id());
        let event = HSTRING::from(format!(r"Local\{name}-{}-show", account().unwrap()));
        // Something else has the name.
        // SAFETY: the text lives through the call, and the handle is closed once.
        let mut other = unsafe { CreateMutexW(None, false, &event) }.unwrap();
        assert!(matches!(claim(&name, true), Instance::NotTold));
        // SAFETY: as above.
        unsafe { other.free() };
        assert!(matches!(claim(&name, true), Instance::First(_)));
    }

    #[test]
    fn one_that_may_not_be_asked_for_is_there_all_the_same() {
        let name = format!("as-test-{}-closed", std::process::id());
        let mutex = HSTRING::from(format!(r"Local\{name}-{}", account().unwrap()));
        let nobody = Descriptor::new("D:").unwrap();
        // SAFETY: all lives through the call. The handle stays open until the process ends.
        let _there = unsafe { CreateMutexW(Some(&nobody.attributes()), false, &mutex) }.unwrap();
        assert!(matches!(claim(&name, true), Instance::NotTold));
        assert!(matches!(claim(&name, false), Instance::NotTold));
    }
}

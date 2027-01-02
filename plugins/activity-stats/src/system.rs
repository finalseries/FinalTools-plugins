//! What is asked of Windows itself.

use std::ffi::c_void;
use std::fs::File;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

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
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_HANDLE};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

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
struct Owned(HANDLE);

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
        // The label, and its number behind it.
        let mut label = [0u64; 16];
        let mut length = 0;
        // SAFETY: each is of the length said and outlives the call; the number in the label points into the same buffer, and
        // is read while that is there.
        let level = unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                Some((&raw mut elevation).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )?;
            GetTokenInformation(
                token.0,
                TokenIntegrityLevel,
                Some(label.as_mut_ptr().cast()),
                size_of_val(&label) as u32,
                &mut length,
            )?;
            let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
            let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1);
            last.map(|last| *GetSidSubAuthority(sid, last))
        };
        Ok(match (elevation.TokenIsElevated, level) {
            (_, None) => Rights::Unknown,
            (0, Some(MEDIUM)) => Rights::Usual,
            _ => Rights::Other,
        })
    };
    of().unwrap_or(Rights::Unknown)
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
        let since = (*data).LogonTime;
        let _ = LsaFreeReturnBuffer(data.cast());
        Some(format!("{:x}-{:x}-{since:x}", id.HighPart, id.LowPart))
    }
}

/// The account's number, as text.
pub fn account() -> windows::core::Result<String> {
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

/// Makes the folder, which this account alone may use, whatever the folder it is in allows. One that is there gets
/// the same, unless it has nothing of this program in it and is another's.
pub fn make_private(folder: &Path, own: &[&str]) -> std::io::Result<()> {
    // Nothing from above; all for the account, for what is in it too.
    let rights = format!("D:P(A;OICI;FA;;;{})", account()?);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let path = HSTRING::from(folder);
    // SAFETY: the descriptor is freed once, after the last call that reads it; all else lives through its call.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(rights),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let mut done = CreateDirectoryW(&path, Some(&attributes));
        if done
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_ALREADY_EXISTS.to_hresult())
        {
            let mut names = std::fs::read_dir(folder)?.flatten().map(|e| e.file_name());
            let mut empty = true;
            let is_ours = names.any(|n| {
                empty = false;
                own.iter().any(|o| n == *o)
            });
            done = if (is_ours || empty) && !has_own_rights(&path) {
                restrict(&path, descriptor)
            } else {
                Ok(())
            };
        }
        LocalFree(Some(HLOCAL(descriptor.0)));
        done?;
    }
    Ok(())
}

/// Whether nobody but this account, Windows and administrators has any right to the folder.
pub fn is_private(folder: &Path) -> bool {
    let Ok(own) = account() else { return false };
    let path = HSTRING::from(folder);
    let (mut list, mut descriptor) = (std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: the list is a part of the descriptor, which is freed once, after both were read. Every entry begins with
    // its header, and one that allows something has the account's number where `SidStart` is.
    unsafe {
        let asked = GetNamedSecurityInfoW(
            &path,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut list),
            None,
            &mut descriptor,
        );
        if asked != ERROR_SUCCESS {
            return false;
        }
        let is_one_of_us = |n: u32| {
            let mut entry: *mut c_void = std::ptr::null_mut();
            if GetAce(list, n, &mut entry).is_err() {
                return false;
            }
            match (*entry.cast::<ACE_HEADER>()).AceType {
                ALLOWED => {
                    let start = &raw mut (*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart;
                    let of = PSID(start.cast());
                    IsWellKnownSid(of, WinLocalSystemSid).as_bool()
                        || IsWellKnownSid(of, WinBuiltinAdministratorsSid).as_bool()
                        || sid_text(of).is_ok_and(|t| t == own)
                }
                DENIED => true,
                _ => false,
            }
        };
        // Without a list everybody may do everything.
        let private = !list.is_null() && (0..(*list).AceCount.into()).all(is_one_of_us);
        LocalFree(Some(HLOCAL(descriptor.0)));
        private
    }
}

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE`.
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;

/// Whether the folder has rights of its own only.
fn has_own_rights(path: &HSTRING) -> bool {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let (mut control, mut revision) = (SECURITY_DESCRIPTOR_CONTROL::default(), 0);
    // SAFETY: the descriptor is freed once, after it was read.
    unsafe {
        let asked = GetNamedSecurityInfoW(
            path,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &mut descriptor,
        );
        if asked != ERROR_SUCCESS {
            return false;
        }
        let read = GetSecurityDescriptorControl(descriptor, &mut control.0, &mut revision);
        LocalFree(Some(HLOCAL(descriptor.0)));
        read.is_ok() && control.contains(SE_DACL_PROTECTED)
    }
}

/// SAFETY: `descriptor` is one with a list of rights, and lives.
unsafe fn restrict(path: &HSTRING, descriptor: PSECURITY_DESCRIPTOR) -> windows::core::Result<()> {
    let (mut list, mut has, mut by_default) = (std::ptr::null_mut(), false.into(), false.into());
    unsafe {
        GetSecurityDescriptorDacl(descriptor, &mut has, &mut list, &mut by_default)?;
        SetNamedSecurityInfoW(
            path,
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
pub fn take_pipe(of: STD_HANDLE) -> Option<File> {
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

/// Whether the computer itself is x64, and not one that only acts as if.
pub fn is_x64() -> bool {
    let (mut of_process, mut of_computer) =
        (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    // SAFETY: both outlive the call.
    let asked =
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut of_process, Some(&mut of_computer)) };
    asked.is_err() || of_computer == IMAGE_FILE_MACHINE_AMD64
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
    /// There is one, and it cannot be told.
    NotTold,
}

/// `name` tells the ones for tests apart. `tells` is whether the one that is there comes forward because of this one.
pub fn claim(name: &str, tells: bool) -> Instance {
    let Ok(sid) = account() else {
        return Instance::First(channel().1);
    };
    // The one that is there may have an administrator's rights, and this one not. So the account may use
    // both from there: all that can be done with them is to have the window come forward.
    let rights = HSTRING::from(format!("D:(A;;GA;;;{sid})S:(ML;;NW;;;ME)"));
    let mutex = HSTRING::from(format!(r"Local\{name}-{sid}"));
    let event = HSTRING::from(format!(r"Local\{name}-{sid}-show"));
    // SAFETY: the handles stay open as long as the process, which is what they are for. The descriptor is freed once,
    // after the calls that read it. The texts outlive the calls.
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let _ = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &rights,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        );
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        // First what the others are told by: whoever finds that there is one can tell it from then on, and it hears that
        // even if it does not listen yet.
        let event = CreateEventW(Some(&attributes), false, false, &event);
        let taken = match CreateMutexW(Some(&attributes), false, &mutex) {
            Ok(_) => GetLastError() == ERROR_ALREADY_EXISTS,
            Err(_) => false,
        };
        let instance = if taken && !tells {
            Instance::Told
        } else if taken {
            // The person has just chosen this one, so it may pass on the right to come forward.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            match event.and_then(|e| SetEvent(e)) {
                Ok(()) => Instance::Told,
                Err(_) => Instance::NotTold,
            }
        } else {
            let (tx, rx) = channel();
            if let Ok(event) = event {
                let event = event.0 as usize;
                std::thread::spawn(move || {
                    while WaitForSingleObject(HANDLE(event as _), INFINITE) == WAIT_OBJECT_0
                        && tx.send(()).is_ok()
                    {}
                });
            }
            Instance::First(rx)
        };
        LocalFree(Some(HLOCAL(descriptor.0)));
        instance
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
    pub link: u32,
    pub gray: u32,
    pub button: u32,
    pub on_button: u32,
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
        link: color(COLOR_HOTLIGHT),
        gray: color(COLOR_GRAYTEXT),
        button: color(COLOR_BTNFACE),
        on_button: color(COLOR_BTNTEXT),
    })
}

/// What Windows tells the window and GPUI does not pass on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// Colours, a contrast theme or the size of text may be other ones.
    Look,
    /// The person signs out or turns the computer off. The program may be ended when this returns.
    SessionEnds,
    /// Another program had that called off.
    SessionStays,
    /// Whether the window is only in the task bar. Said again whenever its size changes.
    Minimized(bool),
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
            WM_ENDSESSION if w.0 == 0 => listener(News::SessionStays),
            WM_SIZE => listener(News::Minimized(w.0 == SIZE_MINIMIZED as usize)),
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
    use crate::disk::tests::Temp;

    #[test]
    fn the_folder_is_this_accounts_alone() {
        let temp = Temp::new();
        let private = temp.0.join("private");
        make_private(&private, &[]).unwrap();
        assert!(is_private(&private));
        std::fs::write(private.join("settings.json"), "x").unwrap();
        assert_eq!(std::fs::read(private.join("settings.json")).unwrap(), b"x");
        make_private(&private, &["settings.json"]).unwrap();

        // Made by something else, with the rights of the folder it is in.
        let other = temp.0.join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("strange"), "").unwrap();
        make_private(&other, &["settings.json"]).unwrap();
        assert!(!has_own_rights(&HSTRING::from(other.as_path())));
        std::fs::write(other.join("settings.json"), "").unwrap();
        make_private(&other, &["settings.json"]).unwrap();
        assert!(is_private(&other));
        std::fs::read(other.join("strange")).unwrap();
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
}

//! What is asked of Windows that is about no window of this process: the screens, the window in front, how it is set, the
//! clipboard.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::Duration;

use windows::core::{Owned, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetLastInputInfo, LASTINPUTINFO,
};
use windows::Win32::UI::Shell::{
    AssocIsDangerous, ITaskbarList2, IVirtualDesktopManager, TaskbarList, VirtualDesktopManager,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::look::{Color, Look, DARK, LIGHT};
use crate::place::Rect;
use crate::region::Region;

/// A window as others know it. It may be gone by now, and then nothing is true of it.
pub fn window(number: isize) -> HWND {
    HWND(number as _)
}

pub fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// When it is now, as [`crate::Order::Show`] counts.
pub fn tick() -> u32 {
    // SAFETY: only asks.
    unsafe { GetTickCount() }
}

/// As `GetTickCount` counts, how long ago that was.
pub fn since(tick: u32) -> Duration {
    let ago = self::tick().wrapping_sub(tick) as i32;
    Duration::from_millis(ago.max(0).unsigned_abs().into())
}

/// Two clicks that are no further from each other are one after another.
pub fn double_click() -> Duration {
    // SAFETY: only asks.
    Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
}

/// When a key or the mouse was used last.
pub fn last_input() -> u32 {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure says how long it is.
    let _ = unsafe { GetLastInputInfo(&mut last) };
    last.dwTime
}

pub fn front() -> isize {
    // SAFETY: only asks.
    unsafe { GetForegroundWindow() }.0 as isize
}

pub fn class(of: isize) -> String {
    let mut name = [0; 128];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetClassNameW(window(of), &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

/// Whether this window only leads to others: the taskbar, what Alt+Tab and Win+Tab show, the start menu. Who sees it has not
/// gone anywhere yet.
pub fn is_passage(of: isize) -> bool {
    const ALL: [&str; 11] = [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "NotifyIconOverflowWindow",
        "TopLevelWindowForOverflowXamlIsland",
        "TaskListThumbnailWnd",
        "XamlExplorerHostIslandWindow",
        "ForegroundStaging",
        "MultitaskingViewFrame",
        "TaskSwitcherWnd",
        "TaskSwitcherOverlayWnd",
        "Windows.UI.Core.CoreWindow",
    ];
    let is = |of: isize| ALL.contains(&class(of).as_str());
    // Of the taskbar it may be a part that has the focus.
    // SAFETY: only asks.
    is(of) || is(unsafe { GetAncestor(window(of), GA_ROOTOWNER) }.0 as isize)
}

/// Whether `other` is this window, or a dialog of it.
pub fn is_part_of(other: isize, of: isize) -> bool {
    if other == of {
        return true;
    }
    // SAFETY: only asks.
    let (root, processes) = unsafe {
        let mut processes = [0; 2];
        GetWindowThreadProcessId(window(other), Some(&mut processes[0]));
        GetWindowThreadProcessId(window(of), Some(&mut processes[1]));
        (GetAncestor(window(other), GA_ROOTOWNER), processes)
    };
    // File Explorer's own dialogs have no owner, such as the one that shows how far it is with copying.
    let own = processes[0] == processes[1] && processes[0] != 0;
    let dialog = ["#32770", "OperationStatusWindow"].contains(&class(other).as_str());
    root == window(of) || (own && dialog)
}

/// Whether one window is above the other.
pub fn is_above(one: isize, other: isize) -> bool {
    let mut at = window(one);
    // SAFETY: only asks. One that goes meanwhile ends it.
    while let Ok(next) = unsafe { GetWindow(at, GW_HWNDNEXT) } {
        if next == window(other) {
            return true;
        }
        at = next;
    }
    false
}

/// Whether the focus can go to this window as it is: it is there, seen, and answers.
pub fn is_ready(of: isize) -> bool {
    let of = window(of);
    let mut cloaked = 0_u32;
    // SAFETY: only asks, and writes to a number that outlives the call.
    unsafe {
        let to = (&raw mut cloaked).cast();
        let _ = DwmGetWindowAttribute(of, DWMWA_CLOAKED, to, size_of::<u32>() as u32);
        IsWindow(Some(of)).as_bool()
            && IsWindowVisible(of).as_bool()
            && !IsIconic(of).as_bool()
            && !IsHungAppWindow(of).as_bool()
            && cloaked == 0
    }
}

/// Only the program in front can do so.
pub fn bring(to: isize) {
    // SAFETY: only asks. Windows may refuse, and then decides itself.
    let _ = unsafe { SetForegroundWindow(window(to)) };
}

/// Whoever is started now may come to the front.
pub fn let_others_come() {
    // SAFETY: only asks.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub all: Rect,
    /// Without the taskbar.
    pub work: Rect,
    pub dpi: u32,
}

pub fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    }
}

fn screen(monitor: HMONITOR) -> Screen {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let (mut dpi, mut same) = (96, 96);
    // SAFETY: the structure says how long it is, and all outlives the calls.
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    Screen {
        all: rect(info.rcMonitor),
        work: rect(info.rcWork),
        dpi,
    }
}

/// The one that has most of this window, or is nearest to it.
pub fn screen_of(of: isize) -> Screen {
    // SAFETY: only asks.
    screen(unsafe { MonitorFromWindow(window(of), MONITOR_DEFAULTTONEAREST) })
}

pub fn screen_at((x, y): (i32, i32)) -> Screen {
    // SAFETY: only asks.
    screen(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

/// Whether there is no such desktop in front as this window is on. Not known is no.
pub fn is_elsewhere(of: isize) -> bool {
    // SAFETY: this thread has an apartment for as long as it runs.
    unsafe {
        let desktops: windows::core::Result<IVirtualDesktopManager> =
            CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER);
        let here = desktops.and_then(|d| d.IsWindowOnCurrentVirtualDesktop(window(of)));
        here.is_ok_and(|here| !here.as_bool())
    }
}

/// As the person has set Windows now.
pub fn look() -> Look {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..HIGHCONTRASTW::default()
    };
    let mut light = 1_u32;
    // SAFETY: the structures say how long they are and outlive the calls.
    unsafe {
        let to = (&raw mut contrast).cast();
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        let _ = SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, Some(to), none);
        if contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
            return contrasted();
        }
        let mut length = size_of::<u32>() as u32;
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            windows::core::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut length),
        );
    }
    if light == 0 {
        DARK
    } else {
        LIGHT
    }
}

/// Whether the person wants to see things move by themselves in windows.
pub fn animates() -> bool {
    let mut is = windows::core::BOOL::from(true);
    // SAFETY: what is written outlives the call, and is as long as it is to be.
    unsafe {
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        let to = Some((&raw mut is).cast());
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, none);
    }
    is.as_bool()
}

/// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getsyscolor> says which goes on which.
fn contrasted() -> Look {
    let of = |index| {
        // SAFETY: only asks.
        let c = unsafe { GetSysColor(index) };
        Color(c as u8, (c >> 8) as u8, (c >> 16) as u8)
    };
    let back = of(COLOR_WINDOW);
    let text = of(COLOR_WINDOWTEXT);
    let (on, on_on) = (of(COLOR_HIGHLIGHT), of(COLOR_HIGHLIGHTTEXT));
    Look {
        back,
        text,
        quiet: text,
        // It can be pressed, so it is not what the system has for what cannot.
        dim: of(COLOR_HOTLIGHT),
        line: text,
        hot: on,
        on_hot: on_on,
        on,
        on_on,
        mark: text,
        dark: u32::from(back.0) + u32::from(back.1) + u32::from(back.2) < 384,
        contrast: true,
    }
}

/// How numbers are written there, by the name of the language and the country; or where the person is, as they have set it.
pub fn region(name: Option<&str>) -> Region {
    let wide = name.map(|n| wide(OsStr::new(n)));
    let of = |what| {
        let mut text = [0; 80];
        // SAFETY: the name ends with a 0 and outlives the call; no more is written than there is room for.
        let length = unsafe { GetLocaleInfoEx(there(wide.as_deref()), what, Some(&mut text)) };
        let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
        String::from_utf16_lossy(&text[..length])
    };
    let decimal = Some(of(LOCALE_SDECIMAL)).filter(|d| !d.is_empty());
    Region::new(
        name,
        decimal.unwrap_or_else(|| ".".into()),
        of(LOCALE_STHOUSAND),
        &of(LOCALE_SGROUPING),
    )
}

fn there(name: Option<&[u16]>) -> PCWSTR {
    // Null for the person's own.
    name.map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()))
}

/// In units of 100 ns since 1601, as a clock on the wall here shows it. None for what is no time.
pub fn time(modified: u64, region: &Region) -> Option<String> {
    let time = FILETIME {
        dwLowDateTime: modified as u32,
        dwHighDateTime: (modified >> 32) as u32,
    };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: only reads and writes what outlives the calls.
    unsafe {
        FileTimeToSystemTime(&time, &mut world).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &world, &mut here).ok()?;
    }
    written(&here, region)
}

/// The same of a time that somebody's clock said, wherever that was: year, month, day, hour, minute and second.
pub fn clock(
    [year, month, day, hour, minute, second]: [u16; 6],
    region: &Region,
) -> Option<String> {
    let clock = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        ..SYSTEMTIME::default()
    };
    written(&clock, region)
}

fn written(here: &SYSTEMTIME, region: &Region) -> Option<String> {
    let name = region.name.as_ref().map(|n| wide(OsStr::new(n)));
    let (mut date, mut clock) = ([0; 80], [0; 80]);
    // SAFETY: only reads and writes what outlives the calls, and the name ends with a 0.
    let lengths = unsafe {
        let there = there(name.as_deref());
        let (day, no) = (Some(std::ptr::from_ref(here)), PCWSTR::null());
        [
            GetDateFormatEx(there, DATE_SHORTDATE, day, no, Some(&mut date), no),
            GetTimeFormatEx(there, TIME_FORMAT_FLAGS(0), day, no, Some(&mut clock)),
        ]
    };
    // Counted from the beginning of 1601: a moment after it is one that was never set.
    if here.wYear < 1602 || lengths.contains(&0) {
        return None;
    }
    let [date, clock] = [(date, lengths[0]), (clock, lengths[1])]
        .map(|(text, length)| String::from_utf16_lossy(&text[..length as usize - 1]));
    Some(format!("{date} {clock}"))
}

/// What Windows warns of before it opens it, by the extension with its dot.
pub fn is_risky(extension: &str) -> bool {
    let extension = wide(OsStr::new(extension));
    // SAFETY: the text ends with a 0 and outlives the call.
    unsafe { AssocIsDangerous(PCWSTR(extension.as_ptr())) }.as_bool()
}

/// A path may contain unpaired surrogates.
pub fn copy(owner: isize, text: &OsStr) -> bool {
    copy_wide(owner, &wide(text))
}

pub fn copy_text(owner: isize, text: &str) -> bool {
    copy_wide(owner, &clipboard_text(text))
}

fn clipboard_text(text: &str) -> Vec<u16> {
    // For ASCII the exact number of UTF-16 units is known before allocating, even for a whole file.
    if text.is_ascii() {
        text.bytes().map(u16::from).chain([0]).collect()
    } else {
        wide(text.as_ref())
    }
}

/// Puts this zero-terminated text on the clipboard. False if another program has it.
fn copy_wide(owner: isize, text: &[u16]) -> bool {
    /// Closes it, whatever becomes of the rest.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: this thread opened it.
            let _ = unsafe { CloseClipboard() };
        }
    }
    let bytes = size_of_val(text);
    // SAFETY: the memory is as long as what is written to it, and is Windows' from when it is on the clipboard on.
    unsafe {
        let mut opened = OpenClipboard(Some(window(owner)));
        for _ in 0..5 {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            opened = OpenClipboard(Some(window(owner)));
        }
        if opened.is_err() {
            return false;
        }
        let _open = Open;
        // First what may fail: until then the clipboard has what it had.
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            return false;
        };
        let memory = Owned::new(memory);
        let to = GlobalLock(*memory);
        if to.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), to.cast(), bytes);
        let _ = GlobalUnlock(*memory);
        if EmptyClipboard().is_err() {
            return false;
        }
        let done = SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))).is_ok();
        if done {
            std::mem::forget(memory);
        }
        done
    }
}

/// Has the taskbar go behind a window that fills the screen, though it has not the focus.
pub fn mark_full(of: isize, full: bool) {
    // SAFETY: this thread has an apartment for as long as it runs.
    unsafe {
        let bar: windows::core::Result<ITaskbarList2> =
            CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER);
        if let Ok(bar) = bar {
            if bar.HrInit().is_ok() {
                let _ = bar.MarkFullscreenWindow(window(of), full);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_text_keeps_every_unit_and_adds_a_terminator() {
        let log = "INFO\tready\r\n".repeat(4096);
        for text in ["", &log, &format!("{log}漢🧾"), "a\0b"] {
            assert_eq!(clipboard_text(text), wide(text.as_ref()));
        }
    }
}

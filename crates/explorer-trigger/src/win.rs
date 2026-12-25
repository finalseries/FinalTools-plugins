//! What is asked of Windows by the thread that hears: keys, events, and what is true of a window. Nothing here waits for
//! another program.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use windows::core::{w, Owned, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Com::CoCancelCall;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification, HPOWERNOTIFY,
};
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::SystemInformation::{GetTickCount, GetWindowsDirectoryW};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::before::{Focus, List, Tick};
use crate::machine::{Source, Standing};

/// A window that holds a list, wherever File Explorer has one: <https://learn.microsoft.com/en-us/windows/win32/shell/developing-with-windows-explorer>
const VIEW: &str = "SHELLDLL_DefView";
/// Where Windows writes what an input method makes of the keys, for a window that does not do so itself, as a list.
const COMPOSITION: &str = "MSCTFIME Composition";
/// What they are among the devices of a desktop.
const MOUSE: u16 = 2;
const KEYBOARD: u16 = 6;
/// Any button of the mouse.
const DOWN: u32 = RI_MOUSE_BUTTON_1_DOWN
    | RI_MOUSE_BUTTON_2_DOWN
    | RI_MOUSE_BUTTON_3_DOWN
    | RI_MOUSE_BUTTON_4_DOWN
    | RI_MOUSE_BUTTON_5_DOWN;
/// For whoever wakes this thread.
const WAKE: u32 = WM_APP;

/// What was heard, in the order it came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Key {
        key: u16,
        down: bool,
        at: Tick,
    },
    /// A button of the mouse went down, while [`Ear::clicks`] is on.
    Click,
    Event {
        event: Event,
        window: isize,
        at: Tick,
    },
    /// The keyboard goes elsewhere: locked, asleep, another user, another screen.
    Away,
    /// It is back, or File Explorer is.
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Foreground,
    Focus,
    Selection,
    /// A click, or the start of something that is dragged.
    Pressed,
    MenuClosed,
    /// Something about a window: shown, gone, in another order, minimised.
    Window,
}

thread_local! {
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
}

fn hear(heard: Heard) {
    HEARD.with(|h| h.borrow_mut().push(heard));
}

/// The number of this thread.
pub fn thread() -> u32 {
    // SAFETY: only asks.
    unsafe { GetCurrentThreadId() }
}

pub fn tick() -> Tick {
    // SAFETY: only asks.
    unsafe { GetTickCount() }
}

/// Gives up the call to another program that thread is waiting in, if it is.
pub fn take_back(thread: u32) {
    // SAFETY: takes a number, and says so when it is no thread's.
    let _ = unsafe { CoCancelCall(thread, 0) };
}

fn window(raw: isize) -> HWND {
    HWND(raw as _)
}

/// The window all that is heard comes to. It is never shown. Not one for messages alone: those are not told when File
/// Explorer is back.
pub struct Ear {
    window: HWND,
    power: Option<HPOWERNOTIFY>,
    foreground: HWINEVENTHOOK,
}

/// Wakes the thread the [`Ear`] is on, from any other.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(self) {
        // SAFETY: posting to a window that is gone fails.
        let _ = unsafe { PostMessageW(Some(window(self.0)), WAKE, WPARAM(0), LPARAM(0)) };
    }
}

impl Ear {
    pub fn new() -> io::Result<Ear> {
        const NAME: PCWSTR = w!("FinalTools.ExplorerTrigger");
        // SAFETY: the class and the window are this process's own, with a procedure that lives as long as it does.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: module.into(),
                lpszClassName: NAME,
                ..WNDCLASSW::default()
            };
            // There already, for the second one in a process.
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                NAME,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module.into()),
                None,
            )?;
            let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            let power =
                RegisterSuspendResumeNotification(HANDLE(window.0), DEVICE_NOTIFY_WINDOW_HANDLE);
            // It is to be on time however busy the computer is, and has next to nothing to do.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            Ok(Ear {
                window,
                power: power.ok(),
                foreground: hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0),
            })
        }
    }

    pub fn waker(&self) -> Waker {
        Waker(self.window.0 as isize)
    }

    /// Has a copy of every key come here from now on, whichever window it is for; or no more.
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawinputdevice>
    pub fn keys(&self, on: bool) -> io::Result<()> {
        self.device(KEYBOARD, on)
    }

    /// The same of the mouse. Only for as long as it matters: every move of it comes along. There is one of these for the whole
    /// process, and one that is another window's is left alone.
    pub fn clicks(&self, on: bool) -> io::Result<()> {
        match hears(MOUSE)? {
            Some(window) if window == self.window => self.device(MOUSE, on),
            Some(_) if on => Err(io::ErrorKind::ResourceBusy.into()),
            None if on => self.device(MOUSE, on),
            _ => Ok(()),
        }
    }

    fn device(&self, usage: u16, on: bool) -> io::Result<()> {
        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: usage,
            dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if on { self.window } else { HWND::default() },
        };
        // SAFETY: the size is the structure's.
        unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32)? };
        Ok(())
    }

    /// Whether they still do.
    pub fn has_keys(&self) -> bool {
        hears(KEYBOARD).is_ok_and(|w| w == Some(self.window))
    }

    /// Waits, at most so long, and gives what was heard until then.
    pub fn listen(&self, most: Option<Duration>) -> Vec<Heard> {
        // Up to the next whole one, or it would be asked again and again until then.
        let most = most.map_or(INFINITE, |m| {
            u32::try_from(m.as_micros().div_ceil(1_000)).unwrap_or(INFINITE - 1)
        });
        // SAFETY: messages of this thread, handed to the procedures of its windows.
        unsafe {
            MsgWaitForMultipleObjectsEx(None, most, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_INPUT {
                    input(message.lParam, message.time);
                }
                DispatchMessageW(&message);
            }
        }
        HEARD.with(RefCell::take)
    }
}

/// Which window of this process has the copies of that, if one has.
fn hears(usage: u16) -> io::Result<Option<HWND>> {
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let mut count = 0;
    // SAFETY: only asks how many there are.
    unsafe { GetRegisteredRawInputDevices(None, &mut count, size) };
    // There may be more by the time they are asked for.
    let mut devices = vec![RAWINPUTDEVICE::default(); count as usize + 8];
    count = devices.len() as u32;
    // SAFETY: no more are written than there is room for.
    let found =
        unsafe { GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut count, size) };
    // An error is all bits set, which is more than there is room for.
    let found = devices.get(..found as usize);
    let mut found = found.ok_or_else(io::Error::last_os_error)?.iter();
    let its = found.find(|d| d.usUsagePage == 1 && d.usUsage == usage);
    Ok(its.map(|d| d.hwndTarget))
}

impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.clicks(false);
        let _ = self.keys(false);
        // SAFETY: all are this one's own, made on this thread, and not used after this.
        unsafe {
            let _ = UnhookWinEvent(self.foreground);
            if let Some(power) = self.power {
                let _ = UnregisterSuspendResumeNotification(power);
            }
            let _ = WTSUnRegisterSessionNotification(self.window);
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Which key it is, if it is one, or that it is a click. What the program in front has it for is not known here, so it is told
/// to nobody but [`crate::core`], which drops it unless a list has the focus.
unsafe fn input(input: LPARAM, at: Tick) {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let head = size_of::<RAWINPUTHEADER>() as u32;
    // SAFETY: the handle is the message's, and no more is written than the size says.
    let read = unsafe {
        let to = (&raw mut raw).cast();
        GetRawInputData(
            HRAWINPUT(input.0 as _),
            RID_INPUT,
            Some(to),
            &mut size,
            head,
        )
    };
    if read == u32::MAX {
        return;
    }
    if raw.header.dwType == RIM_TYPEMOUSE.0 {
        // SAFETY: the type says that it is a mouse's, and all of its buttons are in either form.
        let buttons = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags };
        if u32::from(buttons) & DOWN != 0 {
            hear(Heard::Click);
        }
        return;
    }
    if raw.header.dwType != RIM_TYPEKEYBOARD.0 {
        return;
    }
    // SAFETY: the type says that it is a keyboard's.
    let key = unsafe { raw.data.keyboard };
    // Part of a longer sequence, not a key.
    if key.VKey < 0xFF {
        let down = u32::from(key.Flags) & RI_KEY_BREAK == 0;
        hear(Heard::Key {
            key: key.VKey,
            down,
            at,
        });
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    what: WPARAM,
    more: LPARAM,
) -> LRESULT {
    thread_local! {
        // SAFETY: only makes a name known.
        static TASKBAR: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    }
    match (message, what.0 as u32) {
        (
            WM_WTSSESSION_CHANGE,
            WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT,
        )
        | (WM_POWERBROADCAST, PBT_APMSUSPEND) => hear(Heard::Away),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT)
        | (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => hear(Heard::Back),
        (message, _) if message == TASKBAR.with(|t| *t) => hear(Heard::Back),
        _ => {}
    }
    // SAFETY: as it came.
    unsafe { DefWindowProcW(window, message, what, more) }
}

fn hook(first: u32, last: u32, process: u32) -> HWINEVENTHOOK {
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    // SAFETY: the procedure lives as long as the process, and is called on this thread, while it listens.
    unsafe { SetWinEventHook(first, last, None, Some(event), process, 0, flags) }
}

unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    at: Tick,
) {
    let whole = object == OBJID_WINDOW.0 && child == 0;
    let event = match event {
        EVENT_SYSTEM_FOREGROUND => Event::Foreground,
        EVENT_SYSTEM_MENUEND | EVENT_SYSTEM_MENUPOPUPEND => Event::MenuClosed,
        EVENT_SYSTEM_CAPTURESTART => Event::Pressed,
        EVENT_OBJECT_FOCUS => Event::Focus,
        EVENT_OBJECT_SELECTION..=EVENT_OBJECT_SELECTIONWITHIN => Event::Selection,
        EVENT_SYSTEM_MINIMIZESTART => Event::Window,
        EVENT_OBJECT_DESTROY..=EVENT_OBJECT_REORDER if whole => Event::Window,
        _ => return,
    };
    let window = window.0 as isize;
    hear(Heard::Event { event, window, at });
}

/// Hears what happens in the windows of one process, until it is dropped.
pub struct Hooks {
    pub process: u32,
    hooks: [HWINEVENTHOOK; 3],
}

impl Hooks {
    pub fn new(process: u32) -> Hooks {
        Hooks {
            process,
            hooks: [
                hook(EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_CAPTURESTART, process),
                hook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZESTART,
                    process,
                ),
                hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_SELECTIONWITHIN, process),
            ],
        }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.hooks {
            // SAFETY: this one's own, made on this thread.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

/// What a key finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub window: isize,
    /// The window that has the focus, and what that means.
    pub focused: isize,
    pub focus: Focus,
    /// A menu is open, or something is dragged: whatever has the focus, the keys are for that.
    pub busy: bool,
    /// Only that a window has the mouse is why: no menu is open and no button is down.
    pub captured: bool,
}

/// When somebody last did anything with the keyboard or the mouse.
pub fn last_input() -> Option<Tick> {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the size is the structure's.
    let known = unsafe { GetLastInputInfo(&mut last) }.as_bool();
    known.then_some(last.dwTime)
}

/// Whether any button of the mouse is down.
pub fn is_button_down() -> bool {
    let all = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
    all.into_iter().any(is_down)
}

pub fn foreground() -> isize {
    // SAFETY: only asks.
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn now() -> Now {
    // SAFETY: only asks, and the structure says its size.
    unsafe {
        let window = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(window, None);
        let mut state = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..GUITHREADINFO::default()
        };
        // Thread 0 would be whichever is in front by now.
        if thread != 0 {
            let _ = GetGUIThreadInfo(thread, &mut state);
        }
        let menu = GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE | GUI_INMOVESIZE;
        let pressed = [VK_LBUTTON, VK_RBUTTON].into_iter().any(is_down);
        let captured = !state.hwndCapture.is_invalid();
        let other = state.flags.0 & menu.0 != 0 || pressed;
        Now {
            window: window.0 as isize,
            // None if it is not known, which is in no list.
            focused: state.hwndFocus.0 as isize,
            focus: focus(state.hwndFocus.0 as isize),
            busy: other || captured,
            captured: captured && !other,
        }
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

pub fn is_key_down(key: u16) -> bool {
    is_down(VIRTUAL_KEY(key))
}

/// Ctrl, Shift, Alt, Windows: which of them are down, also when only Windows holds them down (sticky keys).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    /// The right Alt of a keyboard that writes letters with it, which comes with a Ctrl nobody pressed.
    pub right_alt: bool,
}

pub fn held() -> Held {
    Held {
        ctrl: is_down(VK_CONTROL),
        shift: is_down(VK_SHIFT),
        alt: is_down(VK_MENU),
        win: is_down(VK_LWIN) || is_down(VK_RWIN),
        right_alt: is_down(VK_RMENU),
    }
}

/// Whether this key writes something, with the layout of the thread `window` is on.
pub fn writes(key: u16, window: isize) -> bool {
    // SAFETY: only asks.
    let written = unsafe {
        let thread = GetWindowThreadProcessId(self::window(window), None);
        MapVirtualKeyExW(
            key.into(),
            MAPVK_VK_TO_CHAR,
            Some(GetKeyboardLayout(thread)),
        )
    };
    // The highest bit is for an accent that waits for its letter.
    key == VK_PACKET.0 || written & 0x7FFF_FFFF >= 0x20
}

fn class(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

/// Whether `window` shows what an input method makes of the keys.
pub fn is_composition(window: isize) -> bool {
    class(self::window(window)) == COMPOSITION
}

pub fn is_visible(window: isize) -> bool {
    // SAFETY: only asks.
    unsafe { IsWindowVisible(self::window(window)).as_bool() }
}

/// What it means for `window` to have the focus.
pub fn focus(window: isize) -> Focus {
    let mut at = self::window(window);
    let field = class(at) == "Edit";
    while !at.is_invalid() {
        if class(at) == VIEW {
            if field {
                return Focus::Field;
            }
            let list = List {
                window: root(at).0 as isize,
                view: at.0 as isize,
            };
            return Focus::List(list);
        }
        // SAFETY: only asks.
        at = unsafe { GetAncestor(at, GA_PARENT) };
    }
    Focus::Elsewhere
}

fn root(window: HWND) -> HWND {
    // SAFETY: only asks.
    unsafe { GetAncestor(window, GA_ROOT) }
}

pub fn process(window: isize) -> u32 {
    let mut process = 0;
    // SAFETY: writes the one number.
    unsafe { GetWindowThreadProcessId(self::window(window), Some(&mut process)) };
    process
}

/// The process of `window`, if it is a window of File Explorer or the desktop with no more rights than this process has.
/// No for a dialog, though File Explorer's may have lists in them.
pub fn explorer(window: isize) -> Option<u32> {
    let kind = class(self::window(window));
    let lists = ["CabinetWClass", "ExploreWClass", "Progman", "WorkerW"];
    if !lists.contains(&kind.as_str()) {
        return None;
    }
    let process = process(window);
    // SAFETY: the handle is closed by its owner, and the buffer's length goes along.
    let path = unsafe {
        let open = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let open = Owned::new(open);
        if is_elevated(*open)? && !is_elevated(GetCurrentProcess())? {
            return None;
        }
        let mut path = [0; 1_024];
        let mut length = path.len() as u32;
        let to = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(*open, PROCESS_NAME_WIN32, to, &mut length).ok()?;
        String::from_utf16_lossy(&path[..length as usize])
    };
    let mut windows = [0; 260];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowsDirectoryW(Some(&mut windows)) } as usize;
    let own = String::from_utf16_lossy(windows.get(..length)?) + r"\explorer.exe";
    path.eq_ignore_ascii_case(&own).then_some(process)
}

/// None when that cannot be told.
unsafe fn is_elevated(process: HANDLE) -> Option<bool> {
    // SAFETY: as the caller has it open; the token is closed by its owner, and the structure has the size that is said.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let to = (&raw mut elevation).cast();
        GetTokenInformation(*token, TokenElevation, Some(to), size, &mut 0).ok()?;
        Some(elevation.TokenIsElevated != 0)
    }
}

/// The child of `window` that `view` is in: with tabs, that is the tab.
pub fn tab_of(window: isize, view: isize) -> isize {
    let mut at = self::window(view);
    loop {
        // SAFETY: only asks.
        let parent = unsafe { GetAncestor(at, GA_PARENT) };
        if parent.is_invalid() || parent == self::window(window) {
            return at.0 as isize;
        }
        at = parent;
    }
}

/// The one of the tabs of `window` that is seen. All of them say that they are visible; the one in front of the others is.
pub fn front_tab(window: isize, tab: isize) -> Option<isize> {
    let kind = class(self::window(tab));
    if kind == VIEW {
        // The desktop has no tabs.
        return Some(tab);
    }
    let name = if kind.is_empty() {
        "ShellTabWindowClass"
    } else {
        &kind
    };
    // SAFETY: only asks. The first it finds is the one in front of the others.
    let found =
        unsafe { FindWindowExW(Some(self::window(window)), None, &HSTRING::from(name), None) };
    found.ok().map(|tab| tab.0 as isize)
}

pub fn standing(source: Source) -> Standing {
    let (top, tab) = (window(source.window), window(source.tab));
    // SAFETY: only asks.
    unsafe {
        if !IsWindow(Some(top)).as_bool() || !IsWindow(Some(tab)).as_bool() || root(tab) != top {
            Standing::Closed
        } else if IsIconic(top).as_bool() {
            Standing::Minimised
        } else {
            Standing::There
        }
    }
}

/// Whether this window has a page in it that is not made of windows, as File Explorer's own pages are.
pub fn is_page(window: isize) -> bool {
    class(self::window(window)) == "InputSiteWindowClass"
}

/// Whether this window is the desktop's.
pub fn is_desktop(window: isize) -> bool {
    ["Progman", "WorkerW"].contains(&class(self::window(window)).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_of_another_window_is_left_alone() {
        let (one, other) = (Ear::new().unwrap(), Ear::new().unwrap());
        one.clicks(true).unwrap();
        assert!(other.clicks(true).is_err());
        other.clicks(false).unwrap();
        drop(other);
        assert_eq!(hears(MOUSE).unwrap(), Some(one.window));
        one.clicks(false).unwrap();
        one.clicks(false).unwrap();
        assert_eq!(hears(MOUSE).unwrap(), None);
    }
}

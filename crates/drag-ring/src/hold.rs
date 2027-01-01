//! The hotkey: heard by the ring's window, held until it is let go, and given back to programs that fill the screen, and to
//! those the person named.

use std::cell::Cell;

use windows::core::{Result, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, MOD_WIN, VIRTUAL_KEY,
    VK_CONTROL, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::taps::Taps;
use crate::{win, Keys};

/// Its number, of this window.
const NUMBER: i32 = 1;
/// Another program is in front.
pub const FRONT: u32 = WM_APP + 2;
/// The timer that looks whether the program in front fills the screen by now, or not any more: a game is in front before it
/// does, and a film may at any time. Windows may put it off a little, to do it with something else.
pub const LOOKS: usize = 2;
const EACH: u32 = 1_000;
const LATER: u32 = 500;

pub struct Hold {
    window: HWND,
    pub keys: Keys,
    in_full: bool,
    not_in: Vec<String>,
    pub taps: Taps,
    /// Windows tells of them now.
    is_on: bool,
    hears: HWINEVENTHOOK,
}

thread_local! {
    /// The window that is told of what is in front.
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    /// The key no program is to hear of while it is held, and whether Esc was pressed meanwhile.
    static KEY: Cell<u16> = const { Cell::new(0) };
    static ESC: Cell<bool> = const { Cell::new(false) };
}

impl Hold {
    /// None if another program has the keys.
    pub fn new(window: HWND, keys: Keys, in_full: bool, not_in: Vec<String>) -> Option<Hold> {
        register(window, keys).ok()?;
        WINDOW.set(window.0 as isize);
        // SAFETY: called on this thread, for as long as this is there.
        let hears = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(front),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        let mut hold = Hold {
            window,
            keys,
            in_full,
            not_in,
            taps: Taps::default(),
            is_on: true,
            hears,
        };
        if !in_full {
            // SAFETY: the window is this thread's.
            unsafe { SetCoalescableTimer(Some(window), LOOKS, EACH, None, LATER) };
        }
        hold.look();
        Some(hold)
    }

    /// Gives the keys back where the whole screen is used, or a program they are not for, and takes them again after. Whether
    /// they are for the ring now.
    pub fn look(&mut self) -> bool {
        let is_theirs = !self.in_full && is_full() || self.is_named();
        if is_theirs && self.is_on {
            unregister(self.window, self.keys);
            self.is_on = false;
        } else if !is_theirs && !self.is_on {
            self.taps = Taps::default();
            self.is_on = register(self.window, self.keys).is_ok();
        }
        self.is_on
    }

    /// Whether the keyboard is heard for it now.
    pub fn hears_keys(&self) -> bool {
        self.is_on && self.keys == Keys::CtrlTwice
    }

    fn is_named(&self) -> bool {
        !self.not_in.is_empty() && in_front().is_some_and(|name| self.not_in.contains(&name))
    }
}

impl Keys {
    /// The one that is down for as long as it is held.
    pub(crate) fn key(self) -> u16 {
        match self {
            Keys::Together { key, .. } => key,
            Keys::CtrlTwice => VK_CONTROL.0,
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: all of it is this thread's.
        unsafe {
            let _ = UnhookWinEvent(self.hears);
            let _ = KillTimer(Some(self.window), LOOKS);
        }
        if self.is_on {
            unregister(self.window, self.keys);
        }
    }
}

fn register(window: HWND, keys: Keys) -> Result<()> {
    match keys {
        Keys::Together { mods, key } => {
            let mods = HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT;
            // SAFETY: the window is this thread's.
            unsafe { RegisterHotKey(Some(window), NUMBER, mods, key.into()) }
        }
        Keys::CtrlTwice => match win::hears_keys(window, true) {
            true => Ok(()),
            false => Err(windows::core::Error::empty()),
        },
    }
}

fn unregister(window: HWND, keys: Keys) {
    match keys {
        Keys::Together { .. } => {
            // SAFETY: the window is this thread's, and so is the hotkey.
            let _ = unsafe { UnregisterHotKey(Some(window), NUMBER) };
        }
        // Files that left the ring may need the keyboard still: `win::hears` asks what does.
        Keys::CtrlTwice => {}
    }
}

/// The name of the file of the program in front, in small letters.
fn in_front() -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: only asks, writes what is given here, and what is opened is closed.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let to = PWSTR(path.as_mut_ptr());
        let said = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, to, &mut length);
        let _ = CloseHandle(process);
        said.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Some(path.rsplit('\\').next()?.to_lowercase())
}

unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    // It may be told in the middle of something.
    let window = HWND(WINDOW.get() as _);
    // SAFETY: a number of no window does nothing.
    let _ = unsafe { PostMessageW(Some(window), FRONT, WPARAM(0), LPARAM(0)) };
}

/// Whether the program in front has the whole screen: a game, or a film. One that is as large as it goes has a title still.
fn is_full() -> bool {
    // SAFETY: only asks, and writes what is given here.
    unsafe {
        let window = GetForegroundWindow();
        let mut name = [0; 32];
        let length = GetClassNameW(window, &mut name).max(0) as usize;
        let name = String::from_utf16_lossy(&name[..length]);
        if window.is_invalid() || ["Progman", "WorkerW"].contains(&name.as_str()) {
            return false;
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let mut all = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let known = GetWindowRect(window, &mut all).is_ok()
            && GetMonitorInfoW(monitor, &mut info).as_bool();
        known && style & WS_CAPTION.0 != WS_CAPTION.0 && covers(all, info.rcMonitor)
    }
}

fn covers(all: RECT, screen: RECT) -> bool {
    all.left <= screen.left
        && all.top <= screen.top
        && all.right >= screen.right
        && all.bottom >= screen.bottom
}

/// From when the ring opens until it does not need the key any more.
pub struct Quiet(Option<HHOOK>);

/// No program hears of the key while this is there.
pub fn quiet(keys: Keys) -> Quiet {
    // Ctrl goes on to the program in front, which has it down already.
    let (mods, repeats) = match keys {
        Keys::Together { mods, key } => (mods, key),
        Keys::CtrlTwice => (0, 0),
    };
    if mods & (MOD_ALT.0 | MOD_WIN.0) != 0 {
        // Without another key between, the program below would open its menu when Alt is let go, and Windows its own.
        press_nothing();
    }
    KEY.set(repeats);
    ESC.set(false);
    // SAFETY: called on this thread, which takes messages, for as long as this is there.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), None, 0) };
    // Without it there may be a letter too many below, and no more.
    Quiet(hook.ok())
}

impl Quiet {
    /// Whether Esc went down since.
    pub fn is_escaped(&self) -> bool {
        ESC.get()
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        if let Some(hook) = self.0.take() {
            // SAFETY: it is this thread's.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
        KEY.set(0);
    }
}

/// All that goes down is passed on, but for the key that is held, which repeats, and Esc. What goes up is, always.
unsafe extern "system" fn key(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: Windows gives this with it.
        let pressed = unsafe { (*(about.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let is_esc = pressed == u32::from(VK_ESCAPE.0);
        if is_esc {
            ESC.set(true);
        }
        if is_esc || pressed == u32::from(KEY.get()) {
            return LRESULT(1);
        }
    }
    // SAFETY: as Windows gave it.
    unsafe { CallNextHookEx(None, code, what, about) }
}

/// A key that no keyboard has and no program knows.
fn press_nothing() {
    const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    let one = |how: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: NOTHING,
                dwFlags: how,
                ..KEYBDINPUT::default()
            },
        },
    };
    // SAFETY: the list is there for the call.
    unsafe {
        SendInput(
            &[one(KEYBD_EVENT_FLAGS(0)), one(KEYEVENTF_KEYUP)],
            size_of::<INPUT>() as i32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_all_of_the_screen_is_all_of_it() {
        let of = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = of(1920, 0, 3840, 1080);
        assert!(covers(screen, screen));
        assert!(covers(of(1912, -8, 3848, 1088), screen));
        assert!(!covers(of(1920, 0, 3840, 1040), screen));
        assert!(!covers(of(0, 0, 1920, 1080), screen));
    }

    #[test]
    fn the_program_in_front_has_a_name() {
        // There is none where nobody is signed in.
        if let Some(name) = in_front() {
            assert!(name.ends_with(".exe") && !name.contains('\\'), "{name}");
            assert_eq!(name, name.to_lowercase());
        }
    }

    #[test]
    fn the_key_and_esc_go_down_for_nobody_else() {
        KEY.set(0x51);
        ESC.set(false);
        let hears = |code: u32, what: u32| {
            let about = KBDLLHOOKSTRUCT {
                vkCode: code,
                ..KBDLLHOOKSTRUCT::default()
            };
            let about = LPARAM(std::ptr::from_ref(&about) as isize);
            // SAFETY: as Windows calls it.
            unsafe { key(HC_ACTION as i32, WPARAM(what as usize), about) }.0 != 0
        };
        assert!(hears(0x51, WM_KEYDOWN) && hears(0x51, WM_SYSKEYDOWN));
        assert!(!hears(0x51, WM_KEYUP) && !hears(0x52, WM_KEYDOWN) && !ESC.get());
        assert!(hears(0x1B, WM_KEYDOWN) && ESC.get());
        KEY.set(0);
    }
}

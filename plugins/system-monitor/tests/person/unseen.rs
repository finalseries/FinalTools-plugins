//! The process without a window, from outside: what the taskbar would say to it, whether it is there, and the keys it has.

use std::time::Duration;

use ft_plugin_run::host::Action;
use ft_plugin_run::Run;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{
    hurry, pause, process_of, unseen_window, until, window_process, windows, Person, LONG,
};

/// What the taskbar says to the window that is never seen (src/resident/tray.rs).
const ICON: u32 = WM_APP + 1;

/// The combination the tests choose, all of the three with F11: nobody has that.
pub const RARE: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0);
pub const RARE_NAME: &str = "Ctrl+Alt+Shift+F11";

/// Answers the next choice of the person's as FinalTools does, and says which it was.
pub fn answers(run: &mut Run) -> bool {
    let is_choice = |a: &Action| matches!(a, Action::Stay { .. });
    let Action::Stay { on } = run.wait(LONG, is_choice) else {
        unreachable!()
    };
    run.tell(|h| h.stays(on));
    on
}

pub fn posts(resident: u32, message: u32, w: usize, l: u32) {
    let window = Some(unseen_window(resident));
    // SAFETY: a message without pointers.
    unsafe { PostMessageW(window, message, WPARAM(w), LPARAM(l as isize)).unwrap() };
}

pub fn presses_icon(resident: u32) {
    posts(resident, ICON, 0, NIN_SELECT);
}

/// Opens the menu of the icon, and chooses that many below the first.
pub fn chooses(resident: u32, below: usize) {
    posts(resident, ICON, 0, WM_CONTEXTMENU);
    let menu = until("the menu", LONG, || {
        let mut last = None;
        loop {
            // SAFETY: the text is written here, and the number outlives the call.
            let next = unsafe { FindWindowExW(None, last, w!("#32768"), None) }.ok()?;
            if process_of(next) == resident {
                return Some(next);
            }
            last = Some(next);
        }
    });
    for _ in 0..=below {
        key_to(menu, VK_DOWN);
    }
    key_to(menu, VK_RETURN);
    until("the menu to close", LONG, || {
        // SAFETY: a call by value.
        (!unsafe { IsWindow(Some(menu)) }.as_bool()).then_some(())
    });
}

pub fn key_to(window: HWND, key: VIRTUAL_KEY) {
    // SAFETY: messages without pointers.
    unsafe {
        let _ = PostMessageW(Some(window), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(1));
        let up = 0xc000_0001_u32 as i32 as isize;
        let _ = PostMessageW(Some(window), WM_KEYUP, WPARAM(key.0.into()), LPARAM(up));
    }
    pause(60);
}

pub fn is_there(process: u32) -> bool {
    // SAFETY: the handle is closed once.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else {
            return false;
        };
        let is = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(handle);
        is
    }
}

pub fn kills(process: u32) {
    // SAFETY: a process this test has started; the handle is closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, process).unwrap();
        TerminateProcess(handle, 9).unwrap();
        let _ = CloseHandle(handle);
    }
}

pub fn is_gone_in(process: u32, limit: Duration) {
    hurry(process);
    until("the end of it", limit, || {
        (!is_there(process)).then_some(())
    });
}

/// It has no window, and is there all the same.
pub fn is_in_the_background(resident: u32) {
    until("the window to go", LONG, || {
        window_process(resident).is_none().then_some(())
    });
    assert!(is_there(resident) && windows(resident).is_empty());
}

/// Whether another program can have the combination.
pub fn is_free() -> bool {
    // SAFETY: calls by value, of this thread's.
    unsafe {
        let done = RegisterHotKey(None, 7, RARE | MOD_NOREPEAT, VK_F11.0.into()).is_ok();
        if done {
            UnregisterHotKey(None, 7).unwrap();
        }
        done
    }
}

pub fn is_free_in_two_seconds() {
    until("the keys", Duration::from_secs(2), || {
        is_free().then_some(())
    });
}

/// Chooses the combination from the list.
pub fn chooses_rare(person: &Person) {
    person.presses("Ctrl");
    person.presses("Alt");
    person.presses("Shift");
    person.presses("F11");
}

/// FinalTools ends it.
pub fn quits(run: &mut Run, resident: u32) {
    run.tell_last(|h| h.quit(), Duration::from_secs(5));
    is_gone_in(resident, Duration::from_secs(2));
}

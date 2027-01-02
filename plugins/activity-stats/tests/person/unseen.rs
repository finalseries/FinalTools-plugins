//! The process without a window, from outside: what the taskbar would say to it, and whether it is there.

use std::time::Duration;

use activity_stats::resident::ICON;
use ft_plugin_run::host::Action;
use ft_plugin_run::Run;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{hurry, pause, process_of, unseen_window, until, window_process, windows, LONG};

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
            // SAFETY: a call by value.
            if process_of(next) == resident && unsafe { IsWindowVisible(next) }.as_bool() {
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

/// That it cannot be asked is not that it has ended.
pub fn is_there(process: u32) -> bool {
    // SAFETY: the handle is closed once.
    unsafe {
        let handle = match OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
            // There is none of that number.
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return false,
            handle => handle.unwrap(),
        };
        let is = WaitForSingleObject(handle, 0);
        let _ = CloseHandle(handle);
        assert!([WAIT_TIMEOUT, WAIT_OBJECT_0].contains(&is), "{is:?}");
        is == WAIT_TIMEOUT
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

/// FinalTools ends it.
pub fn quits(run: &mut Run, resident: u32) {
    run.tell_last(|h| h.quit(), Duration::from_secs(5));
    is_gone_in(resident, Duration::from_secs(2));
}

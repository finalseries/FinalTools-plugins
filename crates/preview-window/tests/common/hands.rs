//! Keys and the mouse as a person has them, and a window of another program to use them on.
#![allow(dead_code)]

use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::*;

/// A key came from a keyboard, not from here.
static SOMEBODY: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn look(code: i32, what: WPARAM, key: LPARAM) -> LRESULT {
    // SAFETY: Windows hands over such a structure with every key.
    let flags = unsafe { (*(key.0 as *const KBDLLHOOKSTRUCT)).flags };
    if code >= 0 && !flags.contains(LLKHF_INJECTED) {
        SOMEBODY.store(true, Ordering::Relaxed);
    }
    // SAFETY: as it came.
    unsafe { CallNextHookEx(None, code, what, key) }
}

pub fn look_out() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            // SAFETY: called on this thread, which has messages for as long as the tests run.
            unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(look), None, 0).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {}
            }
        });
    });
}

/// Ends the test rather than writing into a window that is not one of its own.
fn guard() {
    assert!(
        !SOMEBODY.load(Ordering::Relaxed),
        "somebody uses the keyboard"
    );
    let front = front();
    let mut name = [0; 64];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetClassNameW(front, &mut name) };
    let class = String::from_utf16_lossy(&name[..length as usize]);
    let ours = ["PreviewTestOther", "FinalTools.Preview"].contains(&class.as_str());
    assert!(ours, "another window is in front: {class}");
}

fn send(key: VIRTUAL_KEY, up: bool) {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let ki = KEYBDINPUT {
        wVk: key,
        dwFlags: flags,
        ..KEYBDINPUT::default()
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    };
    // SAFETY: the size is the structure's.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

pub fn down(key: VIRTUAL_KEY) {
    guard();
    send(key, false);
}

/// Whatever is in front by now: a key does not stay down.
pub fn up(key: VIRTUAL_KEY) {
    send(key, true);
}

/// Ends what Alt+Tab shows, which is Windows' own window.
pub fn escape() {
    send(VK_ESCAPE, false);
    send(VK_ESCAPE, true);
}

/// In this order down, and up the other way round.
pub fn keys(keys: &[VIRTUAL_KEY]) {
    guard();
    for key in keys {
        send(*key, false);
    }
    for key in keys.iter().rev() {
        send(*key, true);
    }
}

/// For so long, as a keyboard repeats it.
pub fn hold(key: VIRTUAL_KEY, limit: Duration) {
    /// Whatever becomes of the test, it does not stay down.
    struct Down(VIRTUAL_KEY);
    impl Drop for Down {
        fn drop(&mut self) {
            up(self.0);
        }
    }
    let by = Instant::now() + limit;
    down(key);
    let _down = Down(key);
    nap(300);
    while Instant::now() < by {
        // Another window may have come to the front since.
        down(key);
        nap(33);
    }
}

/// Clicks there, and puts the pointer back where it was.
pub fn click(x: i32, y: i32) {
    let mut before = POINT::default();
    // SAFETY: only asks and moves the pointer; the sizes are the structures'.
    unsafe {
        GetCursorPos(&mut before).unwrap();
        SetCursorPos(x, y).unwrap();
        nap(30);
        for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            let mut input = INPUT {
                r#type: INPUT_MOUSE,
                ..INPUT::default()
            };
            input.Anonymous.mi.dwFlags = flags;
            SendInput(&[input], size_of::<INPUT>() as i32);
            nap(20);
        }
        let _ = SetCursorPos(before.x, before.y);
    }
}

/// From one place to the other in steps, for so long, and puts the pointer back where it was.
pub fn drag(from: (i32, i32), to: (i32, i32), limit: Duration) {
    const STEPS: i32 = 20;
    let button = |flags| {
        let mut input = INPUT {
            r#type: INPUT_MOUSE,
            ..INPUT::default()
        };
        input.Anonymous.mi.dwFlags = flags;
        // SAFETY: the size is the structure's.
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    };
    let mut before = POINT::default();
    // SAFETY: only asks and moves the pointer.
    unsafe {
        GetCursorPos(&mut before).unwrap();
        SetCursorPos(from.0, from.1).unwrap();
        nap(50);
        button(MOUSEEVENTF_LEFTDOWN);
        nap(50);
        for n in 1..=STEPS {
            let part = |a, b| a + (b - a) * n / STEPS;
            let _ = SetCursorPos(part(from.0, to.0), part(from.1, to.1));
            std::thread::sleep(limit / STEPS as u32);
        }
        button(MOUSEEVENTF_LEFTUP);
        nap(200);
        let _ = SetCursorPos(before.x, before.y);
    }
}

pub fn click_in(window: HWND, x: i32, y: i32) {
    let at = rect(window);
    let (x, y) = (at.left + x, at.top + y);
    // SAFETY: only asks.
    let hit = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(hit, window, "something is on top of it");
    click(x, y);
}

pub fn middle(window: HWND) -> (i32, i32) {
    let at = rect(window);
    ((at.left + at.right) / 2, (at.top + at.bottom) / 2)
}

/// Windows lets only the program the last input was for do this, and one that sent input itself counts as that.
pub fn to_front(window: HWND) {
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        ..INPUT::default()
    };
    // SAFETY: a mouse that neither moves nor clicks; the window is one a test opened.
    unsafe {
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(window);
    }
    until("it is in front", ms(2_000), || front() == window);
    nap(100);
}

/// Whether one window is above the other.
pub fn above(one: HWND, other: HWND) -> bool {
    let mut at = one;
    // SAFETY: only asks.
    while let Ok(next) = unsafe { GetWindow(at, GW_HWNDNEXT) } {
        if next == other {
            return true;
        }
        at = next;
    }
    false
}

/// What has the focus in the window in front.
pub fn focused() -> HWND {
    let mut state = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure says its size.
    let _ = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(front(), None), &mut state) };
    state.hwndFocus
}

/// A window of another process.
pub struct Other {
    process: Child,
    pub window: HWND,
}

pub fn find(title: &str) -> Option<HWND> {
    let name = HSTRING::from(title);
    // SAFETY: only asks, with a name that outlives the call.
    unsafe { FindWindowW(w!("PreviewTestOther"), &name) }.ok()
}

impl Other {
    pub fn new(name: &str, at: (i32, i32, i32, i32)) -> Other {
        look_out();
        let title = format!("{name} {}", std::process::id());
        let process = Command::new(WORKER)
            .args(["--other", &title])
            .spawn()
            .unwrap();
        until("another window", ms(5_000), || find(&title).is_some());
        let window = find(&title).unwrap();
        // SAFETY: the window is the test's.
        unsafe {
            SetWindowPos(window, None, at.0, at.1, at.2, at.3, SWP_NOZORDER).unwrap();
        }
        Other { process, window }
    }

    /// What was typed into it.
    pub fn text(&self) -> String {
        // SAFETY: only asks.
        let field =
            unsafe { FindWindowExW(Some(self.window), None, w!("Edit"), PCWSTR::null()) }.unwrap();
        let mut text = [0_u16; 2_048];
        let (w, l) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
        // SAFETY: no more is written than there is room for.
        let length = unsafe { SendMessageW(field, WM_GETTEXT, Some(w), Some(l)) };
        String::from_utf16_lossy(&text[..length.0 as usize])
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

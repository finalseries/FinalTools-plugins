use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A key came from a keyboard, not from here.
pub(super) static SOMEBODY: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn look(code: i32, what: WPARAM, key: LPARAM) -> LRESULT {
    // SAFETY: only HC_ACTION supplies a key. Forward other codes without reading the pointer.
    if code == HC_ACTION as i32
        && !unsafe { (*(key.0 as *const KBDLLHOOKSTRUCT)).flags }.contains(LLKHF_INJECTED)
    {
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

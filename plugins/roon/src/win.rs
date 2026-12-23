//! What is asked of Windows itself: hotkeys, a file that only this Windows account can read, and a sound.

use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL, LPARAM, WPARAM};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MB_ICONWARNING, MSG, PM_NOREMOVE, WM_HOTKEY,
    WM_QUIT, WM_USER,
};

use crate::keys::{Combo, Press};

/// The thread that hears hotkeys. They are given back when this is dropped.
pub struct Listener {
    thread: u32,
    work: Option<JoinHandle<()>>,
}

/// Hears these and tells `on`, on a thread of its own; and those that Windows did not give, which another program has.
pub fn listen(
    combos: Vec<(Press, Combo)>,
    on: impl Fn(Press) + Send + 'static,
) -> (Listener, Vec<Press>) {
    let (say, told) = channel();
    let work = std::thread::spawn(move || {
        let mut message = MSG::default();
        // SAFETY: `message` outlives each call that writes to it. A hotkey without a window belongs to the thread that
        // registers it, which is this one from the first call to the last.
        unsafe {
            // From here on the thread has a queue, so that a message sent to it arrives.
            let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
            let mut taken = Vec::new();
            for (id, (press, combo)) in (0..).zip(&combos) {
                let mods = HOT_KEY_MODIFIERS(combo.mods) | MOD_NOREPEAT;
                if RegisterHotKey(None, id, mods, combo.key.into()).is_err() {
                    taken.push(*press);
                }
            }
            let _ = say.send((GetCurrentThreadId(), taken));
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let which = combos.get(message.wParam.0);
                if let (WM_HOTKEY, Some((press, _))) = (message.message, which) {
                    on(*press);
                }
            }
            for (id, _) in (0..).zip(&combos) {
                let _ = UnregisterHotKey(None, id);
            }
        }
    });
    let (thread, taken) = told.recv().unwrap_or_default();
    let work = Some(work);
    (Listener { thread, work }, taken)
}

impl Drop for Listener {
    fn drop(&mut self) {
        let Some(work) = self.work.take() else { return };
        // SAFETY: no pointers. The thread's number is still its own, since its handle is held.
        let told = || unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        // Its queue may be full for a moment.
        while !work.is_finished() && told().is_err() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = work.join();
    }
}

/// Encrypts for this Windows account.
pub fn seal(open: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the two pointers are to blobs that live as long as the call.
    crypt(open, |from, to| unsafe {
        CryptProtectData(
            from,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            to,
        )
    })
}

/// The reverse of [`seal`]; none when it is not from there.
pub fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: as above.
    crypt(sealed, |from, to| unsafe {
        CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
    })
}

fn crypt(
    from: &[u8],
    call: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB {
        cbData: from.len().try_into().ok()?,
        // Only read.
        pbData: from.as_ptr().cast_mut(),
    };
    let mut to = CRYPT_INTEGER_BLOB::default();
    call(&from, &mut to).ok()?;
    if to.pbData.is_null() {
        return None;
    }
    // SAFETY: on success `to` is a block of that length, allocated for the caller, who frees it once with `LocalFree`.
    unsafe {
        let made = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(made)
    }
}

/// Windows' sound for a warning.
pub fn beep() {
    // SAFETY: no pointers.
    let _ = unsafe { MessageBeep(MB_ICONWARNING) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hotkey_is_heard_and_given_back() {
        // No keyboard has it.
        let combo = Combo::read("Ctrl+Alt+Shift+Win+F23").unwrap();
        let (tx, heard) = channel();
        let hear = move |press| tx.send(press).unwrap();
        let (first, taken) = listen(vec![(Press::Next, combo)], hear);
        assert_eq!(taken, []);
        let (second, taken) = listen(vec![(Press::Play, combo)], |_| panic!());
        assert_eq!(taken, [Press::Play]);
        drop(second);
        // SAFETY: no pointers.
        unsafe { PostThreadMessageW(first.thread, WM_HOTKEY, WPARAM(0), LPARAM(0)) }.unwrap();
        let soon = Duration::from_secs(10);
        assert_eq!(heard.recv_timeout(soon), Ok(Press::Next));
        drop(first);
        assert_eq!(listen(vec![(Press::Play, combo)], |_| ()).1, []);
    }

    #[test]
    fn a_full_queue_does_not_keep_the_hotkey() {
        let combo = Combo::read("Ctrl+Alt+Shift+Win+F22").unwrap();
        let (go, gate) = channel::<()>();
        let (busy, is_busy) = channel();
        let wait = move |_| {
            let _ = (busy.send(()), gate.recv());
        };
        let (listener, taken) = listen(vec![(Press::Next, combo)], wait);
        assert_eq!(taken, []);
        let post = |what| {
            // SAFETY: no pointers.
            unsafe { PostThreadMessageW(listener.thread, what, WPARAM(0), LPARAM(0)) }
        };
        post(WM_HOTKEY).unwrap();
        is_busy.recv().unwrap();
        while post(WM_USER).is_ok() {}
        let free = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(go);
        });
        drop(listener);
        assert_eq!(listen(vec![(Press::Play, combo)], |_| ()).1, []);
        free.join().unwrap();
    }

    #[test]
    fn what_is_sealed_opens_again() {
        let sealed = seal(b"token").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"token"));
        assert_eq!(unseal(&sealed).unwrap(), b"token");
        assert_eq!(unseal(b"something else"), None);
        assert_eq!(unseal(&seal(b"").unwrap()).unwrap_or_default(), b"");
    }
}

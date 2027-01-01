//! What is asked of Windows itself: hotkeys, a file that only this Windows account can read, a sound, and what GPUI does
//! not do for a window.

#[path = "../../../shared/dpapi.rs"]
mod dpapi;
use dpapi::crypt;

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::sync::mpsc::channel;
use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE, LCMAP_TRADITIONAL_CHINESE,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Security::Cryptography::{
    BCryptHash, CryptProtectData, CryptUnprotectData, BCRYPT_SHA1_ALG_HANDLE,
    BCRYPT_SHA256_ALG_HANDLE, CRYPTPROTECT_UI_FORBIDDEN,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{GetCurrentThreadId, SetProcessShutdownParameters};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, VkKeyScanW, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DispatchMessageW, GetAncestor, GetClientRect,
    GetCursorPos, GetMessageW, GetWindowRect, PeekMessageW, PostThreadMessageW, SendMessageW,
    SetWindowPos, WindowFromPoint, GA_ROOT, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL,
    LR_DEFAULTCOLOR, MB_ICONWARNING, MSG, PM_NOREMOVE, SIZE_RESTORED, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_HOTKEY, WM_NCDESTROY, WM_PAINT,
    WM_QUERYENDSESSION, WM_QUIT, WM_SETICON, WM_SIZE, WM_USER, WS_EX_TOOLWINDOW, WS_POPUP,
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
        end(self.thread, work);
    }
}

/// Ends a thread that takes messages, and waits for that.
pub(crate) fn end(thread: u32, work: JoinHandle<()>) {
    // SAFETY: no pointers. The thread's number is still its own, since its handle is held.
    let told = || unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    // Its queue may be full for a moment.
    while !work.is_finished() && told().is_err() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = work.join();
}

/// The title of the window that hears of Windows' end. Nobody sees it.
pub const ENDS: PCWSTR = w!("FinalTools roon: the end of Windows");

type Last = Box<dyn Fn()>;

/// Calls `last` when the person turns the computer off or signs out, on a thread of its own, for as long as the process lives.
/// The process may be ended once that returns. It may also go on: another program can have it called off.
pub fn before_the_end(last: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let last: Last = Box::new(last);
        let mut message = MSG::default();
        // SAFETY: a class that Windows has, and no pointers that outlive a call but the one to `last`, which is there until
        // the thread has no more messages, and the window with it. It is one of the desktop's, which nobody sees: one that is
        // only for messages is not asked. So it has to answer what is sent to all of them.
        unsafe {
            // Windows asks programs by these numbers, the highest first. FinalTools has the usual one, and this process ends at
            // once when that one does.
            let _ = SetProcessShutdownParameters(0x3ff, 0);
            let (style, class) = (WS_EX_TOOLWINDOW, w!("STATIC"));
            let window = CreateWindowExW(
                style, class, ENDS, WS_POPUP, 0, 0, 0, 0, None, None, None, None,
            );
            let Ok(window) = window else { return };
            let own = &raw const last as usize;
            if SetWindowSubclass(window, Some(hears_the_end), 1, own).as_bool() {
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
                let _ = RemoveWindowSubclass(window, Some(hears_the_end), 1);
            }
        }
    });
}

unsafe extern "system" fn hears_the_end(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    last: usize,
) -> LRESULT {
    if message == WM_QUERYENDSESSION {
        // SAFETY: the one of `before_the_end`, which outlives this.
        unsafe { (*(last as *const Last))() };
        return LRESULT(1);
    }
    // SAFETY: the message as it came.
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

/// A program and all it starts. They end when this is dropped, also with this process.
pub struct Job(#[allow(dead_code)] OwnedHandle);

impl Job {
    pub fn around(process: &Child) -> windows::core::Result<Job> {
        // SAFETY: a job without a name, owned at once; the structure is the one its class takes; the process handle is open
        // as long as `process`.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
            Ok(Job(owned))
        }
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

/// What a site wants to have as a proof of who asks. Not for anything that is to be safe.
pub fn sha1(bytes: &[u8]) -> Option<[u8; 20]> {
    let mut hash = [0; 20];
    // SAFETY: the algorithm is one that Windows always has, and both slices live through the call with their lengths.
    let done = unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, bytes, &mut hash) };
    done.is_ok().then_some(hash)
}

/// What tells whether a file is the one its makers published, in small letters.
pub fn sha256(bytes: &[u8]) -> Option<String> {
    let mut hash = [0; 32];
    // SAFETY: as above.
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) };
    let hash = hash.iter().map(|b| format!("{b:02x}")).collect();
    done.is_ok().then_some(hash)
}

/// Windows' sound for a warning.
pub fn beep() {
    // SAFETY: no pointers.
    let _ = unsafe { MessageBeep(MB_ICONWARNING) };
}

/// `text` in simplified Chinese characters or in traditional ones, as Windows knows them: one for each. As it is when that
/// cannot be done.
pub fn in_script(text: &str, simplified: bool) -> String {
    let from: Vec<u16> = text.encode_utf16().collect();
    // One for one: it does not get longer.
    let mut to = vec![0; from.len()];
    let script = if simplified {
        LCMAP_SIMPLIFIED_CHINESE
    } else {
        LCMAP_TRADITIONAL_CHINESE
    };
    if from.is_empty() {
        return String::new();
    }
    // SAFETY: both live through the call, which is told their lengths. The rest is reserved.
    let length = unsafe {
        LCMapStringEx(
            w!("zh-CN"),
            script,
            &from,
            Some(&mut to),
            None,
            None,
            LPARAM(0),
        )
    };
    let made = usize::try_from(length).ok().filter(|l| *l > 0);
    made.and_then(|l| String::from_utf16(&to[..l]).ok())
        .unwrap_or_else(|| text.into())
}

/// The digit whose key writes `sign` with Shift on this keyboard.
pub fn digit(sign: char) -> Option<char> {
    let sign = u16::try_from(u32::from(sign)).ok()?;
    // SAFETY: no pointers.
    let [key, held] = unsafe { VkKeyScanW(sign) }.to_le_bytes();
    (held == 1 && key.is_ascii_digit()).then_some(key.into())
}

pub(crate) fn handle_of(window: &gpui::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// The icon of all windows there will be: one that is made for each would stay behind. Zero when Windows made none.
fn icon() -> isize {
    static ICON: OnceLock<isize> = OnceLock::new();
    *ICON.get_or_init(|| {
        let png = include_bytes!("../icon.png");
        // SAFETY: the picture outlives the call that reads it.
        let icon =
            unsafe { CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) };
        icon.map_or(0, |i| i.0 as isize)
    })
}

/// Windows itself is in traditional Chinese: that of Taiwan, Hong Kong or Macau.
pub fn is_traditional() -> bool {
    // SAFETY: no pointers.
    [0x0404, 0x0c04, 0x1404].contains(&unsafe { GetUserDefaultUILanguage() })
}

/// The window's icon, and an edge as dark as the rest: the system's own setting may be another than FinalTools'.
pub fn dress(window: &gpui::Window, dark: bool) {
    let Some(hwnd) = handle_of(window) else {
        return;
    };
    let dark = i32::from(dark);
    // SAFETY: the window is this thread's and lives; the number outlives the call that reads it. The icon stays until the
    // process ends.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        for which in [ICON_BIG, ICON_SMALL] {
            let icon = LPARAM(icon());
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(icon));
        }
    }
}

/// Puts the window in front of all others, for as long as it is `on`.
pub fn front(window: &gpui::Window, on: bool) {
    let Some(hwnd) = handle_of(window) else {
        return;
    };
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: the window is this thread's and lives.
    let _ = unsafe { SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, flags) };
}

/// A window of this program, for what is asked of it while it may be drawn: each of these sends it messages at once, so they
/// are not for the middle of something that has the [`gpui::App`].
#[derive(Clone, Copy)]
pub struct Frame(HWND);

impl Frame {
    pub fn of(window: &gpui::Window) -> Option<Frame> {
        handle_of(window).map(Frame)
    }

    /// Whether the pointer is on it, also on the parts by which it is moved, and on nothing that lies over it.
    pub fn is_pointed(self) -> bool {
        let mut at = POINT::default();
        // SAFETY: `at` outlives the call that writes it. A window that is gone is under no pointer.
        unsafe {
            GetCursorPos(&mut at).is_ok() && GetAncestor(WindowFromPoint(at), GA_ROOT) == self.0
        }
    }

    /// From here to [`Self::settle`] it is drawn as wide as this, however wide it is: its edge can go over what is there
    /// already, and nothing empty is to be seen.
    pub fn draw_as(self, wide: i32) {
        let Some((_, high)) = self.inside() else {
            return;
        };
        self.release();
        self.draw(wide, high);
        // SAFETY: the window is this thread's; what is put before its procedure needs nothing but the messages, and is taken
        // back at the latest with the window's last one.
        let _ = unsafe { SetWindowSubclass(self.0, Some(keeps_size), KEEPS, 0) };
    }

    /// What is seen of it is this wide.
    pub fn widen(self, wide: i32) {
        let mut whole = RECT::default();
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: the number outlives the call that writes it. A window that is gone does nothing.
        unsafe {
            let Some((inside, _)) = self.inside() else {
                return;
            };
            if GetWindowRect(self.0, &mut whole).is_ok() {
                let edges = whole.right - whole.left - inside;
                let high = whole.bottom - whole.top;
                let _ = SetWindowPos(self.0, None, 0, 0, wide + edges, high, flags);
            }
        }
    }

    /// It is drawn as wide as it is again.
    pub fn settle(self) {
        self.release();
        if let Some((wide, high)) = self.inside() {
            self.draw(wide, high);
        }
    }

    fn inside(self) -> Option<(i32, i32)> {
        let mut inside = RECT::default();
        // SAFETY: the number outlives the call that writes it.
        unsafe { GetClientRect(self.0, &mut inside) }.ok()?;
        Some((inside.right, inside.bottom))
    }

    fn release(self) {
        // SAFETY: the window is this thread's. Without it nothing is taken back.
        let _ = unsafe { RemoveWindowSubclass(self.0, Some(keeps_size), KEEPS) };
    }

    /// GPUI knows the size from this message alone.
    fn draw(self, wide: i32, high: i32) {
        let size = (high as isize & 0xffff) << 16 | wide as isize & 0xffff;
        // SAFETY: messages without pointers, to a window of this thread.
        unsafe {
            SendMessageW(self.0, WM_SIZE, None, Some(LPARAM(size)));
            SendMessageW(self.0, WM_PAINT, None, None);
        }
    }
}

const KEEPS: usize = 1;

/// While the edge moves, GPUI is not told.
unsafe extern "system" fn keeps_size(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the message as it came.
    unsafe {
        match message {
            // It is told of the size once it is there; that it is minimized it has to know.
            WM_SIZE if w.0 as u32 == SIZE_RESTORED => return LRESULT(0),
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(keeps_size), KEEPS);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};

    /// Asks the window of [`before_the_end`] in this process as Windows does, and returns once it answered.
    pub fn windows_ends() {
        let by = std::time::Instant::now() + Duration::from_secs(10);
        let mut window = None;
        loop {
            let mut of = 0;
            // SAFETY: the title and the number outlive the calls. The message has no pointers.
            unsafe {
                window = FindWindowExW(None, window, PCWSTR::null(), ENDS).ok();
                if let Some(window) = window {
                    GetWindowThreadProcessId(window, Some(&raw mut of));
                    if of == std::process::id() {
                        let may = SendMessageW(window, WM_QUERYENDSESSION, None, None);
                        assert_eq!(may.0, 1, "it is not in the way");
                        return;
                    }
                    continue;
                }
            }
            // Its thread may have just begun.
            assert!(std::time::Instant::now() < by, "nobody hears of it");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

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
        assert_eq!(unseal(&seal(b"").unwrap()).unwrap(), b"");
    }
}

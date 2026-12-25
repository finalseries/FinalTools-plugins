//! Listens to the keyboard, the mouse and the pads that XInput does not know, on a thread of its own, and only while the window
//! is in front.
//!
//! Keys come by a hook, for the system would act on some of them: the Windows key, Alt+Tab, the volume. While the window is in
//! front all of them end here, and what goes up is only kept from others if it went down here. A hook that is slow slows every
//! key of the computer, so this thread does nothing else that takes time. Mice and pads come as raw input, which nobody misses.
//! Nothing of it leaves the process.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::book::Book;
use crate::hid::Reader;
use crate::keys;
use crate::state::{Button, Pad, PadId, When};

/// The window that is in front, as `wParam`, or none.
const FRONT: u32 = WM_APP;
const TICK: usize = 1;

pub struct Ear(isize);

impl Ear {
    /// Listens once it is told that the window is in front.
    pub fn new(book: Book) -> Option<Ear> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let window = begin(book);
            let there = window.is_some();
            let _ = tx.send(window.map(|w| w.0 as isize));
            if there {
                serve();
            }
        });
        rx.recv().ok().flatten().map(Ear)
    }

    pub fn front(&self, window: Option<HWND>) {
        let ours = window.map_or(0, |w| w.0 as usize);
        self.post(FRONT, ours);
    }

    fn post(&self, message: u32, what: usize) {
        let to = Some(HWND(self.0 as _));
        // SAFETY: a message without pointers. Posting to a window that is gone fails.
        let _ = unsafe { PostMessageW(to, message, WPARAM(what), LPARAM(0)) };
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.post(WM_CLOSE, 0);
    }
}

/// What the thread has, for the procedures that Windows calls on it.
struct Thread {
    book: Book,
    own: HWND,
    front: Option<HWND>,
    hook: Option<HHOOK>,
    down: Down,
    pads: HashMap<isize, Reader>,
    /// In eights, as Windows wants raw input.
    room: Vec<u64>,
}

/// A key as the hook tells of it: its number, and whether it is one of the extended ones. The two Enter keys have one number.
type Which = (u32, bool);

/// The keys that are down. What the system saw go down it has to see go up, or it takes the key for held for good.
#[derive(Default)]
struct Down {
    kept: BTreeSet<Which>,
    /// Those that the system was let see.
    passed: BTreeSet<Which>,
}

impl Down {
    /// Whether this is to be kept from the system. `held` is whether the system has a key of this number as down already.
    fn down(&mut self, which: Which, front: bool, held: bool) -> bool {
        // What it has is this key, which went down before the window was in front and repeats itself, unless it is known to be
        // the other one.
        let other = (which.0, !which.1);
        let others = self.kept.contains(&which)
            || self.passed.contains(&other) && !self.passed.contains(&which);
        let keep = front && (!held || others);
        let (to, from) = match keep {
            true => (&mut self.kept, &mut self.passed),
            false => (&mut self.passed, &mut self.kept),
        };
        to.insert(which);
        from.remove(&which);
        keep
    }

    fn up(&mut self, which: Which) -> bool {
        self.passed.remove(&which);
        self.kept.remove(&which)
    }
}

thread_local! {
    static THREAD: RefCell<Option<Thread>> = const { RefCell::new(None) };
}

/// Runs `f` with what the thread has. Windows may call one procedure from within another: the inner one is then left out.
fn with<T>(f: impl FnOnce(&mut Thread) -> T) -> Option<T> {
    THREAD.with(|t| t.try_borrow_mut().ok()?.as_mut().map(f))
}

fn begin(book: Book) -> Option<HWND> {
    const NAME: PCWSTR = w!("FinalTools.InputCheck");
    // SAFETY: the class and the window are this process's own, with a procedure that lives as long as it does.
    let window = unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            lpszClassName: NAME,
            ..Default::default()
        };
        // There already, for the second one in a process.
        RegisterClassW(&class);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let (style, own) = (WINDOW_EX_STYLE::default(), Some(module.into()));
        let parent = Some(HWND_MESSAGE);
        CreateWindowExW(
            style, NAME, None, WS_POPUP, 0, 0, 0, 0, parent, None, own, None,
        )
        .ok()?
    };
    let thread = Thread {
        book,
        own: window,
        front: None,
        hook: None,
        down: Down::default(),
        pads: HashMap::new(),
        room: Vec::new(),
    };
    THREAD.set(Some(thread));
    Some(window)
}

fn serve() {
    let mut message = MSG::default();
    // SAFETY: messages of this thread, handed to the procedure of its window.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    THREAD.set(None);
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    what: WPARAM,
    more: LPARAM,
) -> LRESULT {
    match message {
        FRONT => {
            let front = (what.0 != 0).then_some(HWND(what.0 as _));
            with(|t| t.set_front(front));
        }
        WM_INPUT => {
            with(|t| {
                // The window that comes to the front next is told of later than what is done there.
                if t.in_front() {
                    t.input(HRAWINPUT(more.0 as _));
                }
            });
        }
        WM_INPUT_DEVICE_CHANGE => {
            let came = what.0 as u32 == GIDC_ARRIVAL;
            with(|t| t.device(HANDLE(more.0 as _), came));
            return LRESULT(0);
        }
        WM_TIMER => {
            with(|t| t.book.write(|s| s.tick(now())));
        }
        WM_CLOSE => {
            with(|t| t.set_front(None));
            // SAFETY: this thread's own window.
            let _ = unsafe { DestroyWindow(window) };
            return LRESULT(0);
        }
        // SAFETY: ends this thread's own loop.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => {}
    }
    // SAFETY: what is not dealt with, and raw input, goes on to Windows.
    unsafe { DefWindowProcW(window, message, what, more) }
}

/// Now, by the message that is dealt with.
fn now() -> When {
    When {
        at: Instant::now(),
        // SAFETY: only reads the time of this thread's last message.
        tick: unsafe { GetMessageTime() } as u32,
    }
}

unsafe extern "system" fn key(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows gives the address of this structure, good for this call.
        let about = unsafe { *(about.0 as *const KBDLLHOOKSTRUCT) };
        if with(|t| t.key(&about)) == Some(true) {
            return LRESULT(1);
        }
    }
    // SAFETY: hands on what came.
    unsafe { CallNextHookEx(None, code, what, about) }
}

impl Thread {
    fn in_front(&self) -> bool {
        // SAFETY: only asks.
        self.front.is_some() && Some(unsafe { GetForegroundWindow() }) == self.front
    }

    fn set_front(&mut self, front: Option<HWND>) {
        if self.front == front {
            return;
        }
        self.front = front;
        if let Some(hook) = self.hook.take() {
            // SAFETY: the hook is this thread's own and is not used after this.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
        self.down = Down::default();
        self.pads.values_mut().for_each(Reader::let_go);
        self.register(front.is_some());
        if front.is_none() {
            self.book.write(|s| {
                s.let_go();
                true
            });
            return;
        }
        self.still_there();
        // SAFETY: the procedure lives as long as the process, and this thread fetches messages.
        self.hook = unsafe {
            let module = GetModuleHandleW(None).ok().map(Into::into);
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), module, 0).ok()
        };
    }

    /// Mice, joysticks and gamepads, by the numbers of the HID usage tables.
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawinputdevice>
    fn register(&self, on: bool) {
        let devices = [2, 4, 5].map(|usage| RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: usage,
            dwFlags: match (on, usage) {
                (false, _) => RIDEV_REMOVE,
                (true, 2) => RIDEV_INPUTSINK,
                (true, _) => RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            },
            hwndTarget: if on { self.own } else { HWND::default() },
        });
        // SAFETY: the size is the structure's, and the window and the timer are this thread's.
        unsafe {
            let _ = RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32);
            match on {
                true => {
                    SetTimer(Some(self.own), TICK, 100, None);
                }
                false => {
                    let _ = KillTimer(Some(self.own), TICK);
                }
            }
        }
    }

    /// Finds out which pads went while nobody listened. Those that came are told by themselves.
    fn still_there(&mut self) {
        let size = size_of::<RAWINPUTDEVICELIST>() as u32;
        let mut count = 0;
        // SAFETY: without a list only the count is written; then the list has room for as many as are told.
        let there = unsafe {
            GetRawInputDeviceList(None, &mut count, size);
            let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize + 8];
            count = list.len() as u32;
            let got = GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut count, size);
            if got == u32::MAX {
                return;
            }
            list.truncate(got as usize);
            list
        };
        let is_there = |id: isize| there.iter().any(|d| d.hDevice.0 as isize == id);
        self.pads.retain(|id, _| is_there(*id));
        self.book.write(|s| {
            let gone = |p: &Pad| match p.id {
                PadId::Other(id) => p.there && !is_there(id),
                PadId::Xbox(_) => false,
            };
            let gone: Vec<_> = s.pads.iter().filter(|p| gone(p)).map(|p| p.id).collect();
            gone.iter().for_each(|id| {
                s.pad_left(*id);
            });
            !gone.is_empty()
        });
    }

    /// Whether the key is to go no further.
    fn key(&mut self, about: &KBDLLHOOKSTRUCT) -> bool {
        // Made by a program and not by a switch: GPUI itself presses Alt to get its window to the front. Of a key that a
        // program makes another of, the real one comes here before it.
        if about.flags.0 & LLKHF_INJECTED.0 != 0 {
            return false;
        }
        let extended = about.flags.0 & LLKHF_EXTENDED.0 != 0;
        let up = about.flags.0 & LLKHF_UP.0 != 0;
        let which = (about.vkCode, extended);
        let when = When {
            at: Instant::now(),
            tick: about.time,
        };
        let virtual_key = about.vkCode as u16;
        let code = keys::code_of(about.scanCode, extended, virtual_key);
        if up {
            if let Some(code) = code {
                self.book.write(|s| s.key_up(code, when));
            }
            return self.down.up(which);
        }
        // SAFETY: only asks. The system does not count this event yet, nor any that was kept from it.
        let held = unsafe { GetAsyncKeyState(virtual_key.into()) } < 0;
        if !self.down.down(which, self.in_front(), held) {
            return false;
        }
        if let Some(code) = code {
            let other = keys::on_board(code)
                .is_none()
                .then(|| keys::beside(virtual_key).unwrap_or_else(|| format!("键 {code:X}")));
            self.book.write(|s| s.key_down(code, other, when));
        }
        true
    }

    fn input(&mut self, input: HRAWINPUT) {
        let head = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0;
        // SAFETY: without room only the size is written; then no more than it says.
        let read = unsafe {
            GetRawInputData(input, RID_INPUT, None, &mut size, head);
            let whole = (size as usize).max(size_of::<RAWINPUT>());
            self.room.resize(whole.div_ceil(8), 0);
            let to = self.room.as_mut_ptr().cast();
            GetRawInputData(input, RID_INPUT, Some(to), &mut size, head)
        };
        if read == u32::MAX || read == 0 {
            return;
        }
        // SAFETY: the room is at least as large as the structure, aligned for it, and all numbers.
        let raw = unsafe { *self.room.as_ptr().cast::<RAWINPUT>() };
        let from = raw.header.hDevice.0 as isize;
        if raw.header.dwType == RIM_TYPEMOUSE.0 {
            // SAFETY: the type says that it is a mouse's.
            self.mouse(from, unsafe { &raw.data.mouse });
        } else if raw.header.dwType == RIM_TYPEHID.0 {
            let start =
                std::mem::offset_of!(RAWINPUT, data) + std::mem::offset_of!(RAWHID, bRawData);
            // SAFETY: the type says that it is a report's.
            let (each, count) = unsafe { (raw.data.hid.dwSizeHid, raw.data.hid.dwCount) };
            let bytes = self.room.as_mut_ptr().cast::<u8>();
            // SAFETY: as many bytes as were read.
            let bytes = unsafe { std::slice::from_raw_parts_mut(bytes, read as usize) };
            let Some(reader) = self.pads.get_mut(&from) else {
                return;
            };
            let when = now();
            let reports = bytes.get_mut(start..).unwrap_or_default();
            for report in (reports.chunks_exact_mut(each.max(1) as usize)).take(count as usize) {
                if let Some(says) = reader.read(report) {
                    let id = PadId::Other(from);
                    self.book.write(|s| s.pad_says(id, says, 1, when));
                }
            }
        }
    }

    fn mouse(&self, from: isize, mouse: &RAWMOUSE) {
        let when = now();
        // SAFETY: two halves of a number, which are always there.
        let (flags, data) = unsafe {
            let buttons = mouse.Anonymous.Anonymous;
            (u32::from(buttons.usButtonFlags), buttons.usButtonData)
        };
        let moved = mouse.lLastX != 0 || mouse.lLastY != 0;
        let absolute = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0;
        // What programs make up comes from no device, and what is absolute is a finger or another computer.
        if moved && !absolute && from != 0 {
            self.book.write(|s| s.moved(from, when));
        }
        if flags == 0 {
            return;
        }
        let ours = self.over_ours();
        let data = i32::from(data as i16);
        self.book.write(|s| {
            use Button::*;
            let mut news = false;
            for (down, up, button) in [
                (RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_LEFT_BUTTON_UP, Left),
                (RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_UP, Right),
                (
                    RI_MOUSE_MIDDLE_BUTTON_DOWN,
                    RI_MOUSE_MIDDLE_BUTTON_UP,
                    Middle,
                ),
                (RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_4_UP, Back),
                (RI_MOUSE_BUTTON_5_DOWN, RI_MOUSE_BUTTON_5_UP, Forward),
            ] {
                if flags & down != 0 && ours {
                    news |= s.button(button, true, when);
                }
                if flags & up != 0 {
                    news |= s.button(button, false, when);
                }
            }
            if flags & RI_MOUSE_WHEEL != 0 && ours {
                news |= s.wheel(data, when);
            }
            news
        });
    }

    /// Whether the pointer is over the window: a click beside it is for another.
    fn over_ours(&self) -> bool {
        let mut at = POINT::default();
        // SAFETY: only asks; the point outlives the call.
        unsafe { GetCursorPos(&mut at).is_ok() && Some(WindowFromPoint(at)) == self.front }
    }

    fn device(&mut self, device: HANDLE, came: bool) {
        let id = device.0 as isize;
        if !came {
            self.pads.remove(&id);
            self.book.write(|s| s.pad_left(PadId::Other(id)));
        } else if let Some(reader) = Reader::new(device) {
            let pad = Pad::new(PadId::Other(id), reader.parts());
            self.pads.insert(id, reader);
            self.book.write(|s| s.pad_came(pad));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAB: (u32, bool) = (9, false);

    #[test]
    fn what_the_system_saw_go_down_it_sees_go_up() {
        let mut keys = Down::default();
        assert!(keys.down(TAB, true, false) && keys.down(TAB, true, false) && keys.up(TAB));
        // Held when the window came to the front, it repeats itself.
        assert!(!keys.down(TAB, true, true) && !keys.down(TAB, true, true) && !keys.up(TAB));
        assert!(keys.down(TAB, true, false), "pressed anew");
        // Another window comes to the front meanwhile, and hears the key repeat.
        assert!(!keys.down(TAB, false, false) && !keys.down(TAB, true, true) && !keys.up(TAB));
        assert!(keys.down(TAB, true, false) && keys.up(TAB));
    }

    #[test]
    fn the_two_enter_keys_are_told_apart() {
        let (main, number) = ((13, false), (13, true));
        let mut keys = Down::default();
        // The one was held before the window was in front, the other is pressed in it.
        assert!(!keys.down(main, true, true));
        assert!(keys.down(number, true, true) && keys.down(number, true, true));
        assert!(!keys.up(main), "the system hears of it");
        assert!(keys.down(number, true, false) && keys.up(number));
        // Again, and the other goes up first.
        assert!(!keys.down(main, true, true) && keys.down(number, true, true));
        assert!(keys.up(number) && !keys.down(main, true, true) && !keys.up(main));
        assert!(keys.down(main, true, false) && keys.down(number, true, false));
        assert!(keys.up(main) && keys.up(number));
    }
}

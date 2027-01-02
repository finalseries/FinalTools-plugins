//! The icon in the taskbar with its menu, and what the person is told beside it. Both need a window, which is never seen. It is one like any other all the same, and not one for messages alone: only so it hears that the taskbar was
//! made anew, that colours changed, and that the person signs out.

mod draw;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::life::{switch, Event, Face, Press};
use crate::status::State;
use crate::system::Look;
use crate::words;
use draw::Icon;

/// How the tests find the window.
pub const CLASS: PCWSTR = w!("FinalTools.ActivityStats.Resident");
/// From another thread: there is something to take.
const WAKE: u32 = WM_APP;
/// What the taskbar says of the icon.
pub const ICON: u32 = WM_APP + 1;
/// The same as [`NIN_SELECT`], with the keyboard.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const DUE: usize = 1;
/// Windows says that colours change before all of it is changed.
const LOOK: usize = 2;
const LOOK_AGAIN_MS: u32 = 400;

pub enum Heard {
    Wake,
    Event(Event),
    /// Colours or sizes are other ones.
    Look,
    /// The person signs out or turns the computer off, or that was called off.
    Session(bool),
}

type Listener = Rc<dyn Fn(Heard)>;

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
    /// The number of the message by which Windows says that there is a new taskbar.
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
    /// What the icon says, for its menu.
    static STATE: Cell<State> = const { Cell::new(State::NotStarted) };
    /// The menu is open.
    static IS_OPEN: Cell<bool> = const { Cell::new(false) };
}

pub fn listen(listener: Listener) {
    LISTENER.with(|l| *l.borrow_mut() = Some(listener));
}

fn tell(heard: Heard) {
    let listener = LISTENER.with(|l| l.borrow().clone());
    if let Some(listener) = listener {
        listener(heard);
    }
}

/// From any thread. `window` is [`Tray::number`], or 0 before there is one.
pub fn wake(window: isize) {
    if window != 0 {
        // SAFETY: a message without pointers. The window may be gone, and then nothing happens.
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), WAKE, WPARAM(0), LPARAM(0)) };
    }
}

fn taskbar() -> Option<HWND> {
    // SAFETY: the text is written here.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()
}

/// Until [`Tray::ends`].
pub fn pump() {
    let mut message = MSG::default();
    // SAFETY: the place outlives the calls.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    LISTENER.with(|l| l.borrow_mut().take());
}

pub struct Tray {
    window: HWND,
    icon: Option<Icon>,
    /// What it says, when it is there.
    face: Option<Face>,
}

impl Tray {
    pub fn new() -> Option<Tray> {
        // SAFETY: the class is of this program and its function lives as long as that; the texts are written here or
        // outlive the call.
        let window = unsafe {
            let own = GetModuleHandleW(None).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(hear),
                hInstance: own,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            // Without it nobody would hear that the taskbar was made anew, and that the icon is gone with it (AS-SAFE-17).
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            if taskbar == 0 {
                return None;
            }
            TASKBAR.set(taskbar);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                &HSTRING::from(&*words::NAME.text()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(own),
                None,
            )
            .ok()?
        };
        Some(Tray {
            window,
            icon: None,
            face: None,
        })
    }

    /// What the person does from now on is for this process, though there is nothing to be seen of it.
    pub fn comes_first(&self) {
        // SAFETY: the window is this thread's. Where Windows does not allow it nothing changes.
        let _ = unsafe { SetForegroundWindow(self.window) };
    }

    pub fn number(&self) -> isize {
        self.window.0 as isize
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uCallbackMessage: ICON,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        data
    }

    /// Makes it or changes what it says, or takes it away with None. Whether it is as it should be.
    pub fn icon(&mut self, face: Option<Face>) -> bool {
        let mut data = self.data();
        // SAFETY: the structure says its length and outlives the call.
        let deletes = |data| unsafe { Shell_NotifyIconW(NIM_DELETE, data) };
        let Some(face) = face else {
            // Also one of which the taskbar did not say that it is there.
            let _ = deletes(&data);
            self.face = None;
            return true;
        };
        STATE.set(face.state);
        let before = self.icon.take().filter(|i| i.is_as_now(face));
        let Some(icon) = before.or_else(|| Icon::now(face)) else {
            // The one that is there says what is not so any more.
            let _ = deletes(&data);
            self.face = None;
            return false;
        };
        let says = match face.attention {
            true => words::TIP_ATTENTION,
            false => words::TIP,
        };
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = icon.handle();
        write(
            &mut data.szTip,
            &says.with(&[&words::of_state(face.state).text()]),
        );
        // SAFETY: the structure says its length and outlives the calls, and so does the picture.
        let done = unsafe {
            // It may be there although the taskbar was too slow to say so.
            let is_there = Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
                || Shell_NotifyIconW(NIM_ADD, &data).as_bool();
            // Without this it would say what happens in a way nobody here understands.
            is_there && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool()
        };
        if !done {
            let _ = deletes(&data);
        }
        self.face = done.then_some(face);
        self.icon = Some(icon);
        done
    }

    /// Has Windows tell the person. When they do not want to be disturbed it does not (AS-REQ-115).
    pub fn tells(&self, title: &str, text: &str) -> bool {
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        write(&mut data.szInfoTitle, title);
        write(&mut data.szInfo, text);
        // SAFETY: the structure says its length and outlives the call.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    }

    /// The same icon as colours and sizes are now. Whether one that was there still is.
    pub fn redraw(&mut self) -> bool {
        let Some(face) = self.face else {
            self.icon = None;
            return true;
        };
        self.icon.as_ref().is_some_and(|i| i.is_as_now(face)) || self.icon(Some(face))
    }

    /// [`Heard::Wake`] comes after that time, and not at all with None.
    pub fn wakes_in(&self, due: Option<Duration>) {
        let Some(due) = due else {
            // SAFETY: the window is this thread's.
            let _ = unsafe { KillTimer(Some(self.window), DUE) };
            return;
        };
        // Rather a little too late than twice.
        let due = due.min(Duration::from_secs(3600)) + Duration::from_millis(1);
        // SAFETY: the window is this thread's.
        if unsafe { SetTimer(Some(self.window), DUE, due.as_millis() as u32, None) } == 0 {
            wakes_without_timer(self.number(), due);
        }
    }

    /// Ends [`pump`], and the menu if that is open.
    pub fn ends(&self) {
        // SAFETY: calls by value.
        unsafe {
            if IS_OPEN.get() {
                let _ = EndMenu();
            }
            PostQuitMessage(0);
        }
    }
}

/// Windows has no timer to give. What is due is looked at all the same: nothing else may say by then that it records (AS-SAFE-17).
fn wakes_without_timer(window: isize, due: Duration) {
    let waits = std::thread::Builder::new().spawn(move || {
        std::thread::sleep(due);
        wake(window);
    });
    if waits.is_err() {
        // Nor a thread. Then it looks again and again, and not too often.
        std::thread::sleep(due.min(Duration::from_millis(100)));
        wake(window);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.icon(None);
        // SAFETY: the window is this thread's.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WAKE => tell(Heard::Wake),
        WM_TIMER if w.0 == DUE => {
            // SAFETY: the window is this thread's. It is set anew when there is a next one.
            let _ = unsafe { KillTimer(Some(window), DUE) };
            tell(Heard::Wake);
        }
        WM_TIMER if w.0 == LOOK => {
            // SAFETY: as above.
            let _ = unsafe { KillTimer(Some(window), LOOK) };
            tell(Heard::Look);
        }
        // What it is, in the lower half; the higher has the number of the icon.
        ICON => match l.0 as u32 & 0xffff {
            NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                tell(Heard::Event(Event::Icon(Press::Open)))
            }
            WM_CONTEXTMENU => {
                let at = |shift: usize| i32::from((w.0 >> shift) as u16 as i16);
                menu(
                    window,
                    POINT {
                        x: at(0),
                        y: at(16),
                    },
                );
            }
            _ => {}
        },
        // SAFETY: with these two Windows gives such a structure, and the only menu is that of `with_menu`, whose items live
        // until it is closed.
        WM_MEASUREITEM => return unsafe { draw::measures(window, l) },
        WM_DRAWITEM => return unsafe { draw::draws(window, l) },
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DISPLAYCHANGE
        | WM_DPICHANGED => {
            // SAFETY: as above.
            unsafe { SetTimer(Some(window), LOOK, LOOK_AGAIN_MS, None) };
            tell(Heard::Look);
        }
        WM_QUERYENDSESSION => {
            tell(Heard::Session(true));
            return LRESULT(1);
        }
        WM_ENDSESSION if w.0 == 0 => tell(Heard::Session(false)),
        // Windows would take the window away, and with it the icon, the keys and all that is heard here.
        WM_CLOSE => tell(Heard::Event(Event::Quit)),
        _ if message != 0 && message == TASKBAR.get() => tell(Heard::Event(Event::Taskbar)),
        // SAFETY: passed on as it came.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// Ends with 0, whatever the length.
fn write(to: &mut [u16], text: &str) {
    let most = to.len() - 1;
    let units = text.encode_utf16().take(most).chain([0]);
    to.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
}

/// To open the window, to pause or go on, and to end it (AS-REQ-110).
fn menu(window: HWND, at: POINT) {
    if IS_OPEN.replace(true) {
        return;
    }
    let state = STATE.get();
    let all = [
        (Press::Open, words::OPEN),
        (Press::Switch(switch(state)), words::of_switch(state)),
        (Press::End, words::END),
    ];
    let texts = all.map(|(_, word)| HSTRING::from(&*word.text()));
    let chosen = with_menu(window, at, &texts);
    IS_OPEN.set(false);
    if let Some((press, _)) = chosen.and_then(|n| all.get(n)) {
        tell(Heard::Event(Event::Icon(*press)));
    }
}

/// The place of what was chosen.
fn with_menu(window: HWND, at: POINT, texts: &[HSTRING]) -> Option<usize> {
    let dark = Look::now().is_dark_menu();
    let owned = draw::Items::new(texts);
    // SAFETY: the menu is destroyed once, after it was closed; the texts and what draws them outlive it.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (n, text) in texts.iter().enumerate() {
            let done = match dark {
                true => AppendMenuW(menu, MF_OWNERDRAW, n + 1, owned.get(n)),
                false => AppendMenuW(menu, MF_STRING, n + 1, text),
            };
            if done.is_err() {
                let _ = DestroyMenu(menu);
                return None;
            }
        }
        // What a press on the icon does.
        let _ = SetMenuDefaultItem(menu, 1, 0);
        let behind = dark.then(|| draw::darkens(menu));
        // Without this it stays open when somebody presses beside it.
        let _ = SetForegroundWindow(window);
        let side = match GetSystemMetrics(SM_MENUDROPALIGNMENT) {
            0 => TPM_LEFTALIGN,
            _ => TPM_RIGHTALIGN,
        };
        let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | side;
        let chosen = TrackPopupMenuEx(menu, how.0, at.x, at.y, window, None).0;
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        drop(behind);
        // Closed with Escape, and not by going elsewhere: the keyboard is at the icon again.
        if chosen == 0 && GetForegroundWindow() == window {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: window,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_SETFOCUS, &data);
        }
        usize::try_from(chosen).ok()?.checked_sub(1)
    }
}

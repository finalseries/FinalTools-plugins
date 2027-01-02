//! Asks Windows for what is done with the keyboard and the mouse, on a thread of its own. Windows gives a copy of it: nothing
//! waits for this program, nothing is held back, and when it does not answer everything else goes on as it was (AS-REQ-323).
//! As long as nothing is recorded it is not asked for (AS-SAFE-08).

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::deaf::{Deaf, Front, Hears, Level, Missing};
use super::keys::Raw;
use super::path::Ground;
use super::Counter;
use crate::resident::book::{Ask, Books, Time};
use crate::stats::day::{Count, News};
use crate::stats::when::When;
use crate::system;

/// How often it is looked what is in front, of the second there is for it (AS-REQ-318, 319).
const LOOK: i64 = 500;
/// What was counted is passed on so long after the first of it, of the second until it is to be seen (AS-REQ-315).
const PASS: i64 = 250;
/// Between two tries to get what Windows refused (AS-REQ-321).
const AGAIN: i64 = 30_000;
/// After something was done it rests so long, as some mice say a thousand times a second and more that they moved.
const REST_MS: i64 = 4;
/// When more than that went by since the last look the computer slept.
const ASLEEP: i64 = 5_000;

const CLASS: PCWSTR = w!("ActivityStatsInput");
const WAKE: u32 = WM_APP + 1;

enum Order {
    Records(bool, Sender<()>),
    Pass(Sender<()>),
}

/// The way to the thread.
#[derive(Clone)]
pub struct Ears(Sender<Order>, isize);

impl Ears {
    /// What is counted goes to `books`, and `tell` hears which of the two Windows refuses.
    pub fn start(
        books: Books,
        time: impl Time + Send + 'static,
        tell: impl Fn(Deaf) + Send + 'static,
    ) -> Ears {
        let (to, orders) = channel();
        let (is_made, window) = channel();
        std::thread::spawn(move || {
            // The places of the pointer are to be those of the screens, whatever the size of the text on them.
            // SAFETY: a call by value.
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            let made = Window::new();
            let _ = is_made.send(made.as_ref().map_or(0, |w| w.0 .0 as isize));
            let mut thread = Thread {
                window: made,
                books,
                time,
                tell: Box::new(tell),
                orders,
                counter: Counter::default(),
                records: false,
                refused: Deaf::default(),
                told: None,
                front: Front::default(),
                was: Hears::Yes,
                missing: Missing::default(),
                screens: Vec::new(),
                is_here: true,
                is_locked: false,
                looked: 0,
                tried: 0,
                first: None,
                level: (0, 0, Level::Usual),
                own: level_of(std::process::id()).unwrap_or(u32::MAX),
                buffer: vec![0; 8 * 1024],
                rest: Rest::new(),
            };
            // Until nobody can ask anything of it any more. When it breaks down it says so and begins anew.
            while catch_unwind(AssertUnwindSafe(|| thread.goes_on())).is_err() {
                thread.broke();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        // What is asked before there is a window would wake nobody.
        Ears(to, window.recv().unwrap_or_default())
    }

    /// Returns when it is so, and all that was counted until then was passed on.
    pub fn records(&self, is: bool) {
        self.orders(|done| Order::Records(is, done));
    }

    /// Passes on what was counted.
    pub fn pass(&self) {
        self.orders(Order::Pass);
    }

    fn orders(&self, order: impl FnOnce(Sender<()>) -> Order) {
        // It answers at once. Where it does not, nothing else is to wait for it.
        const LIMIT: Duration = Duration::from_millis(150);
        let (to, done) = channel();
        if self.0.send(order(to)).is_ok() {
            // SAFETY: a message without pointers. The window may be gone, and then nothing happens.
            let _ = unsafe { PostMessageW(Some(HWND(self.1 as _)), WAKE, WPARAM(0), LPARAM(0)) };
            let _ = done.recv_timeout(LIMIT);
        }
    }
}

thread_local! {
    /// What the window heard, for the loop below.
    static GONE: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static LOOKS: Cell<bool> = const { Cell::new(false) };
    static SCREENS: Cell<bool> = const { Cell::new(true) };
    static LOCKED: Cell<Option<bool>> = const { Cell::new(None) };
}

struct Window(HWND, Option<HWINEVENTHOOK>);

impl Window {
    /// No message-only one: those hear nothing of the screens.
    fn new() -> Option<Window> {
        // SAFETY: the class is of this program and its function lives as long as that; the texts are written here.
        unsafe {
            let own = GetModuleHandleW(None).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(hear),
                hInstance: own,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let at = Some(own);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                at,
                None,
            )
            .ok()?;
            // Where it cannot be had the looks every half second do.
            let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(comes_first),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            Some(Window(window, (!hook.is_invalid()).then_some(hook)))
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: all of it is this thread's.
        unsafe {
            if let Some(hook) = self.1 {
                let _ = UnhookWinEvent(hook);
            }
            let _ = WTSUnRegisterSessionNotification(self.0);
            let _ = DestroyWindow(self.0);
        }
    }
}

extern "system" fn comes_first(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    LOOKS.set(true);
}

extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_INPUT_DEVICE_CHANGE if w.0 as u32 == GIDC_REMOVAL => {
            GONE.with_borrow_mut(|gone| gone.push(l.0))
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => SCREENS.set(true),
        WM_WTSSESSION_CHANGE => {
            match w.0 as u32 {
                WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                    LOCKED.set(Some(true))
                }
                WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                    LOCKED.set(Some(false))
                }
                _ => {}
            }
            LOOKS.set(true);
        }
        // The program is ended by its other window.
        WM_CLOSE | WAKE => {}
        // SAFETY: passed on as it came.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

struct Thread<T> {
    window: Option<Window>,
    books: Books,
    time: T,
    tell: Box<dyn Fn(Deaf)>,
    orders: Receiver<Order>,
    counter: Counter,
    records: bool,
    refused: Deaf,
    told: Option<Deaf>,
    front: Front,
    was: Hears,
    missing: Missing,
    screens: Vec<Ground>,
    /// The person is at this desktop, and not at the one where they sign in or are asked for permission.
    is_here: bool,
    is_locked: bool,
    looked: i64,
    tried: i64,
    /// When the first of what was not passed on yet was counted, and in which minute of what the computer shows.
    first: Option<(i64, i64)>,
    /// The window in front, its process, and what that may do.
    level: (isize, u32, Level),
    /// What this one may do.
    own: u32,
    buffer: Vec<u64>,
    rest: Rest,
}

impl<T: Time> Thread<T> {
    fn goes_on(&mut self) {
        loop {
            self.waits();
            // Reading many at a time leaves the mark that there is something new, and then no wait would last. What comes after
            // this sets it again.
            // SAFETY: a call by value.
            unsafe { GetQueueStatus(QS_ALLINPUT) };
            pump();
            let has_any = self.reads();
            loop {
                match self.orders.try_recv() {
                    Ok(order) => self.does(order),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => return,
                }
            }
            if !self.records {
                continue;
            }
            let on = self.time.now().clocks.on;
            GONE.with_borrow_mut(|gone| gone.drain(..).for_each(|k| self.counter.is_gone(k)));
            if LOOKS.take() || on >= self.looked + LOOK {
                self.looks();
            }
            if self.first.is_some_and(|(first, _)| on >= first + PASS) {
                self.passes();
            }
            if has_any {
                self.rest.takes();
            }
        }
    }

    /// Until there is something to be done.
    fn waits(&self) {
        let limit = match self.records {
            true => {
                let on = self.time.now().clocks.on;
                let pass = self.first.map_or(i64::MAX, |(first, _)| first + PASS);
                (pass.min(self.looked + LOOK) - on).clamp(0, LOOK) as u32
            }
            // Without a window nothing says that there is an order.
            false if self.window.is_none() => LOOK as u32,
            false => INFINITE,
        };
        // SAFETY: a call by value.
        unsafe { MsgWaitForMultipleObjectsEx(None, limit, QS_ALLINPUT, Default::default()) };
    }

    fn does(&mut self, order: Order) {
        let done = match order {
            Order::Records(is, done) => {
                if is != self.records {
                    self.reads();
                    self.passes();
                    self.records = is;
                    self.begins_anew();
                    match is {
                        true => {
                            // Whoever hears of it forgot it when it ended.
                            self.told = None;
                            self.asks();
                            self.looks();
                        }
                        false => {
                            listen(&KEYBOARD, None);
                            listen(&MOUSE, None);
                            self.refused = Deaf::default();
                        }
                    }
                }
                done
            }
            Order::Pass(done) => {
                if self.records {
                    self.reads();
                    self.looks();
                    self.passes();
                }
                done
            }
        };
        let _ = done.send(());
    }

    /// Nothing is known of what it was at. It asks Windows again when that is due.
    fn broke(&mut self) {
        self.begins_anew();
        if self.records {
            (self.refused, self.tried) = (Deaf::BOTH, self.time.now().clocks.on);
            self.says();
        }
    }

    fn begins_anew(&mut self) {
        self.counter.lets_go();
        self.missing.stops();
        (self.front, self.was) = (Front::default(), Hears::Yes);
    }

    /// Has Windows send both from now on.
    fn asks(&mut self) {
        self.tried = self.time.now().clocks.on;
        let window = self.window.as_ref().map(|w| w.0);
        let refuses = |of: &(u16, &str)| !window.is_some_and(|w| listen(of, Some(w)));
        self.refused = Deaf {
            keyboard: refuses(&KEYBOARD),
            mouse: refuses(&MOUSE),
        };
        self.says();
    }

    fn says(&mut self) {
        if self.told.replace(self.refused) != Some(self.refused) {
            (self.tell)(self.refused);
        }
    }

    /// What is in front, whether anybody is there, and what is missing of the last time.
    fn looks(&mut self) {
        let clocks = self.time.now().clocks;
        if clocks.on - self.looked > ASLEEP {
            // It slept, or this has just begun.
            self.begins_anew();
        }
        self.looked = clocks.on;
        let is_due = clocks.on >= self.tried + AGAIN;
        if self.refused != Deaf::default() && is_due || is_refused_now(self.refused) {
            self.asks();
        }
        if let Some(is) = LOCKED.take() {
            self.is_locked = is;
        }
        // That it is over may not have been said.
        self.is_locked = self.is_locked && is_locked();
        let is_here = !self.is_locked && is_own_desktop();
        if std::mem::replace(&mut self.is_here, is_here) != is_here {
            self.begins_anew();
        }
        if !is_here {
            return;
        }
        let (window, level) = self.in_front();
        let is = self
            .front
            .look(window, level, clocks.on, last_done(clocks.on));
        if is != self.was && is == Hears::No {
            self.counter.lets_go();
        }
        self.was = is;
        let local = |at| self.time.local(at);
        if let Some(news) = self.missing.goes(clocks, self.refused, is, local) {
            self.books.ask(Ask::News(Box::new(news)));
        }
    }

    fn in_front(&mut self) -> (isize, Level) {
        let mut process = 0;
        // SAFETY: the number outlives the call; a window that is gone has no process.
        let window = unsafe {
            let window = GetForegroundWindow();
            GetWindowThreadProcessId(window, Some(&mut process));
            window.0 as isize
        };
        if process == 0 {
            return (0, Level::Usual);
        }
        if (self.level.0, self.level.1) != (window, process) {
            let level = match level_of(process) {
                Ok(level) if level > self.own => Level::Higher,
                Ok(_) => Level::Usual,
                Err(level) => level,
            };
            self.level = (window, process, level);
        }
        #[cfg(feature = "trial")]
        if crate::trial::wants("level-unknown") {
            return (window, Level::Unknown);
        }
        (window, self.level.2)
    }

    /// Passes on what was counted.
    fn passes(&mut self) {
        self.first = None;
        let now = self.time.now().clocks.shown;
        let news: Option<News> =
            When::of(now, |at| self.time.local(at)).and_then(|when| self.counter.takes(when));
        if let Some(news) = news {
            self.books.ask(Ask::News(Box::new(news)));
        }
    }

    /// Counts all that Windows has by now. Whether that was anything.
    fn reads(&mut self) -> bool {
        const HEADER: u32 = size_of::<RAWINPUTHEADER>() as u32;
        let (mut has_any, mut has_moved) = (false, false);
        let clocks = self.time.now().clocks;
        loop {
            let mut size = size_of_val(&self.buffer[..]) as u32;
            let from = self.buffer.as_mut_ptr();
            // SAFETY: the buffer is as long as said, and on the boundary for what comes into it.
            let count = unsafe { GetRawInputBuffer(Some(from.cast()), &mut size, HEADER) };
            if count == 0 || count == u32::MAX {
                break;
            }
            if !self.records || !self.is_here {
                continue;
            }
            if !has_any {
                has_any = true;
                let minute = clocks.shown.div_euclid(60_000);
                // What is there by now is of the minute before, and that may be of another hour or day.
                if self.first.is_some_and(|(_, of)| of != minute) {
                    self.passes();
                }
                if self.first.is_none() {
                    self.first = Some((clocks.on, minute));
                }
            }
            let mut at = from.cast::<RAWINPUT>();
            for _ in 0..count {
                // SAFETY: Windows has put so many of them there, each with its length, and the next on the boundary after it.
                unsafe {
                    has_moved |= hears(&mut self.counter, &*at, clocks.on);
                    let long = (*at).header.dwSize as usize;
                    at = at.byte_add(long.next_multiple_of(8));
                }
            }
        }
        if has_moved {
            self.moves();
        }
        if has_any {
            self.front.hears(clocks.on);
            self.missing.hears();
        }
        has_any
    }

    fn moves(&mut self) {
        if SCREENS.take() || self.screens.is_empty() {
            self.screens = screens();
            self.counter.lets_go_of_the_pointer();
        }
        let mut at = POINT::default();
        // SAFETY: the place outlives the call.
        if unsafe { GetCursorPos(&mut at) }.is_ok() {
            self.counter.moves((at.x, at.y), &self.screens);
        }
    }
}

/// Whether the tests want it otherwise than it is.
#[cfg(feature = "trial")]
fn is_refused_now(is: Deaf) -> bool {
    let wants = Deaf {
        keyboard: crate::trial::wants("no-keyboard"),
        mouse: crate::trial::wants("no-mouse"),
    };
    wants != is
}

#[cfg(not(feature = "trial"))]
fn is_refused_now(_: Deaf) -> bool {
    false
}

/// Whether the mouse moved.
///
/// # Safety
/// It is one that Windows has written, all of it.
unsafe fn hears(counter: &mut Counter, it: &RAWINPUT, on: i64) -> bool {
    match RID_DEVICE_INFO_TYPE(it.header.dwType) {
        RIM_TYPEKEYBOARD => {
            let key = it.data.keyboard;
            let has = |flag: u32| u32::from(key.Flags) & flag != 0;
            let raw = Raw {
                make: key.MakeCode,
                e0: has(RI_KEY_E0),
                e1: has(RI_KEY_E1),
                name: key.VKey,
            };
            let place = |name: u16| MapVirtualKeyW(name.into(), MAPVK_VK_TO_VSC_EX) as u16;
            let keyboard = it.header.hDevice.0 as isize;
            counter.key(keyboard, raw, !has(RI_KEY_BREAK), on, place);
            false
        }
        RIM_TYPEMOUSE => {
            let mouse = it.data.mouse;
            let of = mouse.Anonymous.Anonymous;
            let has = |flag: u32| u32::from(of.usButtonFlags) & flag != 0;
            for (flag, button) in [
                (RI_MOUSE_LEFT_BUTTON_DOWN, Count::Left),
                (RI_MOUSE_RIGHT_BUTTON_DOWN, Count::Right),
                (RI_MOUSE_MIDDLE_BUTTON_DOWN, Count::Middle),
                (RI_MOUSE_BUTTON_4_DOWN, Count::Back),
                (RI_MOUSE_BUTTON_5_DOWN, Count::Forward),
            ] {
                if has(flag) {
                    counter.clicks(button);
                }
            }
            for (flag, is_across) in [(RI_MOUSE_WHEEL, false), (RI_MOUSE_HWHEEL, true)] {
                if has(flag) {
                    counter.scrolls(of.usButtonData as i16, is_across);
                }
            }
            // One that says places instead of ways moved wherever it says that it is.
            let is_place = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0;
            is_place || mouse.lLastX != 0 || mouse.lLastY != 0
        }
        _ => false,
    }
}

/// What Windows knows them by.
const KEYBOARD: (u16, &str) = (6, "no-keyboard");
const MOUSE: (u16, &str) = (2, "no-mouse");

/// Has Windows send it to that window, whatever is in front, or not any more. Whether it does.
fn listen(of: &(u16, &str), to: Option<HWND>) -> bool {
    #[cfg(feature = "trial")]
    {
        if to.is_some() && crate::trial::wants(of.1) {
            listen(&(of.0, ""), None);
            return false;
        }
        // What the person at this computer does is in no test but those that want it.
        if to.is_some() && !crate::trial::wants("listens") {
            return true;
        }
    }
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: of.0,
        dwFlags: match to {
            Some(_) => RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            None => RIDEV_REMOVE,
        },
        hwndTarget: to.unwrap_or_default(),
    };
    // SAFETY: the structure outlives the call, and its length is said.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

/// All but the input, which is read many at a time.
fn pump() {
    let mut message = MSG::default();
    for (from, to) in [(0, WM_INPUT - 1), (WM_INPUT + 1, u32::MAX)] {
        // SAFETY: the place outlives the calls.
        unsafe {
            while PeekMessageW(&mut message, None, from, to, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

/// When something was last done, by the clock of `on`.
fn last_done(on: i64) -> i64 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its length and outlives the call.
    match unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        // It is the lower half of the other, or a moment later than that.
        true => on - i64::from((on as u32).wrapping_sub(info.dwTime) as i32).max(0),
        false => on,
    }
}

/// How much that process may do: one with less gets nothing of what is done in its windows. Otherwise what is known without the
/// number.
fn level_of(process: u32) -> Result<u32, Level> {
    // SAFETY: each handle is closed once, by what holds it.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)
            .map_err(|_| Level::Unknown)?;
        let process = system::Owned(process);
        let mut token = HANDLE::default();
        if let Err(why) = OpenProcessToken(process.0, TOKEN_QUERY, &mut token) {
            return Err(match why.code() == E_ACCESSDENIED {
                true => Level::Refused,
                false => Level::Unknown,
            });
        }
        system::level(&system::Owned(token)).ok_or(Level::Unknown)
    }
}

/// Whether what is done now is done at the desktop this runs at, and not where the person signs in or is asked for permission
/// (AS-REQ-319).
fn is_own_desktop() -> bool {
    let name = |of: HDESK| {
        let mut name = [0u16; 256];
        // SAFETY: the buffer is as long as said and outlives the call.
        unsafe {
            GetUserObjectInformationW(
                HANDLE(of.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                size_of_val(&name) as u32,
                None,
            )
        }
        .ok()
        .map(|()| name)
    };
    // SAFETY: the one that is opened is closed once, and the thread's own never.
    unsafe {
        let Ok(now) = OpenInputDesktop(Default::default(), false, DESKTOP_READOBJECTS) else {
            return false;
        };
        let now_name = name(now);
        let _ = CloseDesktop(now);
        let own = GetThreadDesktop(GetCurrentThreadId()).ok().and_then(name);
        now_name.is_some() && now_name == own
    }
}

/// Whether Windows says that the person's session is locked or somebody else's is there. Not where it does not say.
fn is_locked() -> bool {
    let mut of = PWSTR::null();
    let mut long = 0;
    // SAFETY: both outlive the call; what it gives is as long as it says, and is freed once.
    unsafe {
        let done = WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut of,
            &mut long,
        );
        if done.is_err() || of.is_null() {
            return false;
        }
        let info = of.0.cast::<WTSINFOEXW>();
        let is = long as usize >= size_of::<WTSINFOEXW>() && (*info).Level == 1 && {
            let of = (*info).Data.WTSInfoExLevel1;
            of.SessionState != WTSActive || of.SessionFlags == WTS_SESSIONSTATE_LOCK as i32
        };
        WTSFreeMemory(of.0.cast());
        is
    }
}

fn screens() -> Vec<Ground> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut x, mut y) = (96, 96);
        // SAFETY: `all` is the list below, which lives until the enumeration returns; the rest outlives its call, and the
        // context is deleted once.
        unsafe {
            if GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                let screen = CreateDCW(None, PCWSTR(info.szDevice.as_ptr()), None, None);
                let size = match screen.is_invalid() {
                    true => (0, 0),
                    false => (
                        GetDeviceCaps(Some(screen), HORZSIZE),
                        GetDeviceCaps(Some(screen), VERTSIZE),
                    ),
                };
                let _ = DeleteDC(screen);
                #[cfg(feature = "trial")]
                let size = if crate::trial::wants("no-size") {
                    (0, 0)
                } else {
                    size
                };
                let of = info.monitorInfo.rcMonitor;
                let edges = [of.left, of.top, of.right, of.bottom];
                (*(all.0 as *mut Vec<Ground>)).push(Ground::new(edges, size, f64::from(x) / 96.));
            }
        }
        TRUE
    }
    let mut all: Vec<Ground> = Vec::new();
    // SAFETY: the list outlives the call, and only `each` touches it meanwhile.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// A short rest, which Windows makes as short as it is only with such a timer.
struct Rest(Option<system::Owned>);

impl Rest {
    fn new() -> Rest {
        // SAFETY: what it gives is closed once, by what holds it.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        };
        Rest(timer.ok().map(system::Owned))
    }

    fn takes(&self) {
        // In tenths of microseconds, from now on.
        let time = -REST_MS * 10_000;
        let Some(timer) = &self.0 else {
            return std::thread::sleep(Duration::from_millis(REST_MS as u64));
        };
        // SAFETY: the timer is open, and the time outlives the call.
        unsafe {
            if SetWaitableTimer(timer.0, &time, 0, None, None, false).is_ok() {
                WaitForSingleObject(timer.0, 50);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(kind: RID_DEVICE_INFO_TYPE, data: RAWINPUT_0) -> RAWINPUT {
        let mut it = RAWINPUT::default();
        it.header.dwType = kind.0;
        it.data = data;
        it
    }

    fn key(make: u16, flags: u32) -> RAWINPUT {
        let keyboard = RAWKEYBOARD {
            MakeCode: make,
            Flags: flags as u16,
            VKey: 1,
            ..Default::default()
        };
        of(RIM_TYPEKEYBOARD, RAWINPUT_0 { keyboard })
    }

    fn mouse(buttons: u32, data: i16, by: (i32, i32)) -> RAWINPUT {
        let mut mouse = RAWMOUSE {
            lLastX: by.0,
            lLastY: by.1,
            ..Default::default()
        };
        mouse.Anonymous.Anonymous = RAWMOUSE_0_0 {
            usButtonFlags: buttons as u16,
            usButtonData: data as u16,
        };
        of(RIM_TYPEMOUSE, RAWINPUT_0 { mouse })
    }

    #[test]
    fn what_windows_sends_is_taken_for_what_it_is() {
        let mut counter = Counter::default();
        // SAFETY: each is whole.
        let mut hears = |it: RAWINPUT| unsafe { super::hears(&mut counter, &it, 0) };
        for (make, flags) in [(0x1E, 0), (0x1D, 0), (0x1D, RI_KEY_E0)] {
            assert!(!hears(key(make, flags)));
            assert!(!hears(key(make, flags | RI_KEY_BREAK)));
        }
        // Several buttons may be in one, and the mouse may move with it.
        let both = RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_BUTTON_5_DOWN;
        assert!(hears(mouse(both, 0, (1, 0))));
        let up = RI_MOUSE_LEFT_BUTTON_UP | RI_MOUSE_BUTTON_4_DOWN;
        assert!(!hears(mouse(up, 0, (0, 0))));
        assert!(!hears(mouse(RI_MOUSE_WHEEL, -120, (0, 0))));
        assert!(!hears(mouse(RI_MOUSE_HWHEEL, 30, (0, 0))));
        let when = When::of(0, |at| at).unwrap();
        let news = counter.takes(when).unwrap();
        let keys = news.keys.values().next().unwrap();
        assert_eq!(*keys, [(0x1E, 1), (0x1D, 1), (0xE01D, 1)].into());
        let expected = crate::stats::day::Counts::of(&[
            (Count::Keys, 3),
            (Count::Left, 1),
            (Count::Back, 1),
            (Count::Forward, 1),
            (Count::ScrollDown, 120),
            (Count::ScrollRight, 30),
        ]);
        assert_eq!(news.days.values().next().unwrap().whole(), expected);
    }

    #[test]
    fn what_a_program_may_do_is_asked() {
        let own = level_of(std::process::id());
        assert!(own.is_ok_and(|level| level >= 0x1000), "{own:?}");
        // The number of none, as they are all even.
        assert_eq!(level_of(3), Err(Level::Unknown));
    }
}

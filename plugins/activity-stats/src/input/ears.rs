//! Asks Windows for what is done with the keyboard and the mouse, on a thread of its own. Windows gives a copy of it: nothing
//! waits for this program, nothing is held back, and when it does not answer everything else goes on as it was (AS-REQ-323).
//! As long as nothing is recorded it is not asked for (AS-SAFE-08).
//!
//! What is counted is passed on with the time when it was done, and not when it is passed on: that may be another hour or day,
//! or nothing may be recorded any more by then.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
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
use crate::resident::book::{Time, Times};
use crate::stats::day::{Count, News};
use crate::stats::when::{Clocks, When};
use crate::system;

/// How often it is looked what is in front, of the second there is for it (AS-REQ-318, 319).
const LOOK: i64 = 500;
/// What was counted is passed on so long after the first of it, of the second until it is to be seen (AS-REQ-315).
const PASS: i64 = 250;
/// Between two tries to get what Windows refused (AS-REQ-321).
const AGAIN: i64 = 30_000;
/// After something was done it rests so long, as some mice say a thousand times a second and more that they moved.
const REST_MS: i64 = 4;
/// So long before a minute is over it is looked when each was done, and before a quarter of an hour. An hour or a day may be over
/// then, wherever the person is, and nothing is to be counted in the wrong one even when the computer hardly gets on.
const NEAR: i64 = 50;
const NEAR_HOUR: i64 = 2_000;
/// When more than that went by since the last look the computer slept.
const ASLEEP: i64 = 5_000;

/// So long the end of the program waits for what was counted last.
const LIMIT: Duration = Duration::from_millis(150);

const CLASS: PCWSTR = w!("ActivityStatsInput");
const WAKE: u32 = WM_APP + 1;

enum Order {
    Starts,
    /// At that moment.
    Stops(Times),
    /// What is to be done when all that was counted has been passed on.
    Then(Box<dyn FnOnce() + Send>),
}

/// What both sides know, also while the thread does not answer.
struct Shared {
    /// When it was asked to stop and has not done so yet. Each moment is taken while this is held, so what was read before
    /// somebody looked here was done before whatever comes into it next.
    stops: Mutex<VecDeque<Times>>,
    /// What was done since then, by what the computer shows, may not have been passed on. [`NEVER`] when it does not record.
    since: AtomicI64,
}

const NEVER: i64 = i64::MAX;

impl Shared {
    fn new() -> Arc<Shared> {
        Arc::new(Shared {
            stops: Mutex::default(),
            since: AtomicI64::new(NEVER),
        })
    }

    fn stops(&self) -> MutexGuard<'_, VecDeque<Times>> {
        // The numbers are as they should be, whatever went wrong while somebody had them.
        self.stops.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The way to the thread.
#[derive(Clone)]
pub struct Ears {
    orders: Sender<Order>,
    shared: Arc<Shared>,
    now: Arc<dyn Fn() -> Times + Send + Sync>,
    thread: u32,
}

impl Ears {
    /// What is counted goes to `pass` with the time when it was, and `tell` hears which of the two Windows refuses.
    pub fn start(
        time: impl Time + Clone + Send + Sync + 'static,
        pass: impl Fn(News, Times) + Send + 'static,
        tell: impl Fn(Deaf) + Send + 'static,
    ) -> Ears {
        let (to, orders) = channel();
        let (is_there, thread) = channel();
        let shared = Shared::new();
        let (own, clock) = (shared.clone(), time.clone());
        std::thread::spawn(move || {
            // The places of the pointer are to be those of the screens, whatever the size of the text on them.
            // SAFETY: a call by value.
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            let (pass, tell) = (Box::new(pass), Box::new(tell));
            let mut thread = Thread::new(time, Windows::new(), orders, own, pass, tell);
            thread.window = Window::new();
            // From the first time it looks for messages it can be woken by them, with a window and without.
            pump();
            // SAFETY: a call without anything.
            let _ = is_there.send(unsafe { GetCurrentThreadId() });
            // Until nobody can ask anything of it any more. When it breaks down it says so and begins anew.
            while catch_unwind(AssertUnwindSafe(|| thread.goes_on())).is_err() {
                thread.broke();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        // What is asked earlier would wake nobody.
        Ears {
            orders: to,
            shared,
            now: Arc::new(move || clock.now()),
            thread: thread.recv().unwrap_or_default(),
        }
    }

    pub fn starts(&self) {
        self.orders(Order::Starts);
    }

    /// From the moment this gives nothing is counted any more, and all that was done before. Nobody waits for the thread: what
    /// it has counted until then it passes on, however late that is.
    pub fn stops(&self) -> Times {
        let mut stops = self.shared.stops();
        let at = (self.now)();
        stops.push_back(at);
        self.orders(Order::Stops(at));
        at
    }

    /// Does that on the thread, after all that was counted until now was passed on. False when there is no such thread any
    /// more, and then it is not done.
    pub fn then(&self, what: impl FnOnce() + Send + 'static) -> bool {
        self.orders(Order::Then(Box::new(what)))
    }

    /// Passes on all that was counted, for somebody who cannot wait for long. When that is not done by then, since when
    /// something may not have been passed on, by what the computer shows.
    pub fn finish(&self) -> Option<i64> {
        let (done, is_done) = channel();
        self.then(move || {
            let _ = done.send(());
        });
        match is_done.recv_timeout(LIMIT) {
            Ok(()) => None,
            Err(_) => Some(self.shared.since.load(Ordering::SeqCst)).filter(|s| *s != NEVER),
        }
    }

    /// Whether there is anybody to do it.
    fn orders(&self, order: Order) -> bool {
        let is_sent = self.orders.send(order).is_ok();
        if is_sent {
            // SAFETY: a message without pointers. The thread is there as long as an order can be sent.
            let _ = unsafe { PostThreadMessageW(self.thread, WAKE, WPARAM(0), LPARAM(0)) };
        }
        is_sent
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
        WM_CLOSE => {}
        // SAFETY: passed on as it came.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// What Windows has for it. The tests have something else.
trait Desk {
    /// All that was done and not read yet, one after the other.
    fn reads(&mut self) -> Vec<RAWINPUT>;
    /// The same of what was done until `now`, with when that was, in milliseconds since the computer is on.
    fn reads_with_times(&mut self, now: i64) -> Vec<(i64, RAWINPUT)>;
    /// When something was last done, whether it was read or not.
    fn last_done(&self, now: i64) -> i64;
    /// Where the pointer is.
    fn pointer(&self) -> Option<(i32, i32)>;
    /// See [`is_own_desktop`].
    fn is_own(&self) -> bool;
}

struct Windows(Vec<u64>);

const HEADER: u32 = size_of::<RAWINPUTHEADER>() as u32;

impl Windows {
    fn new() -> Windows {
        Windows(vec![0; 8 * 1024])
    }
}

impl Desk for Windows {
    fn reads(&mut self) -> Vec<RAWINPUT> {
        let mut all = Vec::new();
        loop {
            // Each is copied as if it was the longest, which is not to go beyond the end.
            let mut size = (size_of_val(&self.0[..]) - size_of::<RAWINPUT>()) as u32;
            let from = self.0.as_mut_ptr();
            // SAFETY: the buffer is longer than said, and on the boundary for what comes into it.
            let count = unsafe { GetRawInputBuffer(Some(from.cast()), &mut size, HEADER) };
            if count == 0 || count == u32::MAX {
                return all;
            }
            let mut at = from.cast::<RAWINPUT>();
            for _ in 0..count {
                // SAFETY: Windows has put so many of them there, each with its length, and the next on the boundary after it.
                unsafe {
                    all.push(*at);
                    let long = (*at).header.dwSize as usize;
                    at = at.byte_add(long.next_multiple_of(8));
                }
            }
        }
    }

    /// One by one, as many at a time come without the time. Windows takes a tenth of a millisecond for each, and other programs
    /// have to wait for some of that: this is not for what is done all the time (AS-REQ-322, 323).
    fn reads_with_times(&mut self, now: i64) -> Vec<(i64, RAWINPUT)> {
        let mut all = Vec::new();
        let mut message = MSG::default();
        // SAFETY: the places outlive the calls, and their length is said. What the message brings is let go of by Windows when
        // it is dispatched.
        unsafe {
            while PeekMessageW(&mut message, None, WM_INPUT, WM_INPUT, PM_REMOVE).as_bool() {
                let mut it = RAWINPUT::default();
                let mut size = size_of::<RAWINPUT>() as u32;
                let of = HRAWINPUT(message.lParam.0 as _);
                let to = Some((&raw mut it).cast());
                let long = GetRawInputData(of, RID_INPUT, to, &mut size, HEADER);
                DispatchMessageW(&message);
                if long != u32::MAX && long > 0 {
                    all.push((since_on(now, message.time), it));
                }
                // As much may be done meanwhile as is read.
                if (message.time.wrapping_sub(now as u32) as i32) > 0 {
                    break;
                }
            }
        }
        all
    }

    fn last_done(&self, now: i64) -> i64 {
        last_done(now)
    }

    fn pointer(&self) -> Option<(i32, i32)> {
        let mut at = POINT::default();
        // SAFETY: the place outlives the call.
        unsafe { GetCursorPos(&mut at) }.ok()?;
        Some((at.x, at.y))
    }

    fn is_own(&self) -> bool {
        is_own_desktop()
    }
}

/// What was counted and not passed on yet.
#[derive(Clone, Copy)]
struct Batch {
    /// When the first of it was.
    since: Clocks,
    /// When the last of it was.
    at: Times,
    /// The minute all of it belongs to. None where the clock shows no such time.
    when: Option<When>,
}

struct Thread<T, D> {
    window: Option<Window>,
    time: T,
    desk: D,
    pass: Box<dyn Fn(News, Times)>,
    tell: Box<dyn Fn(Deaf)>,
    orders: Receiver<Order>,
    shared: Arc<Shared>,
    /// While it stops, when it was to.
    end: Option<Times>,
    /// What was done before is in the batch, or passed on.
    read: Clocks,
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
    batch: Option<Batch>,
    /// The window in front, its process, and what that may do.
    level: (isize, u32, Level),
    /// What this one may do.
    own: u32,
    rest: Rest,
}

impl<T: Time, D: Desk> Thread<T, D> {
    fn new(
        time: T,
        desk: D,
        orders: Receiver<Order>,
        shared: Arc<Shared>,
        pass: Box<dyn Fn(News, Times)>,
        tell: Box<dyn Fn(Deaf)>,
    ) -> Self {
        Thread {
            window: None,
            time,
            desk,
            pass,
            tell,
            orders,
            shared,
            end: None,
            read: Clocks { shown: 0, on: 0 },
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
            batch: None,
            level: (0, 0, Level::Usual),
            own: level_of(std::process::id()).unwrap_or(u32::MAX),
            rest: Rest::new(),
        }
    }

    fn goes_on(&mut self) {
        loop {
            self.waits();
            // Otherwise the mark that there is something new may stay, and then no wait would last. What comes after this sets
            // it again.
            // SAFETY: a call by value.
            let marks = unsafe { GetQueueStatus(QS_ALLINPUT) };
            pump();
            loop {
                match self.orders.try_recv() {
                    Ok(order) => self.does(order),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            if self.records {
                let has_input = (marks | marks >> 16) & QS_RAWINPUT.0 != 0;
                self.turns(has_input);
                if has_input {
                    self.rest.takes();
                }
            }
        }
    }

    /// Counts what there is, and looks around when that is due.
    fn turns(&mut self, has_input: bool) {
        // What was done here before the person went away is counted. When they come back that has to be known first.
        let was_here = self.is_here;
        if was_here {
            self.reads();
        } else if !has_input {
            self.read = self.time.now().clocks;
        }
        GONE.with_borrow_mut(|gone| gone.drain(..).for_each(|k| self.counter.is_gone(k)));
        let on = self.time.now().clocks.on;
        if LOOKS.take() || on >= self.looked + LOOK || has_input && !was_here {
            self.looks();
        }
        // Otherwise what came since then waits for the next look.
        if !was_here && (has_input || self.is_here) {
            self.reads();
        }
        if self.batch.is_some_and(|b| on >= b.since.on + PASS) {
            self.passes();
        }
        self.notes();
    }

    /// For whoever gets no answer.
    fn notes(&self) {
        let since = match self.batch {
            _ if !self.records => NEVER,
            Some(batch) => batch.since.shown,
            None => self.read.shown,
        };
        self.shared.since.store(since, Ordering::SeqCst);
    }

    /// Until there is something to be done.
    fn waits(&self) {
        let limit = match self.records {
            true => {
                let on = self.time.now().clocks.on;
                let pass = self.batch.map_or(i64::MAX, |b| b.since.on + PASS);
                (pass.min(self.looked + LOOK) - on).clamp(0, LOOK) as u32
            }
            false => INFINITE,
        };
        // SAFETY: a call by value.
        unsafe { MsgWaitForMultipleObjectsEx(None, limit, QS_ALLINPUT, Default::default()) };
    }

    fn does(&mut self, order: Order) {
        match order {
            Order::Starts if !self.records => {
                self.desk.reads();
                (self.records, self.read) = (true, self.time.now().clocks);
                self.begins_anew();
                // Whoever hears of it forgot it when it ended.
                self.told = None;
                self.asks();
                self.looks();
            }
            Order::Starts => {}
            Order::Stops(at) => {
                // That it is over stays so whatever goes wrong next.
                let was = std::mem::take(&mut self.records);
                self.shared.stops().pop_front();
                if was {
                    self.end = Some(at);
                    self.stops();
                    self.end = None;
                }
            }
            Order::Then(what) => {
                if self.records {
                    self.turns(false);
                    self.looks();
                    self.passes();
                }
                what();
            }
        }
        self.notes();
    }

    /// This may be long after it was asked to.
    fn stops(&mut self) {
        if !self.is_here {
            // They may have come back since.
            self.looks();
        }
        self.reads();
        self.passes();
        self.begins_anew();
        self.asks_no_more();
        self.refused = Deaf::default();
        self.desk.reads();
    }

    /// Nothing is known of what it was at. It asks Windows again when that is due.
    fn broke(&mut self) {
        self.begins_anew();
        self.end = None;
        if self.records {
            (self.refused, self.tried) = (Deaf::BOTH, self.time.now().clocks.on);
            self.says();
        } else {
            self.asks_no_more();
        }
    }

    fn asks_no_more(&self) {
        listen(&KEYBOARD, None);
        listen(&MOUSE, None);
    }

    fn begins_anew(&mut self) {
        self.counter.lets_go();
        self.missing.stops();
        (self.front, self.was) = (Front::default(), Hears::Yes);
    }

    /// Has Windows send both from now on.
    fn asks(&mut self) {
        self.tried = self.time.now().clocks.on;
        let window = self.has_window();
        let refuses = |of: &(u16, &str)| !window.is_some_and(|w| listen(of, Some(w)));
        self.refused = Deaf {
            keyboard: refuses(&KEYBOARD),
            mouse: refuses(&MOUSE),
        };
        self.says();
    }

    /// What could not be made before may be made now.
    fn has_window(&mut self) -> Option<HWND> {
        self.window = self.window.take().or_else(Window::new);
        self.window.as_ref().map(|w| w.0)
    }

    fn says(&mut self) {
        if self.told.replace(self.refused) != Some(self.refused) {
            (self.tell)(self.refused);
        }
    }

    /// What is in front, whether anybody is there, and what is missing of the last time.
    fn looks(&mut self) {
        let now = self.time.now();
        let clocks = now.clocks;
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
        let is_here = !self.is_locked && self.desk.is_own();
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
        let front = (is, self.front.is_new());
        if let Some(news) = self.missing.goes(clocks, self.refused, front, local) {
            (self.pass)(news, now);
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

    /// Passes on what was counted, as of when it was.
    fn passes(&mut self) {
        let Some(batch) = self.batch.take() else {
            return;
        };
        if let Some(news) = batch.when.and_then(|when| self.counter.takes(when)) {
            (self.pass)(news, batch.at);
        }
    }

    /// What is counted next was done then.
    fn belongs(&mut self, at: Times) {
        let of = |at: Times| at.clocks.shown.div_euclid(60_000);
        let is_same = |b: &Batch| of(b.at) == of(at);
        let when = match self.batch.filter(is_same) {
            Some(batch) => batch.when,
            None => When::of(at.clocks.shown, |at| self.time.local(at)),
        };
        // What is there by now is of another minute, and that may be of another hour or day.
        if self.batch.is_some_and(|b| b.when != when) {
            self.passes();
        }
        let since = self.batch.map_or(at.clocks, |b| b.since);
        self.batch = Some(Batch { since, at, when });
    }

    /// When it is to stop, if somebody has asked that.
    fn is_to_end(&self) -> Option<Times> {
        self.end.or_else(|| self.shared.stops().front().copied())
    }

    /// Counts all that there is by now. When it is to stop each that was done before that is counted, and none that was done
    /// after (AS-SAFE-08), however late this is.
    fn reads(&mut self) {
        let now = self.time.now();
        let minute = |of: Clocks| of.shown.div_euclid(60_000);
        let is_near = |end: i64, near: i64| now.clocks.shown.rem_euclid(end) >= end - near;
        let is_soon_over = is_near(60_000, NEAR) || is_near(15 * 60_000, NEAR_HOUR);
        // Only then it matters when each was done.
        let (all, end) = if self.is_to_end().is_some()
            || is_soon_over
            || minute(self.read) != minute(now.clocks)
        {
            let all = self.desk.reads_with_times(now.clocks.on);
            // It may have been asked to stop meanwhile.
            (all, self.is_to_end())
        } else {
            let all = self.desk.reads();
            let read = self.time.now().clocks;
            // Who asks it to stop after this does so after all of that.
            if self.is_to_end().is_some_and(|end| end.clocks.on <= read.on) {
                // Some of it may be from after that, and nobody can tell which.
                return;
            }
            // When another minute has begun it was stuck in the middle of that. All of it is from before if the last that was
            // done is. Otherwise nobody can tell what is, and it is of the time when it was read.
            let last = self.desk.last_done(read.on);
            let shown = read.shown - (read.on - last);
            let is_before = shown.div_euclid(60_000) <= minute(now.clocks);
            let on = if is_before { now.clocks.on } else { read.on };
            (all.into_iter().map(|it| (on, it)).collect(), None)
        };
        self.read = now.clocks;
        let Some((last, _)) = all.last().copied().filter(|_| self.is_here) else {
            return;
        };
        let is_mouse = |(_, it): &(i64, RAWINPUT)| it.header.dwType == RIM_TYPEMOUSE.0;
        let pointer = all.iter().any(is_mouse).then(|| self.desk.pointer());
        // The clock may have been set since it was asked to.
        let by = end.unwrap_or(now);
        let mut has_moved = false;
        for (on, it) in all {
            // Of what was done in the same moment nobody knows whether it was before.
            if end.is_some_and(|end| on >= end.clocks.on) {
                continue;
            }
            let ago = by.clocks.on - on;
            let (shown, awake) = (by.clocks.shown - ago, by.awake - ago);
            self.belongs(Times {
                clocks: Clocks { shown, on },
                awake,
            });
            // SAFETY: it is whole, as it comes from there.
            has_moved |= unsafe { hears(&mut self.counter, &it, on) };
        }
        // Where the pointer was when it was to stop nobody knows any more.
        let is_known = has_moved && self.is_to_end().is_none();
        if let Some(pointer) = pointer.flatten().filter(|_| is_known) {
            self.moves(pointer);
        }
        self.front.hears(last);
        self.missing.hears();
    }

    fn moves(&mut self, to: (i32, i32)) {
        if SCREENS.take() || self.screens.is_empty() {
            self.screens = screens();
            self.counter.lets_go_of_the_pointer();
        }
        self.counter.moves(to, &self.screens);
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
        true => since_on(on, info.dwTime),
        false => on,
    }
}

/// The same moment by the clock of `now`, of which Windows gives only the lower half.
fn since_on(now: i64, time: u32) -> i64 {
    // It may be a moment later than that.
    now - i64::from((now as u32).wrapping_sub(time) as i32).max(0)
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
    use std::rc::Rc;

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

    #[derive(Clone, Default)]
    struct Clock(Rc<Cell<i64>>, Rc<Cell<i64>>);

    /// A tenth of a second before midnight, where the person is.
    const START: i64 = 20_001 * 24 * 60 * 60_000 - 100;

    impl Time for Clock {
        fn now(&self) -> Times {
            let on = self.0.get();
            let (shown, on) = (START + on + self.1.get(), 1_000_000 + on);
            Times {
                clocks: Clocks { shown, on },
                awake: on,
            }
        }

        fn local(&self, at: i64) -> i64 {
            at
        }
    }

    type Once = Box<dyn FnOnce()>;

    /// What is done and when, and whether it is done here.
    #[derive(Clone, Default)]
    struct Fake {
        clock: Clock,
        all: Rc<RefCell<Vec<(i64, RAWINPUT)>>>,
        is_own: Rc<Cell<bool>>,
        /// When something was last done.
        last: Rc<Cell<Option<i64>>>,
        /// Done once, while it reads.
        meanwhile: Rc<RefCell<Option<Once>>>,
    }

    impl Desk for Fake {
        fn reads(&mut self) -> Vec<RAWINPUT> {
            let all = self.all.take();
            if let Some(what) = self.meanwhile.take() {
                what();
            }
            all.into_iter().map(|(_, it)| it).collect()
        }

        fn reads_with_times(&mut self, _: i64) -> Vec<(i64, RAWINPUT)> {
            if let Some(what) = self.meanwhile.take() {
                what();
            }
            self.all.take()
        }

        fn last_done(&self, now: i64) -> i64 {
            self.last.get().unwrap_or(now)
        }

        fn pointer(&self) -> Option<(i32, i32)> {
            None
        }

        fn is_own(&self) -> bool {
            self.is_own.get()
        }
    }

    type Passed = Rc<RefCell<Vec<(News, Times)>>>;

    struct Trial {
        thread: Thread<Clock, Fake>,
        clock: Clock,
        desk: Fake,
        passed: Passed,
    }

    impl Trial {
        /// As if it was asked to record, but without asking Windows for anything.
        fn new() -> Trial {
            let (clock, passed) = (Clock::default(), Passed::default());
            let desk = Fake {
                clock: clock.clone(),
                ..Fake::default()
            };
            desk.is_own.set(true);
            let to = passed.clone();
            let pass = Box::new(move |news, at| to.borrow_mut().push((news, at)));
            let shared = Shared::new();
            let (own, orders, tell) = (clock.clone(), channel().1, Box::new(|_| ()));
            let mut thread = Thread::new(own, desk.clone(), orders, shared, pass, tell);
            thread.records = true;
            thread.read = clock.now().clocks;
            thread.looks();
            Trial {
                thread,
                clock,
                desk,
                passed,
            }
        }

        /// Five seconds before that, when it reads many at a time.
        fn long_before() -> Trial {
            let mut trial = Trial::new();
            trial.clock.1.set(-5_000);
            trial.thread.read = trial.clock.now().clocks;
            trial
        }

        fn goes(&self, by: i64) {
            self.clock.0.set(self.clock.0.get() + by);
        }

        fn presses(&self) {
            let on = self.desk.clock.now().clocks.on;
            let all = [key(0x1E, 0), key(0x1E, RI_KEY_BREAK)];
            self.desk.all.borrow_mut().extend(all.map(|it| (on, it)));
        }

        /// How many keys of which day, and when the last of them was.
        fn passed(&self) -> Vec<(i32, u64, i64)> {
            let all = self.passed.borrow_mut().split_off(0);
            let of = |(news, at): (News, Times)| {
                let (day, of) = news.days.first_key_value().unwrap();
                let at = at.clocks.shown - START;
                (day.0 - 20_000, of.whole().get(Count::Keys), at)
            };
            all.into_iter().map(of).collect()
        }

        fn is_asked_to_stop(&self) {
            self.thread.shared.stops().push_back(self.clock.now());
        }

        fn stops(&mut self) {
            let at = self.thread.shared.stops()[0];
            self.thread.does(Order::Stops(at));
        }

        /// What it says to somebody who gets no answer, from the beginning.
        fn since(&self) -> Option<i64> {
            let since = self.thread.shared.since.load(Ordering::SeqCst);
            (since != NEVER).then_some(since - START)
        }
    }

    #[test]
    fn what_was_counted_is_of_when_it_was() {
        let mut trial = Trial::new();
        trial.presses();
        trial.thread.turns(true);
        assert_eq!(trial.passed(), []);
        // Nothing came since, and it is passed on only the next day.
        trial.goes(PASS);
        trial.thread.turns(false);
        assert_eq!(trial.passed(), [(0, 1, 0)]);

        let mut trial = Trial::new();
        trial.presses();
        trial.thread.turns(true);
        trial.goes(150);
        trial.presses();
        trial.presses();
        trial.thread.turns(true);
        assert_eq!(trial.passed(), [(0, 1, 0)]);
        trial.thread.does(Order::Then(Box::new(|| ())));
        assert_eq!(trial.passed(), [(1, 2, 150)]);
    }

    #[test]
    fn what_is_done_as_soon_as_somebody_is_back_is_counted() {
        let mut trial = Trial::new();
        trial.desk.is_own.set(false);
        trial.goes(LOOK);
        // That was before they went away.
        trial.presses();
        trial.thread.turns(true);
        assert!(!trial.thread.is_here);
        trial.goes(PASS);
        // And that is done somewhere else.
        trial.presses();
        trial.thread.turns(true);
        assert_eq!(trial.passed(), [(1, 1, LOOK)]);
        // It came after it was looked whether there is something.
        trial.desk.is_own.set(true);
        trial.goes(1);
        trial.presses();
        trial.thread.turns(false);
        assert!(!trial.thread.is_here);
        trial.thread.turns(true);
        assert!(trial.thread.is_here);
        trial.goes(PASS);
        trial.thread.turns(false);
        assert_eq!(trial.passed(), [(1, 1, LOOK + PASS + 1)]);
    }

    /// However long it takes until it hears that it is to stop: all that was done before is counted, as of when it was, and
    /// nothing that was done after (AS-SAFE-08).
    #[test]
    fn what_is_done_after_it_is_to_stop_is_not_counted() {
        for (later, turns) in [(0, 0), (0, 1), (10 * 60_000, 0), (10 * 60_000, 1)] {
            let mut trial = Trial::new();
            trial.presses();
            trial.thread.turns(true);
            // Nobody reads these, and one is of the next day.
            trial.goes(50);
            trial.presses();
            trial.goes(100);
            trial.presses();
            trial.goes(30);
            trial.is_asked_to_stop();
            trial.presses();
            trial.goes(later);
            trial.presses();
            // And somebody sets the clock.
            trial.clock.1.set(60 * 60_000);
            (0..turns).for_each(|_| trial.thread.turns(true));
            trial.stops();
            assert_eq!(trial.passed(), [(0, 2, 50), (1, 1, 150)]);
            assert!(!trial.thread.records && trial.thread.counter.is_empty());
            assert!(trial.desk.all.borrow().is_empty());
            assert_eq!(trial.since(), None);
        }
    }

    /// The thread is stuck for a second. Whoever asks it to stop, and to have all saved, does not wait for it. When it goes on
    /// what was counted is passed on first, with a time before the end, and only then it is asked to save that.
    #[test]
    fn what_is_asked_while_it_is_stuck_is_done_in_its_order() {
        let mut trial = Trial::new();
        let (to, orders) = channel();
        trial.thread.orders = orders;
        trial.presses();
        trial.thread.turns(true);
        trial.goes(20);
        let now = trial.clock.now();
        let ears = Ears {
            orders: to,
            shared: trial.thread.shared.clone(),
            now: Arc::new(move || now),
            thread: 0,
        };
        let end = ears.stops();
        assert_eq!(end, now);
        let (saves, is_saved) = channel();
        assert!(ears.then(move || saves.send(()).unwrap()));
        // Who cannot wait for it knows what may be missing.
        assert_eq!(ears.finish(), Some(START));
        assert!(is_saved.try_recv().is_err() && trial.passed.borrow().is_empty());
        trial.goes(1_000);
        trial.presses();
        while let Ok(order) = trial.thread.orders.try_recv() {
            let is_last = matches!(order, Order::Then(_));
            trial.thread.does(order);
            let passed = trial.passed.borrow();
            assert!(passed.len() == 1 && passed[0].1.clocks.on < end.clocks.on);
            assert_eq!(is_saved.try_recv().is_ok(), is_last);
            if is_last {
                break;
            }
        }
        assert_eq!(trial.passed(), [(0, 1, 0)]);
    }

    /// It is asked to stop while it reads many at a time. As long as somebody can tell that all of it was done before that it
    /// is counted.
    #[test]
    fn what_is_read_while_it_is_asked_to_stop_is_not_mixed_up() {
        for (takes, many) in [(0, 0), (5, 0), (-1, 1)] {
            let mut trial = Trial::long_before();
            trial.goes(10);
            trial.presses();
            let (clock, shared) = (trial.clock.clone(), trial.thread.shared.clone());
            let what = move || {
                let mut at = clock.now();
                at.clocks.on -= takes.min(0);
                shared.stops().push_back(at);
                clock.0.set(clock.0.get() + takes.max(0));
            };
            *trial.desk.meanwhile.borrow_mut() = Some(Box::new(what));
            trial.thread.turns(true);
            trial.stops();
            assert_eq!(trial.passed(), [(0, 1, 10 - 5_000)][..many], "{takes}");
        }
    }

    /// The same while it reads one by one.
    #[test]
    fn what_is_done_after_it_is_asked_to_stop_is_told_apart() {
        let mut trial = Trial::new();
        trial.goes(60);
        trial.presses();
        let (clock, shared, all) = (
            trial.clock.clone(),
            trial.thread.shared.clone(),
            trial.desk.all.clone(),
        );
        let what = move || {
            clock.0.set(clock.0.get() + 5);
            shared.stops().push_back(clock.now());
            let on = clock.now().clocks.on + 1;
            all.borrow_mut().push((on, key(0x30, 0)));
        };
        *trial.desk.meanwhile.borrow_mut() = Some(Box::new(what));
        trial.thread.turns(true);
        trial.stops();
        assert_eq!(trial.passed(), [(0, 1, 60)]);
    }

    /// It began to read on one day, and was stuck in the middle of that until the next.
    #[test]
    fn what_takes_until_the_next_day_is_of_when_it_was() {
        for (later, day) in [(0, 0), (1_000, 1)] {
            let mut trial = Trial::long_before();
            trial.goes(10);
            trial.presses();
            let last = trial.clock.now().clocks.on + later * 6;
            trial.desk.last.set(Some(last));
            let clock = trial.clock.clone();
            let what = move || clock.0.set(clock.0.get() + 6_000);
            *trial.desk.meanwhile.borrow_mut() = Some(Box::new(what));
            trial.thread.turns(true);
            trial.goes(PASS);
            trial.thread.turns(false);
            let passed = trial.passed();
            assert_eq!((passed.len(), passed[0].0, passed[0].1), (1, day, 1));
        }
    }

    /// It was stuck from one day to the next. What was done meanwhile is of when it was, and not of when it is read.
    #[test]
    fn what_is_read_late_is_of_when_it_was() {
        let mut trial = Trial::new();
        trial.goes(50);
        trial.presses();
        trial.goes(100);
        trial.presses();
        trial.goes(2 * 60_000);
        trial.thread.turns(true);
        trial.goes(PASS);
        trial.thread.turns(false);
        assert_eq!(trial.passed(), [(0, 1, 50), (1, 1, 150)]);
    }

    /// AS-EDGE-203: what may be lost when it does not answer any more.
    #[test]
    fn it_is_known_since_when_something_is_not_passed_on() {
        let mut trial = Trial::new();
        trial.goes(10);
        trial.thread.turns(false);
        assert_eq!(trial.since(), Some(10));
        trial.presses();
        trial.thread.turns(true);
        trial.goes(20);
        trial.presses();
        trial.thread.turns(true);
        assert_eq!(trial.since(), Some(10));
        trial.goes(PASS);
        trial.thread.turns(false);
        assert_eq!(trial.since(), Some(30 + PASS));
        // It is to stop and has not yet, and there is something from before.
        trial.goes(10);
        trial.presses();
        trial.goes(10);
        trial.is_asked_to_stop();
        trial.goes(100);
        trial.thread.turns(true);
        assert_eq!(trial.since(), Some(40 + PASS));
        trial.stops();
        assert_eq!(trial.since(), None);
    }

    #[test]
    fn a_window_that_could_not_be_made_is_made_later() {
        let mut trial = Trial::new();
        assert!(trial.thread.window.is_none());
        let first = trial.thread.has_window().unwrap();
        assert_eq!(trial.thread.has_window(), Some(first));
    }

    /// It rests until it is asked something, and is woken by that.
    #[test]
    fn it_answers() {
        let ears = Ears::start(Real, |_, _| (), |_| ());
        let is_done = |ears: &Ears| {
            let (to, done) = channel();
            assert!(ears.then(move || to.send(()).unwrap()));
            done.recv_timeout(Duration::from_secs(10)).is_ok()
        };
        assert!(is_done(&ears) && is_done(&ears));
        // Nothing is recorded, and so nothing is missing either.
        assert_eq!(ears.finish(), None);
        // Somebody who asks it when it is not there any more hears of that, and what may be missing.
        let ears = Ears {
            orders: channel().0,
            ..ears
        };
        ears.shared.since.store(START, Ordering::SeqCst);
        assert!(!ears.then(|| ()));
        assert_eq!(ears.finish(), Some(START));
    }

    #[derive(Clone)]
    struct Real;

    impl Time for Real {
        fn now(&self) -> Times {
            let (on, awake) = system::on_and_awake();
            let shown = crate::time::now();
            Times {
                clocks: Clocks { shown, on },
                awake,
            }
        }

        fn local(&self, at: i64) -> i64 {
            at
        }
    }

    #[test]
    fn what_a_program_may_do_is_asked() {
        let own = level_of(std::process::id());
        assert!(own.is_ok_and(|level| level >= 0x1000), "{own:?}");
        // The number of none, as they are all even.
        assert_eq!(level_of(3), Err(Level::Unknown));
    }
}

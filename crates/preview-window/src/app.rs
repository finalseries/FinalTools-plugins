//! All the windows, on one thread: hears what is asked for, what the readers say and what the person does, asks the [`Desk`]
//! what is to be seen, and has the [`Pane`]s show it.
//!
//! Windows calls the procedures of the windows also from loops of its own, as while a window is moved. So nothing is done in
//! them: they write down what happened, and the hub, a window that nobody sees, has it done one after another.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use lang::{tr, trf};
use safe_read::location::{visible, Location};
use safe_read::{Action, Config, Previewer, State, View, Why};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification, HPOWERNOTIFY,
};
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::Threading::{
    CancelWaitableTimer, CreateWaitableTimerExW, SetWaitableTimer,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::body::{self, Address, Did, Go, Hand, Make, Menu, Motion, Slide, OWN};
use crate::canvas::Tools;
use crate::card::brief;
use crate::desk::{Desk, Effect, Id, Load, Rules, Subject, Window, BESIDE, FIRST, MOST};
use crate::keys::{self, Does, Focus, Key, Layers};
use crate::kinds::Kind;
use crate::look::{Look, DARK, LIGHT};
use crate::open::{self, Came, How};
use crate::pane::{self, Away, Button, Event, Pane, Text, Turn, WAKE};
use crate::place;
use crate::system::{self, Screen};

/// To the windows.
#[derive(Clone, Debug)]
pub enum Order {
    /// What is set, from now on.
    Rules(Rules),
    /// Only to be answered with [`Said::Here`] and the same number: who has waited long for something else hears whether this
    /// thread hangs.
    Ask(u64),
    /// Shows this in the preview that follows the selection.
    Show {
        subject: Subject,
        /// How many are selected.
        total: u32,
        /// The window it is selected in; 0 if it is in none.
        window: isize,
        /// Where its icon is, on the desktop.
        spot: Option<(i32, i32)>,
        /// When the person asked for a preview, as `GetTickCount` counts. Without it none is opened.
        pressed: Option<u32>,
    },
    Total(u32),
    /// Closes the preview that follows the selection.
    Close,
    /// Shows this in the window beside the results of FinalTools, which is made at the first of these. It has nothing to do with
    /// the preview that follows the selection, nor with those that are pinned.
    Beside {
        number: u32,
        /// Whether FinalTools is dark, which need not be as Windows is.
        dark: bool,
        subject: Subject,
    },
    /// Nothing is to be seen there any more. The window itself may stay for the next.
    BesideOver,
}

/// From them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// After the [`Order::Ask`] with this number.
    Here(u64),
    /// None follows the selection any more: the person closed it, or pinned it.
    Left,
    /// There are none, after so many orders.
    Empty(u64),
    /// The person likes this of a format so from now on.
    Like(String, i64),
    /// The window beside the results shows something of the subject with this number. Once for each, when it is drawn; not of
    /// those after which another was asked for.
    Beside { number: u32, window: isize },
    /// There is no window for it, and why.
    NotBeside { number: u32, trouble: String },
}

/// Why there is no window beside the results. What Windows said of it is in Windows' language.
enum Unseen {
    Window(String),
    Reading(String),
}

impl Unseen {
    fn text(&self) -> String {
        match self {
            Unseen::Window(why) => {
                trf!("无法显示预览：{why}", "Couldn’t show the preview: {why}")
            }
            Unseen::Reading(why) => trf!("无法读取文件：{why}", "Couldn’t read the file: {why}"),
        }
    }
}

pub struct Setup {
    /// How a file is read.
    pub config: Config,
    pub make: Make,
    /// The program that calls [`open::run`], and the argument it is started with to do so.
    pub opener: PathBuf,
    pub open: &'static str,
    pub said: Box<dyn FnMut(Said)>,
}

enum Word {
    Order(Order),
    View(Load, View),
    Opened(Id, How, Came),
    /// An address was given to a program, or not: the how manieth that was.
    Led(Id, u64, bool, Came),
    End,
}

/// To the thread with the windows, from any other.
#[derive(Clone)]
pub struct Remote {
    words: Sender<Word>,
    hub: isize,
}

impl Remote {
    pub fn tell(&self, order: Order) {
        self.send(Word::Order(order));
    }

    /// Closes all, and [`Windows::run`] returns.
    pub fn end(&self) {
        self.send(Word::End);
    }

    fn send(&self, word: Word) {
        // Nobody hears it after the end.
        let _ = self.words.send(word);
        pane::wake(self.hub);
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// This thread has an apartment until it is dropped.
struct Apartment;

impl Apartment {
    fn new() -> windows::core::Result<Apartment> {
        let how = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        // SAFETY: undone below, on the same thread.
        unsafe { CoInitializeEx(None, how) }.ok()?;
        Ok(Apartment)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: the counterpart of the one above.
        unsafe { CoUninitialize() };
    }
}

/// The windows of this process. All of it stays on the thread it was made on.
pub struct Windows {
    hub: HWND,
    hook: HWINEVENTHOOK,
    power: Option<HPOWERNOTIFY>,
    timer: Option<Rc<Timer>>,
    /// Goes after all that needs it.
    _apartment: Apartment,
}

/// Goes off when it is to, and not up to a sixty-fourth of a second later as those that send messages: that is half of the
/// time a picture of a film is seen.
struct Timer(OwnedHandle);

impl Timer {
    /// None before Windows 10 1803.
    fn new() -> Option<Timer> {
        let how = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
        // SAFETY: what comes of it is owned from here on.
        unsafe {
            let timer = CreateWaitableTimerExW(None, None, how, TIMER_ALL_ACCESS.0).ok()?;
            Some(Timer(OwnedHandle::from_raw_handle(timer.0)))
        }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Once, after so long, or not at all.
    fn set(&self, wait: Option<Duration>) {
        // SAFETY: the timer is there, and the number outlives the call.
        unsafe {
            let _ = match wait {
                // In units of 100 ns; less than 0 counts from now.
                Some(wait) => {
                    let wait = i64::try_from(wait.as_nanos() / 100).unwrap_or(i64::MAX - 1);
                    SetWaitableTimer(self.handle(), &-(wait + 1), 0, None, None, false)
                }
                None => CancelWaitableTimer(self.handle()),
            };
        }
    }
}

const SOON: Duration = Duration::from_millis(10);
/// So long after Windows says that another window is in front, the one in front may be the one before still.
const SETTLED: Duration = Duration::from_millis(500);
/// Screens come and go one after another when a cable is pulled.
const SCREENS: Duration = Duration::from_millis(400);
/// How long a word is seen on the last line.
const WORD: Duration = Duration::from_secs(4);
/// Only what is seen so long is read aloud.
const ALOUD: Duration = Duration::from_millis(300);
/// How long a program may take to come to the front, before the preview it was opened from goes; and until it is taken for
/// not the one that was picked.
const COMES: Duration = Duration::from_secs(1);
const PICKED: Duration = Duration::from_secs(5);

/// Until a link was followed for so long, whatever comes to the front may be the program that opens it.
const LEADS: Duration = Duration::from_secs(20);

const NOT_COPIED: lang::Text = lang::Text::new(
    "没有复制成功：剪贴板正被其他程序使用",
    "Couldn’t copy. Another app is using the clipboard",
);

impl Windows {
    pub fn new(setup: Setup) -> io::Result<(Windows, Remote)> {
        let failed = |e: windows::core::Error| io::Error::from_raw_os_error(e.code().0);
        let apartment = Apartment::new().map_err(failed)?;
        // SAFETY: the class and its name are there as long as the process, and the window is this thread's.
        let (hub, hook, power) = unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            pane::register().map_err(failed)?;
            let name = w!("FinalTools.Preview.Hub");
            let module: HINSTANCE = GetModuleHandleW(None).map_err(failed)?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(hub_procedure),
                hInstance: module,
                lpszClassName: name,
                ..WNDCLASSW::default()
            };
            RegisterClassW(&class);
            // Not one for messages only: those hear nothing of the screens and the colours.
            let hub = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                name,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            );
            let hub = hub.map_err(failed)?;
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(another_in_front),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            // Without these it only plays on.
            let _ = WTSRegisterSessionNotification(hub, NOTIFY_FOR_THIS_SESSION);
            let to = HANDLE(hub.0);
            let power = RegisterSuspendResumeNotification(to, DEVICE_NOTIFY_WINDOW_HANDLE);
            (hub, hook, power.ok())
        };
        // From here on it is taken down again, whatever fails.
        let timer = Timer::new().map(Rc::new);
        let windows = Windows {
            hub,
            hook,
            power,
            timer: timer.clone(),
            _apartment: apartment,
        };
        let number = hub.0 as isize;
        pane::set_hub(number);
        let (words, heard) = channel();
        let remote = Remote { words, hub: number };
        let app = App::new(setup, remote.clone(), heard, timer)?;
        APP.with(|a| *a.borrow_mut() = Some(app));
        Ok((windows, remote))
    }

    /// Until [`Remote::end`], or until nothing can be drawn, which is an error.
    pub fn run(self) -> io::Result<()> {
        let mut message = MSG::default();
        // SAFETY: the structure outlives the calls.
        unsafe {
            loop {
                if let Some(timer) = &self.timer {
                    if !PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let (all, any) = (QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                        let timer = [timer.handle()];
                        match MsgWaitForMultipleObjectsEx(Some(&timer), INFINITE, all, any) {
                            WAIT_OBJECT_0 => turn(),
                            WAIT_FAILED => return Err(io::Error::last_os_error()),
                            _ => {}
                        }
                        continue;
                    }
                    if message.message == WM_QUIT {
                        break;
                    }
                } else {
                    match GetMessageW(&mut message, None, 0, 0).0 {
                        -1 => return Err(io::Error::last_os_error()),
                        0 => break,
                        _ => {}
                    }
                }
                if !key(&message) {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        if message.wParam.0 == 0 {
            Ok(())
        } else {
            Err(io::Error::other("nothing can be drawn"))
        }
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        // What is in it is let go of while the thread is as it was.
        let app = APP.with(|a| a.borrow_mut().take());
        drop(app);
        // SAFETY: all are this thread's.
        unsafe {
            let _ = UnhookWinEvent(self.hook);
            if let Some(power) = self.power {
                let _ = UnregisterSuspendResumeNotification(power);
            }
            let _ = WTSUnRegisterSessionNotification(self.hub);
            let _ = DestroyWindow(self.hub);
        }
    }
}

extern "system" fn hub_procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WAKE | WM_TIMER => turn(),
        WM_DISPLAYCHANGE => pane::told(Event::Screens),
        WM_SETTINGCHANGE => {
            pane::told(Event::Screens);
            pane::told(Event::Look);
        }
        WM_SYSCOLORCHANGE | WM_THEMECHANGED | WM_TIMECHANGE => pane::told(Event::Look),
        WM_WTSSESSION_CHANGE | WM_POWERBROADCAST => {
            if let Some((why, is)) = away(message, w.0 as u32) {
                pane::told(Event::Away(why, is));
                // Now: the computer sleeps as soon as this returns.
                turn();
            }
        }
        _ => {}
    }
    // SAFETY: as it came.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Of which the person is away now, or no more:
/// <https://learn.microsoft.com/en-us/windows/win32/termserv/wm-wtssession-change>,
/// <https://learn.microsoft.com/en-us/windows/win32/power/wm-powerbroadcast>
fn away(message: u32, what: u32) -> Option<(Away, bool)> {
    Some(match (message, what) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => (Away::Locked, true),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => (Away::Locked, false),
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => {
            (Away::Apart, true)
        }
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT) => (Away::Apart, false),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => (Away::Asleep, true),
        // Always, and at once. The other one waits for the person, who may have it play by then.
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => (Away::Asleep, false),
        _ => return None,
    })
}

extern "system" fn another_in_front(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    pane::told(Event::Front);
}

/// Does all there is to do. Not while it is at it: what comes meanwhile is done after that.
fn turn() {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut() {
            if let Some(app) = app.as_mut() {
                app.turn();
            }
        }
    });
    menus();
}

/// Has the person choose, if that is wanted. As long as they do, all the rest goes on.
fn menus() {
    let with = |how: &mut dyn FnMut(&mut App)| {
        APP.with(|app| {
            if let Ok(mut app) = app.try_borrow_mut() {
                if let Some(app) = app.as_mut() {
                    how(app);
                }
            }
        });
    };
    let mut wanted = None;
    with(&mut |app| wanted = app.wanted());
    let Some((id, pane, menu)) = wanted else {
        return;
    };
    let chosen = pane.choose(&menu);
    with(&mut |app| {
        // Not if there is something else to be seen by now.
        let is_same = app.chooses.take() == Some(id);
        if let Some(n) = chosen.filter(|_| is_same) {
            app.body(id, |body| body.chose(n));
            app.turn();
        }
    });
}

/// Whether this message was a key for a preview, and is done.
fn key(message: &MSG) -> bool {
    if ![WM_KEYDOWN, WM_KEYUP].contains(&message.message) {
        return false;
    }
    let done = APP.with(|app| {
        let mut app = app.try_borrow_mut();
        let app = app.as_mut().ok().and_then(|app| app.as_mut());
        app.is_some_and(|app| {
            let done = app.key(message);
            app.turn();
            done
        })
    });
    menus();
    done
}

fn motion(code: VIRTUAL_KEY) -> Option<Motion> {
    Some(match code {
        VK_UP => Motion::Up,
        VK_DOWN => Motion::Down,
        VK_LEFT => Motion::Left,
        VK_RIGHT => Motion::Right,
        VK_PRIOR => Motion::PageUp,
        VK_NEXT => Motion::PageDown,
        VK_HOME => Motion::Home,
        VK_END => Motion::End,
        _ => return None,
    })
}

/// One window, and what of it is not in the window itself.
struct Open {
    pane: Rc<Pane>,
    /// There and drawn, whether anybody sees it or not.
    stands: bool,
    /// Not so long as there is nothing to be seen in it.
    seen: bool,
    /// What its body was made of.
    made: Option<(u64, View)>,
    /// The file that was of, and what is kept of a content there was, with the file that was.
    load: Load,
    kept: Option<(Load, Box<dyn Any>)>,
    /// Until when a word is seen on its last line.
    word: Option<Instant>,
    /// When it is read aloud, and what was last.
    aloud: Option<Instant>,
    was: String,
    /// The one that was read aloud, as [`Front::run`] counts.
    read: Option<u64>,
    /// Until then a click may still belong to those that had something be asked.
    quick: Option<Instant>,
    /// The address that was opened from here last, by its number.
    led: u64,
}

impl Open {
    fn new(pane: Rc<Pane>) -> Open {
        Open {
            pane,
            stands: false,
            seen: false,
            made: None,
            load: 0,
            kept: None,
            word: None,
            aloud: None,
            was: String::new(),
            read: None,
            quick: None,
            led: 0,
        }
    }
}

/// An address was opened from this window, which stays for that.
struct Led {
    from: Id,
    /// The how manieth.
    which: u64,
    since: Instant,
    /// The person is where it was opened, or went on from there.
    went: bool,
}

/// A file is being opened, from this window.
struct Opening {
    from: Id,
    how: How,
    /// Not while Windows still opens it: from when on the program may come to the front, and what was pressed last then.
    done: Option<(Instant, u32)>,
}

struct App {
    setup: Setup,
    remote: Remote,
    heard: Receiver<Word>,
    timer: Option<Rc<Timer>>,
    desk: Desk,
    /// Not before there is something to be seen.
    tools: Option<Rc<Tools>>,
    look: Look,
    /// Whether what is beside the results is dark.
    dark: bool,
    open: BTreeMap<Id, Open>,
    loads: HashMap<Load, (Previewer, u64)>,
    /// Waits for the readers to end, so that nobody else does.
    ends: Sender<Previewer>,
    orders: u64,
    /// The window that the selection is in, if it is in one.
    source: isize,
    spot: Option<(i32, i32)>,
    /// The window in front, and the last one that was no preview.
    front: isize,
    previous: isize,
    /// Until when to look once more which one is in front.
    watch: Option<Instant>,
    screens: Option<Instant>,
    opening: Option<Opening>,
    led: Option<Led>,
    /// So many addresses were opened so far.
    leads: u64,
    /// Where Enter went down.
    enter: Option<(Id, Focus, Option<Button>)>,
    /// When something could not be drawn last.
    lost: Option<Instant>,
    /// The person is to choose something, and in which window they do.
    menu: Option<(Id, Menu)>,
    chooses: Option<Id>,
    /// The one that plays, or did last.
    plays: Option<Id>,
    /// Why nobody sees or hears any of it.
    away: Vec<Away>,
    /// Whether there was a window when all was done last: a key may close one before the rest is.
    had: bool,
    /// The window beside the results while there is nothing in it.
    spare: Option<Rc<Pane>>,
    /// The number of what it was last said to show.
    told: Option<u32>,
    /// That there is none for the file with this number, as long as no other is asked for.
    unseen: Option<(u32, Unseen)>,
}

impl App {
    fn new(
        setup: Setup,
        remote: Remote,
        heard: Receiver<Word>,
        timer: Option<Rc<Timer>>,
    ) -> io::Result<App> {
        let (ends, ended) = channel::<Previewer>();
        std::thread::Builder::new()
            .name("ends".into())
            .spawn(move || ended.into_iter().for_each(drop))?;
        let front = system::front();
        Ok(App {
            setup,
            remote,
            heard,
            timer,
            desk: Desk::default(),
            tools: None,
            look: system::look(),
            dark: false,
            open: BTreeMap::new(),
            loads: HashMap::new(),
            ends,
            orders: 0,
            source: 0,
            spot: None,
            front,
            previous: front,
            watch: None,
            screens: None,
            opening: None,
            led: None,
            leads: 0,
            enter: None,
            lost: None,
            menu: None,
            chooses: None,
            plays: None,
            away: Vec::new(),
            had: false,
            spare: None,
            told: None,
            unseen: None,
        })
    }

    fn turn(&mut self) {
        let before = self.orders;
        let had = self.had || self.desk.windows().next().is_some();
        loop {
            let words: Vec<Word> = self.heard.try_iter().collect();
            let mut some = !words.is_empty();
            self.words(words);
            while let Some(event) = pane::next() {
                some = true;
                self.event(event);
            }
            if !some {
                break;
            }
        }
        self.time(Instant::now());
        // Only now: what was read already is drawn instead.
        self.stand();
        if !self.away.is_empty() {
            self.hush();
        }
        self.tell_beside();
        let has = self.desk.windows().next().is_some();
        // Also when there was none before: whoever ends this process may have waited for this order.
        if !has && (had || self.orders != before) {
            (self.setup.said)(Said::Empty(self.orders));
        }
        self.had = has;
        self.set_timer();
    }

    fn words(&mut self, words: Vec<Word>) {
        // Of several files on the way, only the last one is looked at.
        let is_other = |w: &Word| matches!(w, Word::Order(Order::Show { .. } | Order::Close));
        let last = words.iter().rposition(is_other);
        let is_beside =
            |w: &Word| matches!(w, Word::Order(Order::Beside { .. } | Order::BesideOver));
        let beside = words.iter().rposition(is_beside);
        for (n, word) in words.into_iter().enumerate() {
            match word {
                Word::Order(order) => {
                    self.orders += 1;
                    let last = match order {
                        Order::Show { pressed: None, .. } => last,
                        Order::Beside { .. } => beside,
                        _ => None,
                    };
                    if last.is_none_or(|last| n >= last) {
                        self.order(order);
                    }
                }
                Word::View(load, view) => {
                    let effects = self.desk.seen(load, view, Instant::now());
                    self.act(effects);
                }
                Word::Opened(id, how, came) => self.opened(id, how, came),
                Word::Led(id, which, is_mail, came) => self.followed(id, which, is_mail, came),
                // SAFETY: only asks.
                Word::End => unsafe {
                    if self.chooses.take().is_some() {
                        let _ = EndMenu();
                    }
                    PostQuitMessage(0);
                },
            }
        }
    }

    fn order(&mut self, order: Order) {
        let now = Instant::now();
        let effects = match order {
            Order::Rules(rules) => {
                let other = rules.language.filter(|to| *to != lang::current());
                let effects = self.desk.set(rules, now);
                self.act(effects);
                if let Some(language) = other {
                    lang::set(language);
                    self.reword();
                }
                return;
            }
            Order::Ask(number) => return (self.setup.said)(Said::Here(number)),
            Order::Show {
                subject,
                total,
                window,
                spot,
                pressed,
            } => {
                (self.source, self.spot) = (window, spot);
                let pressed = pressed.and_then(|tick| now.checked_sub(system::since(tick)));
                let active = self.desk.active().and_then(|id| self.open.get(&id));
                if pressed.is_some()
                    && active.is_some_and(|o| system::is_elsewhere(o.pane.window()))
                {
                    // It stays where it was opened, so there has to be one here.
                    let effects = self.desk.close_active();
                    self.act(effects);
                }
                let effects = self.desk.show(subject, total, pressed, now);
                self.act(effects);
                // Made while the file is read, so that it is there as soon as there is something in it.
                if let Some(id) = self.desk.active() {
                    self.make(id);
                }
                return;
            }
            Order::Total(total) => self.desk.total(total),
            Order::Close => self.desk.close_active(),
            Order::Beside {
                number,
                dark,
                subject,
            } => {
                (self.told, self.unseen) = (None, None);
                if std::mem::replace(&mut self.dark, dark) != dark {
                    if let Some(open) = self.open.get(&BESIDE) {
                        open.pane.set_look(self.look_of(BESIDE));
                    }
                }
                // What is seen stays until there is something else, but nothing of it is heard any more.
                self.tell_body(BESIDE, |body| body.hush());
                let effects = self.desk.beside(number, subject, now);
                self.act(effects);
                if self.desk.window(BESIDE).is_some() {
                    if let Err(trouble) = self.make_beside() {
                        self.not_beside(Unseen::Window(trouble.message()));
                    }
                }
                return;
            }
            Order::BesideOver => {
                self.unseen = None;
                self.desk.beside_over()
            }
        };
        self.act(effects);
    }

    fn act(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Start(load, chosen) => {
                    // It takes the place of what is seen now.
                    let id = self.desk.waits(load);
                    id.into_iter().for_each(|id| self.dismiss(id));
                    let to = self.remote.clone();
                    let show = move |view| to.send(Word::View(load, view));
                    match Previewer::start(self.setup.config.clone(), show) {
                        Ok(previewer) => {
                            let choice = previewer.select(chosen);
                            self.loads.insert(load, (previewer, choice));
                        }
                        Err(e) if id == Some(BESIDE) => {
                            self.not_beside(Unseen::Reading(e.to_string()));
                        }
                        // No thread can be made, so there is nothing to be done here.
                        // SAFETY: only asks.
                        Err(_) => unsafe { PostQuitMessage(1) },
                    }
                }
                Effect::Again(load, fetch) => {
                    let of = |open: &&Id| self.open[*open].load == load;
                    let all: Vec<Id> = self.open.keys().filter(of).copied().collect();
                    all.into_iter().for_each(|id| self.dismiss(id));
                    if let Some((previewer, choice)) = self.loads.get(&load) {
                        if fetch {
                            previewer.fetch(*choice);
                        } else {
                            previewer.reload(*choice);
                        }
                    }
                }
                Effect::End(load) => {
                    if let Some((previewer, _)) = self.loads.remove(&load) {
                        previewer.close();
                        let _ = self.ends.send(previewer);
                    }
                }
                Effect::Draw(id) => self.draw(id),
                Effect::Gone(id) => self.gone(id),
                Effect::Left => (self.setup.said)(Said::Left),
                // Said when all is done.
                Effect::Empty => {}
            }
        }
    }

    fn gone(&mut self, id: Id) {
        self.stop_choosing(id);
        let Some(open) = self.open.remove(&id) else {
            return;
        };
        if id == BESIDE {
            open.pane.clear();
            self.spare = Some(open.pane);
            return;
        }
        let opening = self.opening.as_ref().filter(|o| o.from == id);
        // What was opened is to have the focus, even if it has not come yet.
        let opened = opening.is_some_and(|o| o.done.is_some());
        if opening.is_some() {
            self.opening = None;
        }
        if open.pane.is_front() && !opened && system::is_ready(self.previous) {
            system::bring(self.previous);
        }
        open.pane.end();
    }

    // ---- what is seen ----

    /// Where a new window is to be.
    fn here(&self) -> Screen {
        match self.spot {
            Some(spot) => system::screen_at(spot),
            None if self.source != 0 => system::screen_of(self.source),
            None => system::screen_of(self.front),
        }
    }

    /// Makes the window, unless it is there. Nobody sees it yet.
    fn make(&mut self, id: Id) {
        let made = || -> windows::core::Result<(Rc<Tools>, Option<Rc<Pane>>)> {
            let tools = match &self.tools {
                Some(tools) => tools.clone(),
                None => Tools::new()?,
            };
            if self.open.contains_key(&id) {
                return Ok((tools, None));
            }
            let pane = Pane::new(id, self.look, self.here())?;
            Ok((tools, Some(pane)))
        };
        let Ok((tools, pane)) = made() else {
            // SAFETY: only asks.
            return unsafe { PostQuitMessage(1) };
        };
        let tools = self.tools.insert(tools);
        if let Some(pane) = pane {
            let lost = pane.prepare(tools).is_err();
            self.open.insert(id, Open::new(pane));
            if lost {
                self.event(Event::Lost);
            }
        }
    }

    /// The same for the one beside the results, which FinalTools puts in its place and shows.
    /// Beside the results it is as FinalTools is, but for the colours a person picked for contrast.
    fn look_of(&self, id: Id) -> Look {
        match self.dark {
            _ if id != BESIDE || self.look.contrast => self.look,
            true => DARK,
            false => LIGHT,
        }
    }

    fn make_beside(&mut self) -> windows::core::Result<()> {
        if self.open.contains_key(&BESIDE) {
            return Ok(());
        }
        let tools = match &self.tools {
            Some(tools) => tools.clone(),
            None => Tools::new()?,
        };
        let pane = match self.spare.take() {
            Some(pane) => {
                pane.set_look(self.look_of(BESIDE));
                pane
            }
            None => Pane::new(BESIDE, self.look_of(BESIDE), self.here())?,
        };
        // Kept also if nothing can be drawn in it now.
        let pane = self.spare.insert(pane);
        let tools = if pane.prepare(&tools).is_err() {
            // As in any other window: the device may be gone, and another one is there.
            let tools = Tools::new()?;
            pane.prepare(&tools)?;
            tools
        } else {
            tools
        };
        self.tools = Some(tools);
        let open = self.spare.take().map(|pane| Open {
            stands: true,
            ..Open::new(pane)
        });
        self.open.extend(open.map(|open| (BESIDE, open)));
        Ok(())
    }

    /// What was asked for last cannot be seen there.
    fn not_beside(&mut self, why: Unseen) {
        let number = self.desk.window(BESIDE).map_or(0, |w| w.number);
        let effects = self.desk.beside_over();
        self.act(effects);
        let trouble = why.text();
        self.unseen = Some((number, why));
        (self.setup.said)(Said::NotBeside { number, trouble });
    }

    /// Says what the window beside the results shows by now, if that is news.
    fn tell_beside(&mut self) {
        let number = self.desk.beside_seen();
        let number = number.filter(|number| self.told != Some(*number));
        let (Some(number), Some(open)) = (number, self.open.get(&BESIDE)) else {
            return;
        };
        self.told = Some(number);
        open.pane.be_drawn();
        let window = open.pane.window();
        (self.setup.said)(Said::Beside { number, window });
    }

    /// Has the windows that nobody sees yet stand with the word that the file is read in them. Once the time for that has
    /// come there is none left to make them ready.
    fn stand(&mut self) {
        if self.tools.is_none() {
            return;
        }
        let screen = self.here();
        for (&id, open) in self.open.iter_mut().filter(|(_, open)| !open.stands) {
            let (Some(window), Some((subject, view))) =
                (self.desk.window(id), self.desk.awaited(id))
            else {
                continue;
            };
            let make = &self.setup.make;
            let body = body::of(&view, subject, make, &window.likings, None, false);
            let around = text(window, subject, &view, self.desk.is_full());
            open.pane.like(&window.likings);
            open.pane.show(around, Some(body));
            let size = open.pane.wanted(screen);
            // First there: Windows gives it the scale of that screen.
            let at = place::around(screen.work.middle(), size, screen.work);
            open.pane.put(at);
            open.pane.stand();
            (open.stands, open.made) = (true, Some((FIRST, view)));
        }
    }

    fn draw(&mut self, id: Id) {
        // That one is there since it was asked for.
        if id != BESIDE {
            self.make(id);
        }
        let Some(window) = self.desk.window(id) else {
            return;
        };
        let Some(front) = &window.front else {
            return;
        };
        let (Some(open), Some(_)) = (self.open.get_mut(&id), &self.tools) else {
            return;
        };
        let is_new = !std::mem::replace(&mut open.seen, true);
        let stood = std::mem::replace(&mut open.stands, true);
        let pane = open.pane.clone();
        // A different file may have taken the first one's place while the pane stood hidden.
        let made = open
            .made
            .as_ref()
            .filter(|(run, view)| *run == front.run && view.name == front.view.name);
        let mut was_complete = false;
        let kept = match (made.map(|(_, view)| &view.state), &front.view.state) {
            (Some(State::Content(_)), State::Content(content)) => {
                pane.with_body(|body| body.more(content));
                pane.measure();
                true
            }
            (Some(State::Card(before)), State::Card(now)) => {
                let renew = |b: &mut dyn body::Body| {
                    was_complete = b.is_complete();
                    b.renew(&front.view, &front.subject)
                };
                before == now || pane.with_body(renew).unwrap_or(false)
            }
            (Some(before), now) => before == now,
            (None, _) => false,
        };
        if !kept {
            if let Some(keeps) = pane.with_body(|body| body.keep()).flatten() {
                open.kept = Some((open.load, keeps));
            }
        }
        open.load = front.load;
        let make = &self.setup.make;
        let before = open.kept.as_ref();
        let before = before.map(|(load, kept)| (kept.as_ref(), *load == front.load));
        let (of, likings) = (&front.subject, &window.likings);
        let body = (!kept).then(|| body::of(&front.view, of, make, likings, before, id == BESIDE));
        if open.made.as_ref().is_some_and(|(run, _)| *run != front.run) {
            // What was said was about what was seen then.
            open.word = None;
            pane.say(None);
        }
        open.made = Some((front.run, front.view.clone()));
        let is_card = matches!(front.view.state, State::Card(_));
        let around = text(window, &front.subject, &front.view, self.desk.is_full());
        pane.like(&window.likings);
        pane.show(around, body);
        if !kept && pane.is_least() {
            pane.with_body(|body| body.least(true));
        }
        // How far a count is, is not read aloud all the time: what it comes to is.
        let is_complete = pane.with_body(|b| b.is_complete()).unwrap_or(true);
        if id == BESIDE {
            // Its size, its place and whether it is seen are not up to it. Whoever goes through the results hears these.
            return;
        }
        if !(kept && is_card) || is_complete && !was_complete {
            open.aloud = Some(Instant::now() + ALOUD);
        }
        let is_content = matches!(front.view.state, State::Content(_));
        let sizes = window.sizes;
        if is_new {
            let screen = self.here();
            let size = pane.wanted(screen);
            // First there: Windows gives it the scale of that screen.
            pane.put(place::around(screen.work.middle(), size, screen.work));
            if !stood {
                pane.stand();
            }
        } else if is_content && sizes && !pane.is_theirs() {
            let screen = pane.screen();
            let size = pane.wanted(screen);
            pane.put(place::around(pane.rect().middle(), size, screen.work));
        }
        if is_content {
            self.desk.sized(id);
        }
        if is_new {
            pane.appear();
        }
        if !kept {
            self.stop_choosing(id);
        }
    }

    /// What there is to choose from, if there is something, and where.
    fn wanted(&mut self) -> Option<(Id, Rc<Pane>, Menu)> {
        let (id, menu) = self.menu.take()?;
        let pane = self.open.get(&id)?.pane.clone();
        self.chooses = Some(id);
        Some((id, pane, menu))
    }

    /// What there was to choose from in this window is not there any more.
    fn stop_choosing(&mut self, id: Id) {
        self.menu.take_if(|(of, _)| *of == id);
        if self.chooses.take_if(|of| *of == id).is_some() {
            // SAFETY: only for the menu of this thread.
            let _ = unsafe { EndMenu() };
        }
    }

    /// Something on the last line, for a while.
    fn say(&mut self, id: Id, says: &str) {
        if let Some(open) = self.open.get_mut(&id) {
            // Beside the results no key is for this window.
            let without = (id == BESIDE).then(|| says.replace(tr!("（F5）", " (F5)"), ""));
            let says = without.as_deref().unwrap_or(says);
            open.word = Some(Instant::now() + WORD);
            open.pane.say(Some(says.into()));
            open.pane.announce(says);
        }
    }

    // ---- what is asked ----

    fn ask(&mut self, id: Id, address: Address) {
        if let Some(open) = self.open.get_mut(&id).filter(|o| !o.pane.is_asking()) {
            open.word = None;
            open.pane.say(None);
            open.quick = Some(Instant::now() + system::double_click());
            let says = open.pane.ask(Some(address));
            open.pane.announce(&says);
        }
    }

    /// Nothing is asked any more, and nothing was opened.
    fn dismiss(&mut self, id: Id) {
        if let Some(open) = self.open.get(&id).filter(|o| o.pane.is_asking()) {
            open.pane.ask(None);
        }
    }

    /// Whether what the mouse did just now is for nobody: it was clicked several times, of which the first had something be
    /// asked. The next one is one of them as well if it is as soon after this one.
    fn is_quick(&mut self, id: Id) -> bool {
        let now = Instant::now();
        let Some(open) = self.open.get_mut(&id).filter(|o| o.pane.is_asking()) else {
            return false;
        };
        if open.quick.is_none_or(|until| now >= until) {
            return false;
        }
        open.quick = Some(now + system::double_click());
        true
    }

    /// The mouse went down beside what is asked.
    fn outside(&mut self, id: Id) {
        if self.is_quick(id) {
            // The content took the focus.
            if let Some(open) = self.open.get(&id).filter(|o| o.pane.focus().is_some()) {
                open.pane.focus_content();
            }
        } else {
            self.dismiss(id);
        }
    }

    /// Opens what was asked about, and asks no more: that is done once.
    fn follow(&mut self, id: Id) {
        let address = self.open.get(&id).and_then(|open| open.pane.address());
        let Some(address) = address.filter(|address| address.not.is_none()) else {
            return;
        };
        self.dismiss(id);
        self.leads += 1;
        let which = self.leads;
        if let Some(open) = self.open.get_mut(&id) {
            open.led = which;
        }
        self.led = Some(Led {
            from: id,
            which,
            since: Instant::now(),
            went: false,
        });
        system::let_others_come();
        let (program, argument) = (self.setup.opener.clone(), self.setup.open);
        let to = self.remote.clone();
        let leads = move || {
            let came = open::lead(&program, argument, &address.to);
            to.send(Word::Led(id, which, address.is_mail, came));
        };
        if std::thread::Builder::new().spawn(leads).is_err() {
            self.followed(id, which, address.is_mail, Came::Failed);
        }
    }

    /// It may take any time until that is known. Nothing is said of one after which another was opened from the same window.
    fn followed(&mut self, id: Id, which: u64, is_mail: bool, came: Came) {
        let is_last = self.open.get(&id).is_some_and(|open| open.led == which);
        if came == Came::Done || !is_last {
            return;
        }
        self.led.take_if(|led| led.which == which);
        let says = if is_mail {
            tr!(
                "没有打开：找不到邮件程序，或它没有打开",
                "Couldn’t open. No mail app was found, or it didn’t start"
            )
        } else {
            tr!(
                "没有打开：找不到浏览器，或它没有打开",
                "Couldn’t open. No browser was found, or it didn’t start"
            )
        };
        self.say(id, says);
    }

    // ---- what the person does ----

    fn event(&mut self, event: Event) {
        match event {
            Event::Press(id, button) => {
                self.away.clear();
                if !self.is_quick(id) {
                    self.press(id, button);
                }
            }
            Event::Outside(id) => self.outside(id),
            Event::Close(id) => self.close(id),
            Event::Moving(id, moves) => {
                if let Some(open) = self.open.get(&id).filter(|_| !moves) {
                    open.pane.left();
                }
            }
            Event::Least(id, is) => {
                if let Some(open) = self.open.get(&id) {
                    open.pane.with_body(|body| body.least(is));
                }
            }
            Event::Hand(id, Hand::Down(..) | Hand::Twice(..))
                if self.open.get(&id).is_some_and(|o| o.pane.is_asking()) =>
            {
                self.outside(id);
            }
            Event::Hand(id, hand) => {
                self.body(id, |body| body.hand(hand));
            }
            Event::Pick(id, n) => {
                self.dismiss(id);
                if let Some(open) = self.open.get(&id) {
                    open.pane.focus_content();
                    open.pane.end_call();
                }
                self.body(id, |body| body.pick(n));
            }
            Event::Slid(id, slider, how) => {
                self.body(id, |body| body.slid(slider, how));
            }
            Event::Written(id) => {
                let Some(pane) = self.open.get(&id).map(|open| open.pane.clone()) else {
                    return;
                };
                if let Some(secret) = pane.secret() {
                    self.body(id, |body| body.writes(&secret));
                    return;
                }
                let text = pane.written();
                self.body(id, |body| body.written(&text));
                let taken = pane.with_body(|body| body.field()).flatten();
                if let Some(taken) = taken.filter(|field| field.text != text) {
                    pane.write(&taken.text);
                }
            }
            // A screen reader may still be at the links while it is asked about one: that is answered first.
            Event::Go(id, _, Go::Focus | Go::Follow)
                if self.open.get(&id).is_some_and(|o| o.pane.is_asking()) => {}
            Event::Go(id, part, how) => {
                if let Some(open) = self.open.get(&id).filter(|_| how == Go::Focus) {
                    open.pane.with_keys();
                    open.pane.focus_content();
                }
                self.body(id, |body| body.go(part, how));
                if let Some(open) = self.open.get(&id) {
                    open.pane.name_content();
                }
            }
            Event::Drawn(id) => {
                if let Some(open) = self.open.get(&id) {
                    open.pane.renew();
                }
            }
            Event::Lost => {
                let now = Instant::now();
                let again = self
                    .lost
                    .is_some_and(|at| now < at + Duration::from_secs(1));
                self.lost = Some(now);
                self.tools = None;
                let Some(tools) = (!again).then(Tools::new).and_then(Result::ok) else {
                    // SAFETY: only asks.
                    return unsafe { PostQuitMessage(1) };
                };
                for open in self.open.values() {
                    if open.pane.prepare(&tools).is_err() {
                        // SAFETY: this is the one recovery attempt, even when creating a device took a long time.
                        return unsafe { PostQuitMessage(1) };
                    }
                    open.pane.redraw_content();
                }
                self.tools = Some(tools);
            }
            Event::Front => {
                self.watch = Some(Instant::now() + SETTLED);
                self.in_front();
            }
            Event::Screens => self.screens = Some(Instant::now() + SCREENS),
            Event::Look => {
                let look = system::look();
                if std::mem::replace(&mut self.look, look) != look {
                    for (id, open) in &self.open {
                        open.pane.set_look(self.look_of(*id));
                    }
                }
                self.rewrite();
            }
            Event::Away(why, is) => {
                self.away.retain(|other| *other != why);
                if is {
                    self.away.push(why);
                }
                // Also when it is over: Windows may not have said that it began.
                self.hush();
            }
        }
    }

    /// How numbers and times are written may have changed: that is no news of any file.
    fn rewrite(&mut self) {
        for (id, open) in &mut self.open {
            let front = self.desk.window(*id).and_then(|w| w.front.as_ref());
            let Some(front) = front.filter(|f| matches!(f.view.state, State::Card(_))) else {
                continue;
            };
            let is_it = open.made.as_ref().is_some_and(|(run, _)| *run == front.run);
            let renew = |b: &mut dyn body::Body| b.renew(&front.view, &front.subject);
            if is_it && open.pane.with_body(renew).unwrap_or(false) {
                open.pane.name_content();
                if open.aloud.is_none() {
                    open.was = open.pane.says();
                }
                open.pane.redraw_content();
            }
        }
    }

    /// The person reads another language from now on, also in what is open.
    fn reword(&mut self) {
        self.rewrite();
        if let Some((number, why)) = &self.unseen {
            let (number, trouble) = (*number, why.text());
            (self.setup.said)(Said::NotBeside { number, trouble });
        }
        for (id, open) in &mut self.open {
            let window = self.desk.window(*id);
            let seen = window.and_then(|w| Some((w, w.front.as_ref()?)));
            let made = open.made.as_ref().map(|(run, _)| *run);
            if let Some((window, front)) = seen.filter(|(_, front)| made == Some(front.run)) {
                let (view, of) = (&front.view, &front.subject);
                open.pane.with_body(|body| body.language());
                // That one is nothing but a word.
                let waits = matches!(view.state, State::Loading | State::Fetching);
                let make = &self.setup.make;
                let body =
                    waits.then(|| body::of(view, of, make, &window.likings, None, *id == BESIDE));
                let around = text(window, of, view, self.desk.is_full());
                open.pane.show(around, body);
            } else {
                // Nothing but the word that a file is read, which is written again once it is to be seen.
                open.made = None;
            }
            // What was said of what the person just did.
            if open.word.take().is_some() {
                open.pane.say(None);
            }
            open.pane.reword();
            if open.aloud.is_none() {
                open.was = open.pane.says();
            }
        }
        if let Some(pane) = &self.spare {
            pane.reword();
        }
    }

    fn close(&mut self, id: Id) {
        let effects = self.desk.close(id, Instant::now());
        self.act(effects);
    }

    /// What the person does to it. Whether anything came of it. Nothing does beside the results while another file is on its way
    /// there: what is still seen is not selected any more, and would play on where nobody sees it.
    fn body(&mut self, id: Id, how: impl FnOnce(&mut dyn body::Body) -> Did) -> bool {
        if id == BESIDE && self.desk.awaited(BESIDE).is_some() {
            return false;
        }
        self.tell_body(id, how)
    }

    fn tell_body(&mut self, id: Id, how: impl FnOnce(&mut dyn body::Body) -> Did) -> bool {
        let Some(open) = self.open.get_mut(&id) else {
            return false;
        };
        let mut did = open.pane.with_body(how).unwrap_or(Did::Nothing);
        if let (Did::Menu(menu), BESIDE) = (&did, id) {
            // Windows closes a menu only if its window has the focus. So the next one is chosen each time.
            let next = menu.now.map_or(0, |now| now + 1) % menu.choices.len().max(1);
            let chosen = open.pane.with_body(|body| body.chose(next));
            did = chosen.unwrap_or(Did::Nothing);
        }
        if did == Did::Nothing {
            return false;
        }
        if did == Did::Frame {
            open.pane.redraw_content();
            return false;
        }
        if did == Did::Around {
            open.pane.renew();
            return false;
        }
        open.pane.measure();
        open.pane.renew();
        open.pane.redraw_content();
        match did {
            Did::Nothing | Did::Frame | Did::Around | Did::Redraw => {}
            Did::Like(what, how) => {
                self.desk.like(id, &what, how);
                (self.setup.said)(Said::Like(what, how));
            }
            Did::Likes(all, says) => {
                open.pane.name_content();
                open.was = open.pane.says();
                for (what, how) in all {
                    self.desk.like(id, &what, how);
                    (self.setup.said)(Said::Like(what, how));
                }
                self.say(id, &says);
            }
            Did::Say(says) => {
                open.pane.name_content();
                open.was = open.pane.says();
                self.say(id, &says);
            }
            Did::Menu(menu) => self.menu = Some((id, menu)),
            Did::Ask(address) => self.ask(id, address),
            Did::Copy(text, says) => {
                if system::copy_text(open.pane.window(), &text) {
                    self.say(id, &says);
                } else {
                    self.say(id, NOT_COPIED.s());
                }
            }
            // Nobody can write there.
            Did::Field if id == BESIDE => {}
            Did::Field => open.pane.focus_field(),
            Did::Aloud(says) => {
                open.pane.name_content();
                open.was = open.pane.says();
                open.pane.announce(&says);
            }
            Did::Wrong(says) => {
                open.pane.write_again();
                open.pane.name_content();
                open.was = open.pane.says();
                open.pane.announce(&says);
            }
        }
        true
    }

    /// Closes the list beside the content, or opens it. False if there is no such thing.
    fn turn_side(&mut self, id: Id, pane: &Pane) -> bool {
        match pane.turn_side() {
            None => return false,
            Some(Turn::Not(why)) => self.say(id, &why),
            Some(Turn::Called { name, open }) => {
                self.say(id, &is_open(name, open));
            }
            Some(Turn::Can { liking, name, open }) => {
                let how = i64::from(!open);
                self.desk.like(id, liking, how);
                (self.setup.said)(Said::Like(liking.into(), how));
                if let Some(window) = self.desk.window(id) {
                    pane.like(&window.likings);
                }
                pane.rearrange();
                self.say(id, &is_open(name, !open));
            }
        }
        true
    }

    /// Has what is written there open the file.
    fn unlock(&mut self, id: Id, pane: &Pane) {
        if pane.is_busy() {
            return;
        }
        if let Some(secret) = pane.secret() {
            pane.send_secret();
            self.body(id, |body| body.unlock(&secret));
        }
    }

    fn press(&mut self, id: Id, button: Button) {
        let now = Instant::now();
        let Some(pane) = self.open.get(&id).map(|o| o.pane.clone()) else {
            return;
        };
        if !button.is_asked() {
            self.dismiss(id);
        }
        match button {
            Button::Follow => self.follow(id),
            Button::Address => {
                let Some(address) = pane.address() else {
                    return;
                };
                let says = if system::copy_text(pane.window(), &address.to) {
                    tr!("已复制网址", "Link copied")
                } else {
                    NOT_COPIED.s()
                };
                self.say(id, says);
            }
            Button::Cancel => self.dismiss(id),
            Button::Act => {
                let front = self.desk.window(id).and_then(|w| w.front.as_ref());
                let effects = match front.and_then(|f| f.view.action()) {
                    Some((Action::Fetch, _)) => self.desk.fetch(id),
                    Some((Action::Reload, _)) => self.desk.reload(id, now),
                    None => return,
                };
                self.act(effects);
            }
            Button::Pin => match self.desk.pin(id) {
                Some(effects) => self.act(effects),
                None => {
                    self.say(
                        id,
                        &trf!(
                            "最多固定 {MOST} 个，请先关闭一个固定的预览",
                            "Up to {MOST} previews can be pinned. Close a pinned one first"
                        ),
                    );
                }
            },
            Button::Top => pane.turn_top(),
            Button::Full => pane.set_full(!pane.is_full()),
            Button::Reload => {
                let effects = self.desk.reload(id, now);
                self.act(effects);
            }
            Button::Copy => {
                let front = self.desk.window(id).and_then(|w| w.front.as_ref());
                if let Some(path) = front.and_then(|f| f.subject.path.clone()) {
                    let says = if system::copy(pane.window(), &path) {
                        tr!("已复制路径", "Path copied")
                    } else {
                        NOT_COPIED.s()
                    };
                    self.say(id, says);
                }
            }
            Button::Open => self.open_file(id, How::Open),
            Button::With => self.open_file(id, How::With),
            Button::Own(n) => {
                self.body(id, |body| body.press(n.into()));
            }
            Button::Beside(n) => {
                self.body(id, |body| body.press(OWN + usize::from(n)));
            }
            Button::Side => {
                self.turn_side(id, &pane);
            }
            Button::Show => pane.turn_secret(),
            Button::Unlock => self.unlock(id, &pane),
            Button::Least => pane.make_least(),
            Button::Most => pane.turn_most(),
            Button::Close => self.close(id),
        }
    }

    /// Whether the key is done with.
    fn key(&mut self, message: &MSG) -> bool {
        // SAFETY: only asks.
        let root = unsafe { GetAncestor(message.hwnd, GA_ROOT) }.0 as isize;
        let found = self.open.iter().find(|(_, o)| o.pane.window() == root);
        let Some((&id, open)) = found else {
            return false;
        };
        let pane = open.pane.clone();
        let Some(focus) = pane.focus() else {
            return false;
        };
        let code = VIRTUAL_KEY(message.wParam.0 as u16);
        let place = (id, focus, pane.focused_button());
        if message.message == WM_KEYUP {
            if code != VK_RETURN || self.enter.take() != Some(place) {
                return false;
            }
            return self.does(id, &pane, keys::entered(focus));
        }
        // SAFETY: only asks.
        let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0.into()) } < 0;
        if held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) {
            return false;
        }
        // Whoever does this is here, whatever Windows said.
        self.away.clear();
        let again = message.lParam.0 & (1 << 30) != 0;
        if held(VK_CONTROL) && pane.is_asking() {
            // What is selected of the address the field copies by itself.
            if code == VK_A {
                pane.select_asked();
            }
            return focus != Focus::Field || code == VK_A;
        }
        if held(VK_CONTROL) {
            if focus != Focus::Field {
                return self.typed(id, code, true, again);
            }
            // The rest of what a line to write in does it does by itself.
            let all = [VK_A, VK_F].contains(&code);
            if all {
                pane.focus_field();
            }
            return all;
        }
        let key = match code {
            VK_SPACE => Key::Space,
            VK_RETURN => Key::Enter,
            VK_ESCAPE => Key::Esc,
            VK_F3 => Key::F3,
            VK_F5 => Key::F5,
            VK_F11 => Key::F11,
            VK_TAB => Key::Tab,
            VK_T if [Focus::Content, Focus::Side].contains(&focus) && pane.has_side() => {
                if !again {
                    self.turn_side(id, &pane);
                }
                return true;
            }
            _ if focus == Focus::Side => {
                let motion = motion(code);
                motion.into_iter().for_each(|m| pane.side_moved(m));
                return motion.is_some();
            }
            _ if focus == Focus::Slider => {
                let slider = pane.focused_slide().zip(motion(code));
                if let Some((n, motion)) = slider {
                    self.body(id, |body| body.slid(n, Slide::By(motion)));
                }
                return slider.is_some() || self.typed(id, code, false, again);
            }
            _ => {
                return focus == Focus::Content
                    && (self.moves(id, code, held(VK_SHIFT)) || self.typed(id, code, false, again))
            }
        };
        if pane.is_asking() && (key == Key::F3 || key == Key::Enter && focus == Focus::Field) {
            return true;
        }
        if focus == Focus::Field && pane.is_locked() && matches!(key, Key::Enter | Key::F3) {
            if key == Key::Enter && !again {
                self.unlock(id, &pane);
            }
            return true;
        }
        if key == Key::Enter && !again {
            self.enter = Some(place);
        }
        let layers = Layers {
            own: pane.is_asking()
                || pane.is_called()
                || pane.with_body(|b| b.layer()).unwrap_or(false),
            full: pane.is_full(),
        };
        let does = keys::down(key, focus, layers, again, held(VK_SHIFT));
        self.does(id, &pane, does)
    }

    fn does(&mut self, id: Id, pane: &Pane, does: Does) -> bool {
        match does {
            Does::Close => self.close(id),
            Does::Open => {
                if !self.body(id, |body| body.enter()) {
                    self.open_file(id, How::Open);
                }
            }
            Does::Press => {
                if let Some(button) = pane.focused_button() {
                    self.press(id, button);
                }
            }
            Does::Pick => {
                if let Some(n) = pane.picked() {
                    self.event(Event::Pick(id, n));
                }
            }
            Does::CloseLayer if pane.is_asking() => self.dismiss(id),
            Does::CloseLayer if pane.end_call() => {}
            Does::CloseLayer => {
                pane.with_body(|b| b.close_layer());
                pane.name_content();
                pane.renew();
                pane.redraw_content();
            }
            Does::LeaveFull => pane.set_full(false),
            Does::TurnFull => pane.set_full(!pane.is_full()),
            Does::Reload => self.press(id, Button::Reload),
            Does::Next | Does::Before => {
                let back = does == Does::Before;
                if let Some(open) = self.open.get_mut(&id) {
                    // What the button does is said there now.
                    open.word = None;
                    pane.say(None);
                }
                let is_in = |pane: &Pane| pane.focus() == Some(Focus::Content);
                let is_new = pane.with_keys();
                if is_in(pane) && self.body(id, |body| body.tab(back, false)) {
                    if is_new {
                        pane.redraw_content();
                    }
                    return true;
                }
                pane.focus_next(back);
                if is_in(pane) {
                    self.body(id, |body| body.tab(back, true));
                }
            }
            Does::Find | Does::FindBefore => {
                self.body(id, |body| body.find(does == Does::FindBefore));
            }
            Does::Theirs => return false,
            Does::Nothing => {}
        }
        true
    }

    /// Whether the key has a character on it.
    fn typed(&mut self, id: Id, code: VIRTUAL_KEY, ctrl: bool, again: bool) -> bool {
        let Some(key) = keys::character(code.0) else {
            return false;
        };
        // What a letter does is done once, however long it is held.
        if !(again && key.is_ascii_uppercase()) {
            self.body(id, |body| body.typed(key, ctrl));
        }
        true
    }

    fn moves(&mut self, id: Id, code: VIRTUAL_KEY, shift: bool) -> bool {
        let Some(motion) = motion(code) else {
            return false;
        };
        self.body(id, |body| {
            if shift {
                body.stretch(motion)
            } else {
                body.moved(motion)
            }
        });
        true
    }

    // ---- opening ----

    fn open_file(&mut self, id: Id, how: How) {
        let front = self.desk.window(id).and_then(|w| w.front.as_ref());
        let Some(subject) = front.map(|f| f.subject.clone()) else {
            return;
        };
        match open::may(&subject) {
            Kind::Program => {
                return self.say(
                    id,
                    tr!(
                        "预览不会直接执行这种文件",
                        "File Preview doesn’t run this type of file"
                    ),
                )
            }
            Kind::Odd => {
                return self.say(
                    id,
                    tr!(
                        "这个文件名会被当成另一个文件，请在文件资源管理器里打开",
                        "Windows would take this name for another file. Open it in File Explorer"
                    ),
                )
            }
            Kind::Plain if !has_place(&subject) => {
                return self.say(
                    id,
                    tr!(
                        "没有打开：不知道这个文件在哪里",
                        "Couldn’t open. The file’s location isn’t known"
                    ),
                )
            }
            Kind::Plain => {}
        }
        // One at a time: whoever presses once more meanwhile means the same.
        if self.opening.as_ref().is_some_and(|o| o.done.is_none()) {
            return;
        }
        self.opening = Some(Opening {
            from: id,
            how,
            done: None,
        });
        system::let_others_come();
        let (program, argument) = (self.setup.opener.clone(), self.setup.open);
        let to = self.remote.clone();
        let opens = move || {
            let came = open::open(&program, argument, how, &subject);
            to.send(Word::Opened(id, how, came));
        };
        if std::thread::Builder::new().spawn(opens).is_err() {
            self.opened(id, how, Came::Failed);
        }
    }

    fn opened(&mut self, id: Id, how: How, came: Came) {
        let Some(opening) = self.opening.as_mut().filter(|o| o.from == id) else {
            return;
        };
        match (how, came) {
            (_, Came::Program) => self.say(
                id,
                tr!(
                    "预览不会直接执行这种文件",
                    "File Preview doesn’t run this type of file"
                ),
            ),
            // The dialog says so also when nothing was picked.
            (_, Came::Done) => {
                opening.done = Some((Instant::now(), system::last_input()));
                return;
            }
            (How::Open, Came::Failed) => {
                self.say(
                    id,
                    tr!(
                        "没有打开：找不到文件，或没有可以打开它的程序",
                        "Couldn’t open. The file is missing, or no app can open it"
                    ),
                );
            }
            (How::With, Came::Failed) => self.say(
                id,
                tr!(
                    "没有打开：无法选择程序",
                    "Couldn’t show the apps to choose from"
                ),
            ),
        }
        self.opening = None;
        self.leave();
    }

    /// Whether what was opened has come, or does not come any more.
    fn opens(&mut self, now: Instant) {
        let Some(opening) = &self.opening else {
            return;
        };
        let Some((since, input)) = opening.done else {
            return;
        };
        let front = system::front();
        let is_ours = self.open.values().any(|o| o.pane.window() == front);
        let came = front != 0 && !is_ours;
        let (id, how) = (opening.from, opening.how);
        let is_active = self.desk.active() == Some(id);
        let done = match how {
            How::Open => came || now >= since + COMES,
            // Without anybody touching anything, only what was picked comes to the front.
            How::With => came && !system::is_passage(front) && front != self.source,
        };
        if done && is_active && (how == How::Open || system::last_input() == input) {
            // With the opening still there: the focus is not taken back.
            self.close(id);
            self.opening = None;
        } else if done || now >= since + PICKED || system::last_input() != input {
            self.opening = None;
            self.leave();
        }
    }

    // ---- which window is in front ----

    fn in_front(&mut self) {
        let front = system::front();
        if front == 0 || front == std::mem::replace(&mut self.front, front) {
            return;
        }
        let ours = self.open.iter().find(|(_, o)| o.pane.window() == front);
        let ours = ours.map(|(id, _)| *id);
        if ours.is_none() {
            if system::is_passage(front) {
                return;
            }
            self.previous = front;
        }
        let active = self.desk.active();
        // Whoever comes back from where a link led may leave again.
        let is_back = ours == active && ours.is_some() || front == self.source;
        self.led.take_if(|led| led.went && is_back);
        if ours.is_some() && ours == active {
            return;
        }
        if let Some(open) = active.and_then(|id| self.open.get(&id)) {
            let screen = open.pane.screen();
            if open.pane.is_full() && system::screen_of(front).all == screen.all {
                open.pane.set_full(false);
            }
        }
        self.leave();
    }

    /// Whoever goes on in File Explorer sees the preview still. Windows may put the one there after it says that it is in
    /// front.
    fn over_source(&self) {
        let active = self.desk.active().and_then(|id| self.open.get(&id));
        let Some(open) = active.filter(|o| o.seen && self.source != 0) else {
            return;
        };
        let (window, front) = (open.pane.window(), self.front);
        if front != window
            && system::is_part_of(front, self.source)
            && !system::is_above(window, front)
        {
            open.pane.raise();
        }
    }

    /// Closes the preview that follows if the person went elsewhere and wants that.
    fn leave(&mut self) {
        let Some(id) = self.desk.active() else {
            return;
        };
        let front = self.front;
        let is_it = self.open.get(&id).is_none_or(|o| o.pane.window() == front);
        let stays = !self.desk.rules().leave
            || self.source == 0
            || self.opening.is_some()
            || is_it
            || system::is_passage(front)
            || system::is_part_of(front, self.source);
        if !stays && !self.is_led(id) {
            self.close(id);
        }
    }

    /// Whether the person is only where a link of this window led, or went on from there.
    fn is_led(&mut self, id: Id) -> bool {
        let led = self.led.as_mut().filter(|led| led.from == id);
        led.is_some_and(|led| {
            led.went |= led.since.elapsed() < LEADS;
            led.went
        })
    }

    // ---- the clock ----

    fn time(&mut self, now: Instant) {
        let effects = self.desk.tick(now);
        self.act(effects);
        if self.watch.is_some() {
            self.in_front();
            self.over_source();
            self.watch = self.watch.filter(|until| now < *until);
        }
        self.opens(now);
        if self.screens.is_some_and(|at| now >= at) {
            self.screens = None;
            for (_, open) in self.open.iter().filter(|(id, _)| **id != BESIDE) {
                let pane = &open.pane;
                if pane.is_full() && pane.rect() != pane.screen().all {
                    pane.set_full(false);
                }
                if !pane.is_full() {
                    pane.settle();
                }
            }
        }
        let mut ticks = Vec::new();
        for (&id, open) in &mut self.open {
            if open.word.is_some_and(|until| now >= until) {
                open.word = None;
                open.pane.say(None);
            }
            if open.aloud.is_some_and(|at| now >= at) {
                open.aloud = None;
                // How large it is seen is known only since it was drawn.
                open.pane.name_content();
                let says = open.pane.says();
                let run = open.made.as_ref().map(|(run, _)| *run);
                // Of a card that was read, only what is new on it.
                let is_card = |(_, view): &(u64, View)| matches!(view.state, State::Card(_));
                let rows = if open.made.as_ref().is_some_and(is_card) {
                    open.pane.with_body(|b| b.rows()).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let is_new = |says: &String| !open.was.contains(says.as_str());
                let mut new = rows.into_iter().map(|(says, _)| brief(says));
                let new: Vec<_> = new.by_ref().filter(is_new).collect();
                if open.read == run && !new.is_empty() {
                    open.pane.announce(&crate::sentences(new));
                } else if open.was != says {
                    open.pane.announce(&says);
                }
                (open.was, open.read) = (says, run);
            }
            let due = open.pane.with_body(|b| b.due()).flatten();
            if due.is_some_and(|due| now >= due) {
                ticks.push(id);
            }
        }
        self.quiet();
        for id in ticks {
            if self.tell_body(id, |body| body.tick(now)) {
                // What it says may be something else now, and is read aloud then.
                if let Some(open) = self.open.get_mut(&id).filter(|_| id != BESIDE) {
                    open.aloud.get_or_insert(now + ALOUD);
                }
            }
        }
    }

    /// Nothing plays any more, and does not go on by itself.
    fn hush(&mut self) {
        let all: Vec<Id> = self.open.keys().copied().collect();
        for id in all {
            self.tell_body(id, |body| body.hush());
        }
    }

    /// Only one plays at a time: when another one begins the one before pauses, and does not go on by itself.
    fn quiet(&mut self) {
        let plays = |open: &Open| open.pane.with_body(|b| b.plays()).unwrap_or(false);
        let all: Vec<Id> = self
            .open
            .iter()
            .filter(|(_, open)| plays(open))
            .map(|(id, _)| *id)
            .collect();
        let new = all.iter().rfind(|id| Some(**id) != self.plays);
        let Some(&one) = new.or(all.first()) else {
            return;
        };
        self.plays = Some(one);
        for id in all.into_iter().filter(|id| *id != one) {
            self.tell_body(id, |body| body.hush());
        }
    }

    fn set_timer(&mut self) {
        let now = Instant::now();
        let mut due = vec![self.desk.due(), self.screens];
        let watches = self.watch.is_some();
        let opens = self.opening.as_ref().is_some_and(|o| o.done.is_some());
        due.push((watches || opens).then(|| now + SOON));
        for open in self.open.values() {
            due.extend([open.word, open.aloud]);
            due.push(open.pane.with_body(|b| b.due()).flatten());
        }
        let hub = Some(system::window(self.remote.hub));
        let due = due.into_iter().flatten().min();
        if let Some(timer) = &self.timer {
            timer.set(due.map(|due| due.saturating_duration_since(now)));
        }
        // The other one goes off also while Windows has a loop of its own, as when a window is moved.
        // SAFETY: the window is this thread's.
        unsafe {
            match due {
                Some(due) => {
                    let wait = due.saturating_duration_since(now).as_millis() as u32;
                    SetTimer(hub, 1, wait.max(1), None);
                }
                None => {
                    let _ = KillTimer(hub, 1);
                }
            }
        }
    }
}

impl Drop for App {
    /// All at once, and none is given the focus.
    fn drop(&mut self) {
        for pane in self.open.values().map(|open| &open.pane).chain(&self.spare) {
            pane.end();
        }
    }
}

/// What became of the list beside the content.
fn is_open(name: &str, open: bool) -> String {
    if open {
        trf!("已打开{name}", "{name} shown")
    } else {
        trf!("已关闭{name}", "{name} hidden")
    }
}

fn has_place(subject: &Subject) -> bool {
    subject.path.is_some() || !subject.id.is_empty()
}

#[cfg(test)]
fn test_windows() -> Windows {
    let setup = Setup {
        config: Config::new("unused"),
        make: Box::new(|_| unreachable!()),
        opener: PathBuf::new(),
        open: "",
        said: Box::new(|_| {}),
    };
    Windows::new(setup).unwrap().0
}

#[test]
fn nobody_is_there_as_long_as_there_is_a_reason() {
    let windows = test_windows();
    let away = || APP.with(|a| a.borrow().as_ref().unwrap().away.clone());
    let says = |message, what: u32| {
        // SAFETY: to the window of this thread.
        unsafe { SendMessageW(windows.hub, message, Some(WPARAM(what as usize)), None) };
        away()
    };
    let (session, power) = (WM_WTSSESSION_CHANGE, WM_POWERBROADCAST);
    assert_eq!(says(session, WTS_SESSION_LOCK), [Away::Locked]);
    assert_eq!(says(session, WTS_SESSION_LOCK), [Away::Locked]);
    assert_eq!(says(power, PBT_APMSUSPEND), [Away::Locked, Away::Asleep]);
    // Awake again, it is still locked.
    assert_eq!(says(power, PBT_APMRESUMEAUTOMATIC), [Away::Locked]);
    assert_eq!(says(power, PBT_APMPOWERSTATUSCHANGE), [Away::Locked]);
    let apart = [Away::Locked, Away::Apart];
    assert_eq!(says(session, WTS_CONSOLE_DISCONNECT), apart);
    assert_eq!(says(session, WTS_REMOTE_CONNECT), [Away::Locked]);
    assert_eq!(says(session, WTS_SESSION_UNLOCK), []);
}

#[test]
fn canvas_creation_is_retried_once_then_quits_on_failure() {
    for failures in [1, 2] {
        let _windows = test_windows();
        pane::FAIL_CANVASES.set(failures);
        APP.with(|slot| {
            let mut app = slot.borrow_mut();
            let app = app.as_mut().unwrap();
            app.make(1);
            assert_eq!(pane::FAIL_CANVASES.get(), 0);
            assert_eq!(app.tools.is_some(), failures == 1);
        });
        let mut message = MSG::default();
        // Windows synthesizes WM_QUIT after earlier posted messages have been removed.
        let mut quit = false;
        for _ in 0..256 {
            // SAFETY: only drains this test thread's own queue.
            if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            if message.message == WM_QUIT {
                quit = true;
                break;
            }
        }
        assert_eq!(quit, failures == 2);
        if failures == 2 {
            assert_eq!(message.wParam.0, 1);
        }
    }
}

#[test]
fn following_before_the_first_draw_replaces_the_prepared_name() {
    let _windows = test_windows();
    let file = |name: &str| Subject {
        what: crate::desk::What::File,
        path: Some(format!(r"C:\{name}").into()),
        name: name.into(),
        title: name.into(),
        size: None,
        modified: None,
        id: Vec::new(),
    };
    APP.with(|slot| {
        let mut app = slot.borrow_mut();
        let app = app.as_mut().unwrap();
        // Leave both reads pending until the loading message is due.
        let now = Instant::now();
        app.desk.show(file("first.txt"), 1, Some(now), now);
        let id = app.desk.active().unwrap();
        app.make(id);
        app.stand();
        let pane = app.open[&id].pane.clone();
        assert!(pane.says().contains("first.txt"));
        app.desk.show(file("second.txt"), 1, None, now);
        let effects = app.desk.tick(app.desk.due().unwrap());
        app.act(effects);
        for text in [pane.with_body(|b| b.says()).unwrap(), pane.says()] {
            assert!(
                text.contains("second.txt") && !text.contains("first.txt"),
                "{text}"
            );
        }
    });
}

#[test]
fn beside_the_results_the_last_one_is_read_and_a_window_that_cannot_be_is_told() {
    use std::cell::Cell;

    /// Has three things to choose from, and something to write.
    struct Chooses(Rc<Cell<usize>>);

    impl body::Body for Chooses {
        fn draw(&self, _: &crate::Painter, _: body::Area) {}

        fn says(&self) -> String {
            "chooses".into()
        }

        fn press(&mut self, button: usize) -> Did {
            if button > 0 {
                return Did::Field;
            }
            Did::Menu(Menu {
                button,
                choices: ["a", "b", "c"].map(String::from).into(),
                now: Some(self.0.get()),
            })
        }

        fn chose(&mut self, choice: usize) -> Did {
            self.0.set(choice);
            Did::Redraw
        }
    }

    let (chosen, said) = (Rc::new(Cell::new(1)), Rc::new(RefCell::new(Vec::new())));
    let (chooses, says) = (chosen.clone(), said.clone());
    let setup = Setup {
        config: Config::new("unused"),
        make: Box::new(move |new| {
            assert!(new.beside);
            Box::new(Chooses(chooses.clone()))
        }),
        opener: PathBuf::new(),
        open: "",
        said: Box::new(move |s| says.borrow_mut().push(s)),
    };
    let _windows = Windows::new(setup).unwrap().0;
    let asks = |number| {
        Word::Order(Order::Beside {
            number,
            dark: number % 2 == 0,
            subject: Subject {
                what: crate::desk::What::File,
                path: Some(r"C:\a.txt".into()),
                name: "a.txt".into(),
                title: "a.txt".into(),
                size: None,
                modified: None,
                id: Vec::new(),
            },
        })
    };
    APP.with(|slot| {
        let mut app = slot.borrow_mut();
        let app = app.as_mut().unwrap();
        // Each counts, and one is read.
        app.words(vec![asks(1), asks(2), asks(3)]);
        assert_eq!((app.orders, app.loads.len()), (3, 1));
        app.tell_beside();
        assert_eq!(*said.borrow(), [], "nothing is seen yet");
        let load = *app.loads.keys().next().unwrap();
        let view = View {
            choice: 1,
            name: "a.txt".into(),
            state: State::Content(Default::default()),
            actual: None,
            changed: false,
            gone: false,
        };
        app.words(vec![Word::View(load, view)]);
        app.tell_beside();
        app.tell_beside();
        let window = app.open[&BESIDE].pane.window();
        assert_eq!(said.take(), [Said::Beside { number: 3, window }]);

        for next in [2, 0, 1] {
            app.press(BESIDE, Button::Own(0));
            assert_eq!(chosen.get(), next);
            assert!(app.menu.is_none(), "no menu opens");
        }
        app.press(BESIDE, Button::Own(1));

        app.words(vec![asks(4)]);
        app.press(BESIDE, Button::Own(0));
        assert_eq!(chosen.get(), 1, "another file is on its way");
        assert_eq!(app.loads.len(), 1, "and the one before is let go of");

        app.words(vec![Word::Order(Order::BesideOver)]);
        assert!(app.loads.is_empty() && !app.open.contains_key(&BESIDE));
        assert_eq!(app.spare.as_ref().unwrap().window(), window);
        // The device is gone, and there is no other.
        pane::FAIL_CANVASES.set(2);
        app.words(vec![asks(5)]);
        assert!(app.loads.is_empty() && app.open.is_empty());
        assert!(matches!(
            said.take()[..],
            [Said::NotBeside { number: 5, .. }]
        ));
        app.words(vec![asks(6)]);
        assert_eq!(app.open[&BESIDE].pane.window(), window, "but the next time");
        if !app.look.contrast {
            for (number, look) in [(7, LIGHT), (8, DARK)] {
                app.words(vec![asks(number)]);
                assert_eq!(app.look_of(BESIDE), look, "as FinalTools is");
                assert_eq!(app.look_of(1), app.look, "as Windows is");
            }
        }
    });
}

#[test]
fn what_is_open_is_written_anew_in_another_language() {
    let _windows = test_windows();
    let subject = Subject {
        what: crate::desk::What::File,
        path: Some(r"C:\a.txt".into()),
        name: "a.txt".into(),
        title: "a.txt".into(),
        size: None,
        modified: None,
        id: Vec::new(),
    };
    APP.with(|slot| {
        let mut app = slot.borrow_mut();
        let app = app.as_mut().unwrap();
        app.words(vec![Word::Order(Order::Beside {
            number: 1,
            dark: false,
            subject,
        })]);
        let load = *app.loads.keys().next().unwrap();
        let about = safe_read::facts::About::File;
        let card = safe_read::Card::of(Some(Why::Empty), about);
        let of = |state| View {
            choice: 1,
            name: "a.txt".into(),
            state,
            actual: None,
            changed: true,
            gone: false,
        };
        let says = |app: &App| app.open[&BESIDE].pane.says();
        for state in [State::Fetching, State::Card(card)] {
            app.words(vec![Word::View(load, of(state))]);
            app.draw(BESIDE);
            let before = says(app);
            assert!(lang::has_chinese(&before), "{before}");
            lang::with(lang::Lang::En, || app.reword());
            let after = says(app);
            assert!(!lang::has_chinese(&after), "{after}");
            app.reword();
            assert_eq!(says(app), before, "and back");
        }

        // What was asked stays, and what was said of what the person just did goes.
        app.ask(
            BESIDE,
            Address {
                to: "https://a.example".into(),
                says: vec![body::Remark::Foreign],
                is_mail: false,
                not: None,
            },
        );
        app.say(BESIDE, "已复制路径");
        lang::with(lang::Lang::En, || app.reword());
        let open = &app.open[&BESIDE];
        assert!(open.word.is_none() && open.pane.is_asking());
    });
}

#[test]
fn why_nothing_is_beside_the_results_is_said_again_in_another_language() {
    let said = Rc::new(RefCell::new(Vec::new()));
    let says = said.clone();
    let setup = Setup {
        config: Config::new("unused"),
        make: Box::new(|_| panic!("there is no file")),
        opener: PathBuf::new(),
        open: "",
        said: Box::new(move |s| says.borrow_mut().push(s)),
    };
    let _windows = Windows::new(setup).unwrap().0;
    APP.with(|slot| {
        let mut app = slot.borrow_mut();
        let app = app.as_mut().unwrap();
        app.not_beside(Unseen::Reading("x".into()));
        let trouble = |said: Vec<Said>| match &said[..] {
            [Said::NotBeside { number: 0, trouble }] => trouble.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(trouble(said.take()), "无法读取文件：x");
        lang::with(lang::Lang::En, || app.reword());
        assert_eq!(trouble(said.take()), "Couldn’t read the file: x");
        app.words(vec![Word::Order(Order::BesideOver)]);
        app.reword();
        assert_eq!(said.take(), [], "nobody wants to know any more");
    });
}

#[test]
fn a_window_nobody_sees_yet_comes_in_the_other_language() {
    let _windows = test_windows();
    APP.with(|slot| {
        let mut app = slot.borrow_mut();
        let app = app.as_mut().unwrap();
        let subject = Subject {
            what: crate::desk::What::File,
            path: Some(r"C:\a.txt".into()),
            name: "a.txt".into(),
            title: "a.txt".into(),
            size: None,
            modified: None,
            id: Vec::new(),
        };
        let now = Instant::now();
        app.desk.show(subject, 1, Some(now), now);
        let id = app.desk.active().unwrap();
        app.make(id);
        app.stand();
        let pane = app.open[&id].pane.clone();
        assert!(lang::has_chinese(&pane.says()));
        lang::with(lang::Lang::En, || {
            app.reword();
            let effects = app.desk.tick(app.desk.due().unwrap());
            app.act(effects);
            assert!(!lang::has_chinese(&pane.says()), "{}", pane.says());
        });
        pane.end();
    });
}

/// All that is written around the content.
fn text(window: &Window, subject: &Subject, view: &View, is_full: bool) -> Text {
    let mut notes = view.notes();
    // The content says it.
    match &view.state {
        State::Card(card) => {
            let why = card.why.as_ref().map(Why::text);
            notes.retain(|n| Some(n) != why.as_ref());
        }
        State::Loading | State::Fetching => notes.clear(),
        State::Content(_) => {}
    }
    if window.total > 1 {
        let total = trf!(
            zh: ("已选取 {} 个项目，这是第一个", window.total),
            en: (
                "{} selected. This is the first one.",
                lang::count(window.total, "item", "items")
            ),
        );
        notes.insert(0, total);
    }
    let path = match &subject.path {
        Some(path) => Location::parse(path).map_or_else(
            || visible(&path.to_string_lossy()),
            |location| visible(&location.shown()),
        ),
        None => visible(&subject.title),
    };
    Text {
        name: view.name.clone(),
        path,
        notes,
        act: view.action().map(|(_, says)| says),
        pinned: window.pinned,
        full: is_full,
        reload: true,
        copy: subject.path.is_some(),
        open: has_place(subject) && open::may(subject) == Kind::Plain,
    }
}

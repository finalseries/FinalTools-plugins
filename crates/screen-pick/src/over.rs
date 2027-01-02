//! The window over the whole desktop in which the person points at something, or drags around it.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lang::{tr, Text};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    GetMonitorInfoW, GetStockObject, InvalidateRect, MonitorFromPoint, RoundRect, SelectObject,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CALCRECT,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_NORMAL, HFONT, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_NOREPEAT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    LoadCursorW, PostMessageW, RegisterClassW, SetTimer, ShowWindow, IDC_CROSS, MA_NOACTIVATE, MSG,
    SW_SHOWNOACTIVATE, WM_APP, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::photo::{Canvas, Photo, LARGEST, LONGEST};
use crate::tree::{Rect, Tree};
use crate::uia::{windows, Uia, Window};
use crate::{around, kind, Control, Picked};

/// The longest side of the picture that the person is shown.
const SMALL: usize = 800;
/// What is read of a control at most, in characters, and how long that may take.
const WORDS: usize = 2_000;
const READING: Duration = Duration::from_millis(900);
/// A name longer than this is a paragraph, and is among the texts.
const NAME: usize = 200;
/// How long a press waits for the answer about the place it is at.
const WAIT: Duration = Duration::from_millis(600);
/// A browser begins to say what is in its page when it is asked for the first time: how long it is asked again, and how soon.
const AGAIN: Duration = Duration::from_secs(4);
const SOON: Duration = Duration::from_millis(80);

const DOCUMENT: i32 = 50030;
const PANE: i32 = 50033;
const WINDOW: i32 = 50032;

const ANSWERED: u32 = WM_APP + 1;
const ESC: i32 = 1;

const HINT: Text = Text::new(
    "点一下选中　·　拖动框一块　·　滚轮换大小　·　Esc 取消",
    "Click to choose  ·  Drag around an area  ·  Scroll for larger or smaller  ·  Esc to cancel",
);

const BLUE: COLORREF = COLORREF(0x00FF_8C3D);
const BLACK: COLORREF = COLORREF(0x0022_1F1E);
const WHITE: COLORREF = COLORREF(0x00FF_FFFF);

/// One of those under the pointer, each in the one before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Level {
    rect: Rect,
    kind: i32,
    name: String,
    secret: bool,
    /// Its number in the tree. None for a window that nothing was heard from.
    at: Option<usize>,
}

/// What the thread that asks the programs is to find out. Only the last matters.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Where {
    window: usize,
    x: i32,
    y: i32,
}

struct Read {
    window: usize,
    at: usize,
    place: Rect,
    to: Sender<Vec<String>>,
}

#[derive(Default)]
struct Desk {
    at: Option<Where>,
    /// The answer, and to what.
    found: Option<(Where, Vec<Level>)>,
    read: Option<Read>,
    is_over: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    bell: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shows the desktop as it is now and waits until something in it is chosen. None when the person wants nothing, or `stop` is
/// set. For a thread that has no windows.
pub fn pick(stop: &AtomicBool) -> io::Result<Option<Picked>> {
    let _sizes = Sizes::new();
    // In this order: a window that opens between the two is in neither.
    let all = Arc::new(windows());
    let photo = Photo::take()?;
    let shared = Arc::new(Shared::default());
    let mut over = Over::new(&photo, all.clone(), shared.clone())?;
    let to = over.window.0 .0 as isize;
    let helper = (shared.clone(), all.clone());
    std::thread::Builder::new()
        .name("screen-pick".into())
        .spawn(move || ask(&helper.0, &helper.1, to))?;
    let chosen = over.run(stop);
    let scale = over.scale;
    // Gone before the rest is done: it was chosen, and nothing more is to be seen here.
    drop(over);
    let picked = chosen.map(|chosen| finish(&photo, &all, &shared, chosen, scale));
    shared.desk().is_over = true;
    shared.bell.notify_all();
    picked.transpose()
}

enum Chosen {
    Level(usize, Level),
    Area(Rect),
}

fn finish(
    photo: &Photo,
    all: &[Window],
    shared: &Shared,
    chosen: Chosen,
    scale: f32,
) -> io::Result<Picked> {
    let (window, at, place, level) = match chosen {
        Chosen::Level(window, level) => (Some(window), level.at, level.rect, Some(level)),
        Chosen::Area(place) => {
            let (x, y) = (
                (place.left + place.right) / 2,
                (place.top + place.bottom) / 2,
            );
            (
                all.iter().position(|w| w.rect.has(x, y)),
                Some(0),
                place,
                None,
            )
        }
    };
    let cut = match (&level, window) {
        (Some(_), Some(window)) => {
            let line = (3.0 * scale).round() as i32;
            let cut = around(&place, &all[window].rect, scale);
            photo.cut(&cut, Some((&place, line)))?
        }
        _ => photo.cut(&place, None)?,
    };
    let (png, width, height) = cut.png(LONGEST, LARGEST)?;
    let (small, ..) = cut.png(SMALL, LARGEST)?;
    let mut texts = Vec::new();
    if let (Some(window), Some(at)) = (window, at) {
        let (to, from) = channel();
        shared.desk().read = Some(Read {
            window,
            at,
            place,
            to,
        });
        shared.bell.notify_all();
        // One question may be waited for a while after the time is up.
        texts = from.recv_timeout(READING * 2).unwrap_or_default();
    }
    let window = window.map(|w| &all[w]);
    Ok(Picked {
        png,
        width,
        height,
        small,
        control: level.map(Level::control),
        program: window.and_then(Window::program).unwrap_or_default(),
        title: window.map(Window::title).unwrap_or_default(),
        texts,
    })
}

/// True sizes for this thread, and what it had afterwards.
struct Sizes(DPI_AWARENESS_CONTEXT);

impl Sizes {
    fn new() -> Sizes {
        // SAFETY: about this thread alone.
        Sizes(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for Sizes {
    fn drop(&mut self) {
        // SAFETY: what it was before.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

/// The thread that asks the programs: one may take its time, and the pointer does not wait for it.
fn ask(shared: &Shared, all: &[Window], to: isize) {
    let _sizes = Sizes::new();
    // SAFETY: this thread's own, and ended below.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    if let Ok(uia) = Uia::new() {
        answer(shared, all, to, &uia);
    }
    // SAFETY: nothing of it is left.
    unsafe { CoUninitialize() };
}

fn answer(shared: &Shared, all: &[Window], to: isize, uia: &Uia) {
    // With when it was asked for the first time.
    let mut trees: HashMap<usize, (Option<Tree<Uia>>, Instant)> = HashMap::new();
    let look = |window: usize| (uia.tree(&all[window]).ok(), Instant::now());
    let (mut done, mut again): (Option<Where>, bool) = (None, false);
    loop {
        let (at, read) = {
            let mut desk = shared.desk();
            loop {
                if desk.is_over {
                    return;
                }
                if desk.read.is_some() || desk.at != done {
                    break;
                }
                if !again {
                    desk = shared
                        .bell
                        .wait(desk)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                }
                let waited = shared.bell.wait_timeout(desk, SOON);
                let (back, time) = waited.unwrap_or_else(PoisonError::into_inner);
                desk = back;
                if time.timed_out() {
                    break;
                }
            }
            (desk.at, desk.read.take())
        };
        if let Some(read) = read {
            let (tree, _) = trees
                .entry(read.window)
                .or_insert_with(|| look(read.window));
            let began = Instant::now();
            let over = &all[..read.window];
            let seen = |r: &Rect| {
                let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                !over.iter().any(|w| w.rect.has(x, y))
            };
            let going = || began.elapsed() < READING;
            let texts = tree
                .as_mut()
                .map(|t| t.texts(read.at, &read.place, WORDS, seen, going));
            let _ = read.to.send(texts.unwrap_or_default());
            continue;
        }
        let Some(at) = at else {
            // Over no window there is nothing to ask until the pointer is somewhere else.
            (done, again) = (None, false);
            continue;
        };
        let (tree, since) = trees.entry(at.window).or_insert_with(|| look(at.window));
        let Some(tree) = tree else {
            (done, again) = (Some(at), false);
            continue;
        };
        let going = || {
            let desk = shared.desk();
            !desk.is_over && desk.at == Some(at) && desk.read.is_none()
        };
        let Some(levels) = tree.at(at.x, at.y, going) else {
            continue;
        };
        done = Some(at);
        let last = levels[levels.len() - 1];
        // Anything else has nothing in it because there is nothing.
        let may = |kind| [DOCUMENT, PANE, WINDOW].contains(&kind);
        again = since.elapsed() < AGAIN && tree.ask_again(last, may);
        let level = |l: &usize| {
            let facts = tree.facts(*l).clone();
            Level {
                rect: facts.rect,
                kind: facts.kind,
                name: facts.name,
                secret: facts.secret,
                at: Some(*l),
            }
        };
        shared.desk().found = Some((at, levels.iter().map(level).collect()));
        // SAFETY: a window that is gone is an error, and nothing else.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), ANSWERED, WPARAM(0), LPARAM(0)) };
    }
}

/// What the pointer is over and what the person does with it, without a window.
struct Aim {
    x: i32,
    y: i32,
    window: Option<usize>,
    levels: Vec<Level>,
    /// So many levels above the smallest one.
    up: usize,
    /// Where the button went down, and whether the pointer has left that place since.
    from: Option<(i32, i32, bool)>,
}

impl Aim {
    /// Until the program has answered, what is known already and is at this place too.
    fn moves(&mut self, x: i32, y: i32, all: &[Window], far: i32) {
        (self.x, self.y) = (x, y);
        if let Some((from_x, from_y, is_dragged)) = &mut self.from {
            *is_dragged |= (x - *from_x).abs() > far || (y - *from_y).abs() > far;
            return;
        }
        let window = all.iter().position(|w| w.rect.has(x, y));
        if window != self.window {
            self.window = window;
            self.up = 0;
            self.levels = window
                .map(|w| all[w].rect)
                .into_iter()
                .map(Level::window)
                .collect();
        }
        let before = self.levels.len();
        while self.levels.len() > 1 && self.levels.last().is_some_and(|l| !l.rect.has(x, y)) {
            self.levels.pop();
        }
        // What was meant stays what is lit as long as the pointer is in it.
        self.up = self.up.saturating_sub(before - self.levels.len());
    }

    fn hears(&mut self, levels: Vec<Level>) {
        if self.levels.last().map(|l| l.rect) != levels.last().map(|l| l.rect) {
            let lit = (self.up > 0).then(|| self.lit().map(|l| l.rect)).flatten();
            let same = levels.iter().rposition(|l| Some(l.rect) == lit);
            self.up = same.map_or(0, |same| levels.len() - 1 - same);
        }
        self.levels = levels;
    }

    fn turns(&mut self, up: bool) {
        let most = self.levels.len().saturating_sub(1);
        self.up = if up {
            self.up + 1
        } else {
            self.up.saturating_sub(1)
        }
        .min(most);
    }

    fn lit(&self) -> Option<&Level> {
        self.levels.iter().rev().nth(self.up)
    }

    fn dragged(&self) -> Option<Rect> {
        let (x, y, true) = self.from? else {
            return None;
        };
        Some(Rect {
            left: x.min(self.x),
            top: y.min(self.y),
            right: x.max(self.x),
            bottom: y.max(self.y),
        })
    }
}

impl Level {
    fn window(rect: Rect) -> Level {
        Level {
            rect,
            kind: WINDOW,
            ..Level::default()
        }
    }

    /// What is told of it. What a program calls a box for a password could be anything.
    fn control(self) -> Control {
        let name = if self.secret { "" } else { &self.name };
        Control {
            kind: self.kind,
            name: name.chars().take(NAME).collect(),
        }
    }
}

struct Own(HWND);

impl Drop for Own {
    fn drop(&mut self) {
        // SAFETY: this thread's own window.
        unsafe {
            let _ = UnregisterHotKey(Some(self.0), ESC);
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Over<'a> {
    photo: &'a Photo,
    dark: Canvas,
    /// What is on the screen now.
    back: Canvas,
    window: Own,
    all: Arc<Vec<Window>>,
    shared: Arc<Shared>,
    aim: Aim,
    screen: HMONITOR,
    /// The screen the pointer is on, and how large a unit is there.
    place: Rect,
    scale: f32,
    /// Since when a press waits for the answer about its place.
    pressed: Option<Instant>,
    /// What was drawn over the dark picture, to be drawn again when it changes.
    drawn: Vec<Rect>,
}

impl<'a> Over<'a> {
    fn new(photo: &'a Photo, all: Arc<Vec<Window>>, shared: Arc<Shared>) -> io::Result<Self> {
        let name = w!("FinalToolsScreenPick");
        // SAFETY: a class and a window of this thread; that the class is there already is no harm.
        let window = unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(told),
                hInstance: GetModuleHandleW(None)?.into(),
                hCursor: LoadCursorW(None, IDC_CROSS)?,
                lpszClassName: name,
                ..WNDCLASSW::default()
            };
            RegisterClassW(&class);
            let place = &photo.place;
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                name,
                PCWSTR::null(),
                WS_POPUP,
                place.left,
                place.top,
                place.width(),
                place.height(),
                None,
                None,
                Some(class.hInstance),
                None,
            )?
        };
        let mut over = Over {
            dark: photo.dark()?,
            back: photo.dark()?,
            photo,
            window: Own(window),
            all,
            shared,
            aim: Aim {
                x: i32::MIN,
                y: i32::MIN,
                window: None,
                levels: Vec::new(),
                up: 0,
                from: None,
            },
            screen: HMONITOR::default(),
            place: photo.place,
            scale: 1.0,
            pressed: None,
            drawn: Vec::new(),
        };
        let mut at = POINT::default();
        // SAFETY: only says where the pointer is.
        unsafe { GetCursorPos(&mut at)? };
        over.moves(at.x, at.y);
        // SAFETY: this thread's own window. Without the key there is still the other button to end it with.
        unsafe {
            let _ = RegisterHotKey(Some(window), ESC, MOD_NOREPEAT, VK_ESCAPE.0.into());
            SetTimer(Some(window), 1, 50, None);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        Ok(over)
    }

    /// All that it is told comes through here: nothing of it is sent, only posted.
    fn run(&mut self, stop: &AtomicBool) -> Option<Chosen> {
        let mut told = MSG::default();
        loop {
            // SAFETY: this thread's messages.
            if unsafe { GetMessageW(&mut told, None, 0, 0) }.0 <= 0 {
                return None;
            }
            let at = |n: isize| {
                let (x, y) = (n as i16, (n >> 16) as i16);
                (
                    i32::from(x) + self.photo.place.left,
                    i32::from(y) + self.photo.place.top,
                )
            };
            match told.message {
                WM_MOUSEMOVE => {
                    let (x, y) = at(told.lParam.0);
                    // Once pressed, it is about that place.
                    if self.pressed.is_none() {
                        self.moves(x, y);
                    }
                }
                WM_LBUTTONDOWN if self.pressed.is_none() => {
                    let (x, y) = at(told.lParam.0);
                    self.moves(x, y);
                    self.aim.from = Some((x, y, false));
                    // SAFETY: this thread's own window.
                    unsafe { SetCapture(self.window.0) };
                }
                WM_LBUTTONUP if self.aim.from.is_some() => {
                    let (x, y) = at(told.lParam.0);
                    self.moves(x, y);
                    // SAFETY: taken above.
                    let _ = unsafe { ReleaseCapture() };
                    let dragged = self.aim.dragged();
                    self.aim.from = None;
                    if let Some(dragged) = dragged {
                        let place = dragged.within(&self.photo.place);
                        if place.width().min(place.height()) >= self.units(8.0) {
                            return Some(Chosen::Area(place));
                        }
                        // That was nothing: it goes on.
                        self.goes(x, y);
                    } else {
                        self.pressed = Some(Instant::now());
                    }
                }
                WM_RBUTTONUP => {
                    // With nothing begun it is the end.
                    self.aim.from.take()?;
                    // SAFETY: taken above.
                    let _ = unsafe { ReleaseCapture() };
                    self.goes(self.aim.x, self.aim.y);
                }
                WM_MOUSEWHEEL if self.aim.from.is_none() && self.pressed.is_none() => {
                    self.aim.turns((told.wParam.0 >> 16) as i16 > 0);
                    self.show();
                }
                WM_HOTKEY | WM_DISPLAYCHANGE => return None,
                ANSWERED => self.hears(),
                WM_PAINT => self.paint(),
                WM_TIMER if stop.load(Ordering::Relaxed) => return None,
                // SAFETY: as it came.
                _ => unsafe {
                    DispatchMessageW(&told);
                },
            }
            if let Some(pressed) = self.pressed {
                let asked = self.shared.desk();
                let is_heard = match (&asked.at, &asked.found) {
                    (Some(at), Some((of, _))) => at == of,
                    (None, _) => true,
                    _ => false,
                };
                drop(asked);
                if is_heard || pressed.elapsed() > WAIT {
                    // It may have come while the button was down, or be told of only after this.
                    self.hears();
                    if let (Some(window), Some(lit)) = (self.aim.window, self.aim.lit()) {
                        return Some(Chosen::Level(window, lit.clone()));
                    }
                    self.pressed = None;
                }
            }
        }
    }

    fn units(&self, n: f32) -> i32 {
        (n * self.scale).round() as i32
    }

    fn moves(&mut self, x: i32, y: i32) {
        if (self.aim.x, self.aim.y) == (x, y) && self.aim.from.is_none() {
            return;
        }
        self.goes(x, y);
    }

    /// Also to where it is already, once what was dragged is over: what is there was not looked for meanwhile.
    fn goes(&mut self, x: i32, y: i32) {
        // SAFETY: only asks, and says how much room there is.
        unsafe {
            let screen = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            if screen != self.screen {
                self.screen = screen;
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..MONITORINFO::default()
                };
                if GetMonitorInfoW(screen, &mut info).as_bool() {
                    self.place = info.rcWork.into();
                }
                let (mut dpi, mut same) = (96, 96);
                let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
                self.scale = dpi as f32 / 96.0;
            }
        }
        self.aim.moves(x, y, &self.all, self.units(4.0));
        if self.aim.from.is_none() {
            let at = self.aim.window.map(|window| Where { window, x, y });
            self.shared.desk().at = at;
            self.shared.bell.notify_all();
        }
        self.show();
    }

    fn hears(&mut self) {
        let desk = self.shared.desk();
        let found = desk.found.as_ref().filter(|(of, _)| Some(*of) == desk.at);
        let Some(levels) = found.map(|(_, levels)| levels.clone()) else {
            return;
        };
        drop(desk);
        if self.aim.from.is_none() {
            self.aim.hears(levels);
            self.show();
        }
    }

    /// Draws what has changed.
    fn show(&mut self) {
        let before = std::mem::take(&mut self.drawn);
        // SAFETY: bitmaps and a window of this thread.
        unsafe {
            for r in &before {
                self.copy(&self.dark, r);
            }
            let (lit, words) = match self.aim.dragged() {
                Some(dragged) => {
                    let (w, h) = (dragged.width(), dragged.height());
                    (Some(dragged), format!("{w} × {h}"))
                }
                None => match self.aim.lit() {
                    Some(level) => (Some(level.rect), label(level)),
                    None => (None, String::new()),
                },
            };
            if let Some(lit) = lit.filter(|l| !l.is_empty()) {
                self.copy(&self.photo.light, &lit);
                let line = self.units(2.0).max(1);
                // Around it, and where there is no more room in it.
                let outer = grown(&lit, line).within(&self.photo.place);
                self.edge(&outer, line);
                self.drawn.push(outer);
                self.label(&words, &outer);
            }
            self.hint();
            for r in before.iter().chain(&self.drawn) {
                let r = self.here(r);
                let _ = InvalidateRect(Some(self.window.0), Some(&r), false);
            }
        }
    }

    /// In the window, which begins at zero.
    fn here(&self, r: &Rect) -> RECT {
        let from = &self.photo.place;
        RECT {
            left: r.left - from.left,
            top: r.top - from.top,
            right: r.right - from.left,
            bottom: r.bottom - from.top,
        }
    }

    unsafe fn copy(&self, from: &Canvas, r: &Rect) {
        let (at, to) = (self.here(r), self.back.dc);
        let _ = BitBlt(
            to,
            at.left,
            at.top,
            r.width(),
            r.height(),
            Some(from.dc),
            at.left,
            at.top,
            SRCCOPY,
        );
    }

    unsafe fn edge(&self, outer: &Rect, line: i32) {
        let r = self.here(outer);
        let brush = CreateSolidBrush(BLUE);
        for side in [
            RECT {
                bottom: r.top + line,
                ..r
            },
            RECT {
                top: r.bottom - line,
                ..r
            },
            RECT {
                right: r.left + line,
                ..r
            },
            RECT {
                left: r.right - line,
                ..r
            },
        ] {
            FillRect(self.back.dc, &side, brush);
        }
        let _ = DeleteObject(brush.into());
    }

    /// Above it, or below it, or in it: where there is room on the screen.
    unsafe fn label(&mut self, words: &str, lit: &Rect) {
        let Some((w, h, font)) = self.size(words, 13.0, 360.0) else {
            return;
        };
        let (gap, all) = (self.units(6.0), self.place);
        let top = if lit.top - gap - h >= all.top {
            lit.top - gap - h
        } else if lit.bottom + gap + h <= all.bottom {
            lit.bottom + gap
        } else {
            lit.top.max(all.top) + gap
        };
        let left = lit.left.min(all.right - w - gap).max(all.left + gap);
        self.pill(words, left, top, w, h, font, BLUE);
    }

    /// At the top of the screen, and at the bottom when the pointer is there.
    unsafe fn hint(&mut self) {
        let words = HINT.s();
        let Some((w, h, font)) = self.size(words, 14.0, 900.0) else {
            return;
        };
        let (gap, all) = (self.units(24.0), self.place);
        let is_near = self.aim.y < all.top + gap * 2 + h;
        let top = if is_near {
            all.bottom - gap - h
        } else {
            all.top + gap
        };
        let left = (all.left + all.right - w) / 2;
        self.pill(words, left, top, w, h, font, BLACK);
    }

    unsafe fn size(&self, words: &str, size: f32, most: f32) -> Option<(i32, i32, HFONT)> {
        if words.is_empty() {
            return None;
        }
        let font = CreateFontW(
            -self.units(size),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let before = SelectObject(self.back.dc, font.into());
        let mut text: Vec<u16> = words.encode_utf16().collect();
        let mut room = RECT::default();
        let how = DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX;
        DrawTextW(self.back.dc, &mut text, &mut room, how);
        SelectObject(self.back.dc, before);
        let (x, y) = (self.units(12.0), self.units(6.0));
        let most = self.units(most).min(self.place.width() - self.units(24.0));
        Some(((room.right + 2 * x).min(most), room.bottom + 2 * y, font))
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn pill(
        &mut self,
        words: &str,
        left: i32,
        top: i32,
        w: i32,
        h: i32,
        font: HFONT,
        ground: COLORREF,
    ) {
        let place = Rect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        let r = self.here(&place);
        let dc = self.back.dc;
        let brush = CreateSolidBrush(ground);
        let before = [
            SelectObject(dc, brush.into()),
            SelectObject(dc, GetStockObject(NULL_PEN)),
            SelectObject(dc, font.into()),
        ];
        let round = self.units(10.0);
        // Without a pen it is a dot less at the right and below.
        let _ = RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, round, round);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, WHITE);
        let side = self.units(12.0);
        let mut room = RECT {
            left: r.left + side,
            right: r.right - side + 1,
            ..r
        };
        let mut text: Vec<u16> = words.encode_utf16().collect();
        let how = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        DrawTextW(dc, &mut text, &mut room, how);
        for one in before {
            SelectObject(dc, one);
        }
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(font.into());
        self.drawn.push(place);
    }

    fn paint(&self) {
        let mut about = PAINTSTRUCT::default();
        // SAFETY: this thread's own window, and the painting that was begun is ended.
        unsafe {
            let to = BeginPaint(self.window.0, &mut about);
            let r = about.rcPaint;
            let _ = BitBlt(
                to,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(self.back.dc),
                r.left,
                r.top,
                SRCCOPY,
            );
            let _ = EndPaint(self.window.0, &about);
        }
    }
}

fn grown(r: &Rect, by: i32) -> Rect {
    Rect {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    }
}

fn label(level: &Level) -> String {
    if level.secret {
        return tr!(
            "密码框：里面的内容不会读取",
            "Password box: what is in it is not read"
        )
        .into();
    }
    let name = level.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(60).collect();
    match (kind(level.kind), name.is_empty()) {
        ("", true) => format!("{} × {}", level.rect.width(), level.rect.height()),
        ("", false) => name,
        (kind, true) => kind.into(),
        (kind, false) => format!("{kind}  {name}"),
    }
}

unsafe extern "system" fn told(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match what {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        // It is over all screens, whatever their units are.
        WM_DPICHANGED => LRESULT(0),
        // SAFETY: as it came.
        _ => unsafe { DefWindowProcW(window, what, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn level(at: usize, rect: Rect) -> Level {
        Level {
            rect,
            kind: 50000,
            at: Some(at),
            ..Level::default()
        }
    }

    /// The thread that asks rests while there is nothing to ask, wherever the pointer was before.
    #[test]
    fn over_no_window_nothing_is_done() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{FILETIME, HANDLE};
        use windows::Win32::System::Threading::GetThreadTimes;

        let shared = Arc::new(Shared::default());
        let all = vec![Window {
            handle: 0,
            rect: rect(0, 0, 100, 100),
            process: 0,
        }];
        let helper = shared.clone();
        let thread = std::thread::spawn(move || ask(&helper, &all, 0));
        let spent = || {
            let mut times = [FILETIME::default(); 4];
            let [made, ended, kernel, user] = &mut times;
            // SAFETY: the thread is there as long as its handle, and all four are written to.
            unsafe { GetThreadTimes(HANDLE(thread.as_raw_handle()), made, ended, kernel, user) }
                .unwrap();
            let long = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            Duration::from_nanos(100 * (long(times[2]) + long(times[3])))
        };
        let goes = |at| {
            shared.desk().at = at;
            shared.bell.notify_all();
            std::thread::sleep(Duration::from_millis(700));
        };
        goes(Some(Where {
            window: 0,
            x: 1,
            y: 1,
        }));
        let before = spent();
        goes(None);
        let spent = spent() - before;
        shared.desk().is_over = true;
        shared.bell.notify_all();
        thread.join().unwrap();
        assert!(spent < Duration::from_millis(200), "{spent:?}");
    }

    fn aim() -> (Aim, Vec<Window>) {
        let window = |handle, rect| Window {
            handle,
            rect,
            process: 1,
        };
        let all = vec![
            window(1, rect(0, 0, 100, 100)),
            window(2, rect(0, 0, 500, 500)),
        ];
        let aim = Aim {
            x: -1,
            y: -1,
            window: None,
            levels: Vec::new(),
            up: 0,
            from: None,
        };
        (aim, all)
    }

    #[test]
    fn until_it_answers_what_is_known_is_lit() {
        let (mut aim, all) = aim();
        aim.moves(200, 200, &all, 4);
        assert_eq!(
            (aim.window, aim.lit().unwrap().rect),
            (Some(1), all[1].rect)
        );
        let found = vec![
            level(0, all[1].rect),
            level(1, rect(150, 150, 400, 400)),
            level(2, rect(190, 190, 210, 210)),
        ];
        aim.hears(found);
        assert_eq!(aim.lit().unwrap().at, Some(2));
        // Out of the smallest, and still in what it is in.
        aim.moves(220, 220, &all, 4);
        assert_eq!(aim.lit().unwrap().at, Some(1));
        // The window in front is another.
        aim.moves(50, 50, &all, 4);
        assert_eq!((aim.window, aim.levels.len()), (Some(0), 1));
        aim.moves(900, 900, &all, 4);
        assert_eq!((aim.window, aim.lit()), (None, None));
    }

    #[test]
    fn the_wheel_goes_up_and_down_and_what_it_chose_stays() {
        let (mut aim, all) = aim();
        aim.moves(200, 200, &all, 4);
        let row = level(1, rect(150, 150, 400, 400));
        let found = |last| vec![level(0, all[1].rect), row.clone(), last];
        aim.hears(found(level(2, rect(190, 190, 210, 210))));
        aim.turns(true);
        assert_eq!(aim.lit().unwrap().at, Some(1));
        // At another thing in the same row, it is still the row.
        aim.moves(220, 220, &all, 4);
        assert_eq!(aim.lit().unwrap().at, Some(1));
        aim.hears(found(level(3, rect(215, 190, 230, 240))));
        aim.turns(false);
        assert_eq!(aim.lit().unwrap().at, Some(3));
        for _ in 0..9 {
            aim.turns(true);
        }
        assert_eq!(aim.lit().unwrap().at, Some(0));
    }

    #[test]
    fn a_press_that_trembles_is_no_area() {
        let (mut aim, all) = aim();
        aim.moves(200, 200, &all, 4);
        aim.from = Some((200, 200, false));
        aim.moves(203, 197, &all, 4);
        assert_eq!(aim.dragged(), None);
        aim.moves(150, 260, &all, 4);
        assert_eq!(aim.dragged(), Some(rect(150, 200, 200, 260)));
        // Back at where it began it is an area still, if a small one.
        aim.moves(201, 201, &all, 4);
        assert_eq!(aim.dragged(), Some(rect(200, 200, 201, 201)));
    }

    #[test]
    fn a_label_says_what_it_is_and_nothing_of_a_password() {
        lang::with(lang::Lang::En, || {
            let mut one = level(0, rect(0, 0, 30, 20));
            assert_eq!(label(&one), "Button");
            one.name = "Save\n  all".into();
            assert_eq!(label(&one), "Button  Save all");
            one.kind = PANE;
            assert_eq!(label(&one), "Save all");
            one.name.clear();
            assert_eq!(label(&one), "30 × 20");
            (one.secret, one.name) = (true, "hunter2".into());
            assert!(!label(&one).contains("hunter2"));
            assert_eq!(one.clone().control().name, "");
            one.secret = false;
            assert_eq!(one.control().name, "hunter2");
        });
    }
}

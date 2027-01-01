//! The windows: the ring itself, and what is said after. They live on a thread that does nothing else, so that a drag never
//! waits for work.

use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use windows::core::{implement, w, Ref, Result};
use windows::Win32::Foundation::{
    COLORREF, HWND, LPARAM, LRESULT, POINT, POINTL, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, DIB_RGB_COLORS, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRegisteredRawInputDevices, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT,
    RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::draw::{self, Painter, Scene};
use crate::hold::{self, Hold, Quiet};
use crate::motion::Motion;
use crate::taps::{Key, Turn as Tap};
use crate::{shape, Hears, Keys, Next, Part, Say, MOST};

const CLASS: windows::core::PCWSTR = w!("FinalToolsDragRing");
/// There is something in the channel.
const TOLD: u32 = WM_APP;
/// The ring is of no use for what is dragged.
const AWAY: u32 = WM_APP + 1;
/// The timer, as often as Windows has one: about 64 times a second.
const MOVES: usize = 1;
const STEP: u32 = 10;
/// The timer for Ctrl that is down for the second time: one that is let go at once, or is for another key, opens no ring.
const TWICE: usize = 3;
const WAIT: u32 = 150;
/// How long it is there after the last that was said, when that was the end of it, and when nothing more comes.
const DONE: Duration = Duration::from_millis(3_500);
const FAILED: Duration = Duration::from_millis(8_000);
const ASK: Duration = Duration::from_millis(20_000);
const SILENT: Duration = Duration::from_millis(10_000);
const OPENS: Duration = Duration::from_millis(1_600);

pub enum Do {
    Say(Say),
    Here,
    Dark(bool),
    /// Whether Windows gave them is told there.
    Hold(Option<Keys>, bool, Vec<String>, SyncSender<bool>),
    Takes(Vec<Part>, usize, u8, (i32, i32)),
    End,
}

pub struct Link {
    window: isize,
    words: Sender<Do>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    pub fn tell(&self, what: Do) {
        if self.words.send(what).is_ok() {
            // SAFETY: the window's thread ends with this link; a number of none does nothing.
            let _ =
                unsafe { PostMessageW(Some(HWND(self.window as _)), TOLD, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.tell(Do::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// `rings`: whether there is a ring for what is dragged.
pub fn start(hears: Box<dyn Hears>, rings: bool) -> io::Result<Link> {
    let (words, heard) = channel();
    let (ready, is_ready) = sync_channel(1);
    let thread = std::thread::spawn(move || {
        // SAFETY: the thread is new and has nothing of its own yet.
        match unsafe { open(hears, heard, rings) } {
            Ok(target) => {
                let window = with(|s| s.windows[RING]);
                let _ = ready.send(Ok(window.0 as isize));
                // SAFETY: as above.
                unsafe { run(window, target) };
            }
            Err(e) => {
                let _ = ready.send(Err(io::Error::from(e)));
            }
        }
    });
    let window = is_ready
        .recv()
        .unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))?;
    Ok(Link {
        window,
        words,
        thread: Some(thread),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    /// There, but not to be seen: it may not be files that are dragged.
    Waits,
    /// The files are over it.
    Seen,
    /// They were, and may come back: it is there for as long as Ctrl is held.
    Stays,
    /// There are no files: it is there for as long as the hotkey is held.
    Held,
}

/// A ring that is seen, or what is left of one.
struct Disc {
    parts: Vec<Part>,
    /// How many files there are.
    files: usize,
    motion: Motion,
    say: Option<Say>,
    opened: Instant,
    /// When that was said, or it was dropped.
    said: Instant,
    /// The middle.
    at: (i32, i32),
    scale: f32,
    /// Files are over it as far as this.
    reach: Option<f32>,
    /// There is a picture of it as it is now.
    is_drawn: bool,
    /// Moves with the ring when it becomes the other window.
    background: draw::Background,
}

struct State {
    hears: Box<dyn Hears>,
    heard: Receiver<Do>,
    painter: Painter,
    dark: bool,
    /// Where the button went down, with Ctrl.
    down: Option<POINT>,
    phase: Phase,
    /// The window files are dragged to, and that of what is said after.
    windows: [HWND; 2],
    discs: [Option<Disc>; 2],
    /// Of the ring that waits.
    middle: (i32, i32),
    scale: f32,
    reach: f32,
    files: Vec<PathBuf>,
    chosen: Option<usize>,
    /// How it goes on is not to be seen, only how it ends.
    is_quiet: bool,
    /// When everything moved last.
    moved: Instant,
    /// Whether this key or button is down.
    held: fn(u16) -> bool,
    hold: Option<Hold>,
    /// Where Ctrl went down for the second time.
    from: POINT,
    /// While the hotkey is held.
    quiet: Option<Quiet>,
}

/// Which of the two.
const RING: usize = 0;
const AFTER: usize = 1;

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

/// Nothing in it may have Windows call one of these windows.
fn with<T>(what: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|s| what(s.as_mut().expect("set before there is a window's message")))
}

/// # Safety
/// Once for a thread.
unsafe fn open(
    hears: Box<dyn Hears>,
    heard: Receiver<Do>,
    rings: bool,
) -> Result<Option<IDropTarget>> {
    // SAFETY: all of it is of this thread.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(hear),
            hInstance: module.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_HAND)?,
            ..WNDCLASSW::default()
        };
        // It is there already when a ring was here before.
        RegisterClassW(&class);
        let make = || {
            let how = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let module = Some(module.into());
            CreateWindowExW(
                how, CLASS, None, WS_POPUP, 0, 0, 1, 1, None, None, module, None,
            )
        };
        let windows = [make()?, make()?];
        let ring = windows[RING];
        STATE.set(Some(State {
            hears,
            heard,
            painter: Painter::default(),
            dark: false,
            down: None,
            phase: Phase::Hidden,
            windows,
            discs: [None, None],
            middle: (0, 0),
            scale: 1.0,
            reach: 0.0,
            files: Vec::new(),
            chosen: None,
            is_quiet: false,
            moved: Instant::now(),
            held,
            hold: None,
            from: POINT::default(),
            quiet: None,
        }));
        if !rings {
            return Ok(None);
        }
        let target: IDropTarget = Target.into();
        RegisterDragDrop(ring, &target)?;
        listen(MOUSE, RIDEV_INPUTSINK, ring)?;
        Ok(Some(target))
    }
}

/// Their numbers among what is listened to.
const MOUSE: u16 = 2;
const KEYS: u16 = 6;

/// # Safety
/// `ring` is of this thread.
unsafe fn listen(what: u16, how: RAWINPUTDEVICE_FLAGS, ring: HWND) -> Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: what,
        dwFlags: how,
        hwndTarget: ring,
    };
    // SAFETY: the list is there for the call.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

/// The window of this process that hears the keyboard. There is one at most, whoever asked last.
fn who_hears_keys() -> Option<HWND> {
    let each = size_of::<RAWINPUTDEVICE>() as u32;
    let mut needs = 0;
    // SAFETY: only the number is asked for.
    unsafe { GetRegisteredRawInputDevices(None, &mut needs, each) };
    loop {
        let mut all = vec![RAWINPUTDEVICE::default(); needs as usize + 1];
        let had = all.len() as u32;
        needs = had;
        // SAFETY: no more is written than there is room for.
        let count =
            unsafe { GetRegisteredRawInputDevices(Some(all.as_mut_ptr()), &mut needs, each) };
        if let Some(all) = all.get(..count as usize) {
            let keys = all.iter().find(|d| (d.usUsagePage, d.usUsage) == (1, KEYS));
            return keys.map(|d| d.hwndTarget);
        }
        if needs <= had {
            // It is not for want of room. What is not known is taken for another's.
            return Some(HWND::default());
        }
    }
}

/// Whether the ring hears the keyboard, and whether it does from now on. Another window that does keeps it, and then Esc is only
/// asked for.
pub fn hears_keys(ring: HWND, hears: bool) -> bool {
    let who = who_hears_keys();
    // SAFETY: a window of this thread.
    unsafe {
        match who {
            None if hears => listen(KEYS, RIDEV_INPUTSINK, ring).is_ok(),
            Some(who) if !hears && who == ring => {
                let _ = listen(KEYS, RIDEV_REMOVE, HWND::default());
                false
            }
            _ => who == Some(ring),
        }
    }
}

/// The keyboard is heard while files are away from the ring, for Esc, or while Ctrl may be pressed twice, and else not.
/// Called after either has changed.
fn hears() {
    let (ring, needs) = with(|s| {
        let needs = s.phase == Phase::Stays || s.hold.as_ref().is_some_and(Hold::hears_keys);
        (s.windows[RING], needs)
    });
    hears_keys(ring, needs);
}

/// Whether the hotkey is for the ring now.
fn looks() -> bool {
    let is_on = with(|s| s.hold.as_mut().is_some_and(Hold::look));
    hears();
    is_on
}

/// # Safety
/// After [`open`], on its thread.
unsafe fn run(ring: HWND, target: Option<IDropTarget>) {
    // SAFETY: as above.
    unsafe {
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if target.is_some() {
            let _ = listen(MOUSE, RIDEV_REMOVE, HWND::default());
            let _ = RevokeDragDrop(ring);
        }
        drop(target);
        let hold = with(|s| (s.hold.take(), s.quiet.take()));
        drop(hold);
        hears_keys(ring, false);
        for window in with(|s| s.windows) {
            let _ = DestroyWindow(window);
        }
        STATE.set(None);
        OleUninitialize();
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_INPUT => match input(HRAWINPUT(l.0 as _)) {
            Some(Input::Mouse(buttons)) => {
                if buttons & PRESSES != 0 {
                    clicked(buttons);
                }
                moved(buttons);
            }
            Some(Input::Key(key, is_down)) => {
                if (key, is_down) == (Key::Esc, true) {
                    escaped();
                }
                // SAFETY: only asks.
                typed(key, is_down, unsafe { GetMessageTime() } as u32);
            }
            None => {}
        },
        TOLD => {
            while let Ok(what) = with(|s| s.heard.try_recv()) {
                match what {
                    Do::Say(say) => tell(say),
                    Do::Here => here(pointer()),
                    Do::Dark(dark) => with(|s| s.dark = dark),
                    Do::Hold(keys, in_full, not_in, say) => {
                        // Those before are given back first: these may be the same.
                        drop(with(|s| s.hold.take()));
                        let ring = with(|s| s.windows[RING]);
                        let hold = keys.and_then(|keys| Hold::new(ring, keys, in_full, not_in));
                        let _ = say.send(hold.is_some());
                        with(|s| s.hold = hold);
                        hears();
                    }
                    Do::Takes(parts, files, id, at) => takes(parts, files, id, at),
                    // SAFETY: ends the loop of this thread.
                    Do::End => unsafe { PostQuitMessage(0) },
                }
            }
            return LRESULT(0);
        }
        AWAY => {
            // Another drag may have begun since.
            if with(|s| !matches!(s.phase, Phase::Seen | Phase::Stays)) {
                hide();
            }
            return LRESULT(0);
        }
        hold::FRONT => {
            looks();
            return LRESULT(0);
        }
        WM_TIMER if w.0 == hold::LOOKS => {
            looks();
            return LRESULT(0);
        }
        WM_HOTKEY => {
            pressed(pointer());
            return LRESULT(0);
        }
        WM_TIMER if w.0 == TWICE => {
            // SAFETY: a window of this thread.
            let _ = unsafe { KillTimer(Some(window), TWICE) };
            let from = with(|s| {
                let is_twice = s.hold.as_ref().is_some_and(|h| h.taps.is_twice());
                (is_twice && (s.held)(VK_CONTROL.0)).then_some(s.from)
            });
            if let Some(from) = from {
                pressed(from);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP if with(|s| s.phase == Phase::Held) => {
            if message == WM_LBUTTONUP {
                let_go(pointer());
            } else {
                hide();
            }
            return LRESULT(0);
        }
        WM_TIMER if w.0 == MOVES => {
            moves();
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP if with(|s| s.windows[AFTER]) == window => {
            with(|s| {
                let Some(disc) = &mut s.discs[AFTER] else {
                    return;
                };
                match disc.say {
                    None => return,
                    // It may take long, and is in the way.
                    Some(Say::Going { .. }) => s.is_quiet = true,
                    Some(_) => s.hears.clicked(),
                }
                disc.motion.goes();
            });
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: as Windows gave it.
    unsafe { DefWindowProcW(window, message, w, l) }
}

enum Input {
    /// The buttons that went down or up with it.
    Mouse(u32),
    /// Whether it went down. Of other keys than Ctrl and Esc nothing is kept.
    Key(Key, bool),
}

/// Any button that goes down, and the wheels.
const PRESSES: u32 = RI_MOUSE_BUTTON_1_DOWN
    | RI_MOUSE_BUTTON_2_DOWN
    | RI_MOUSE_BUTTON_3_DOWN
    | RI_MOUSE_BUTTON_4_DOWN
    | RI_MOUSE_BUTTON_5_DOWN
    | RI_MOUSE_WHEEL
    | RI_MOUSE_HWHEEL;

fn input(input: HRAWINPUT) -> Option<Input> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let head = size_of::<RAWINPUTHEADER>() as u32;
    // SAFETY: no more is written than there is room for, and what is read of it is what its kind says.
    unsafe {
        let got = GetRawInputData(
            input,
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            head,
        );
        if got == u32::MAX {
            return None;
        }
        if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
            let key = raw.data.keyboard;
            let flags = u32::from(key.Flags);
            let what = match VIRTUAL_KEY(key.VKey) {
                VK_CONTROL => Key::Ctrl {
                    right: flags & RI_KEY_E0 != 0,
                },
                VK_ESCAPE => Key::Esc,
                // A part of what another one sends.
                VIRTUAL_KEY(0xFF) => return None,
                _ => Key::Other,
            };
            return Some(Input::Key(what, flags & RI_KEY_BREAK == 0));
        }
        let buttons = raw.data.mouse.Anonymous.Anonymous.usButtonFlags;
        (raw.header.dwType == RIM_TYPEMOUSE.0).then(|| Input::Mouse(buttons.into()))
    }
}

fn pointer() -> POINT {
    let mut at = POINT::default();
    // SAFETY: writes the point.
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

fn held(key: u16) -> bool {
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// Whether the right button is the one that drags.
fn is_swapped() -> bool {
    // SAFETY: only asks.
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}

/// Whether the files are still dragged, and with Ctrl.
fn goes_on(held: fn(u16) -> bool) -> bool {
    let button = if is_swapped() { VK_RBUTTON } else { VK_LBUTTON };
    held(VK_CONTROL.0) && held(button.0) && !held(VK_ESCAPE.0)
}

/// For Ctrl that is pressed twice.
fn typed(key: Key, is_down: bool, at: u32) {
    let turn = with(|s| {
        let hold = s.hold.as_mut().filter(|h| h.hears_keys())?;
        Some(hold.taps.press(key, is_down, at))
    });
    match turn {
        Some(Tap::Twice) => {
            let others = [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
            let ring = with(|s| {
                s.from = pointer();
                (!others.iter().any(|key| (s.held)(key.0))).then_some(s.windows[RING])
            });
            if let Some(ring) = ring {
                // SAFETY: a window of this thread. One that is there already is set anew.
                unsafe { SetTimer(Some(ring), TWICE, WAIT, None) };
            }
        }
        Some(Tap::Other) => gives_up(),
        Some(Tap::Nothing) | None => {}
    }
}

/// The same for the mouse: with Ctrl it chooses several, or makes larger. On the ring it is for the ring.
fn clicked(buttons: u32) {
    let is_other = with(|s| {
        let Some(hold) = s.hold.as_mut().filter(|h| h.hears_keys()) else {
            return false;
        };
        let on_ring = s.discs[RING].as_ref().filter(|_| s.phase == Phase::Held);
        let is_wheel = buttons & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0;
        if let Some(disc) = on_ring.filter(|_| !is_wheel) {
            let at = pointer();
            let far = ((at.x - disc.at.0) as f32).hypot((at.y - disc.at.1) as f32);
            if far <= shape::BIG * disc.scale {
                return false;
            }
        }
        hold.taps.other();
        true
    });
    if is_other {
        gives_up();
    }
}

/// Ctrl is down for something else: there is no ring for it, nor will there be.
fn gives_up() {
    let (ring, is_held) = with(|s| (s.windows[RING], s.phase == Phase::Held));
    // SAFETY: a window of this thread.
    let _ = unsafe { KillTimer(Some(ring), TWICE) };
    if is_held {
        hide();
    }
}

/// Away from the ring only this tells that the drag was given up, and it may be too short to be asked for.
fn escaped() {
    if with(|s| s.phase == Phase::Stays) {
        hide();
    }
}

fn moved(buttons: u32) {
    if with(|s| s.phase == Phase::Held) {
        return;
    }
    let (down, up) = if is_swapped() {
        (RI_MOUSE_BUTTON_2_DOWN, RI_MOUSE_BUTTON_2_UP)
    } else {
        (RI_MOUSE_BUTTON_1_DOWN, RI_MOUSE_BUTTON_1_UP)
    };
    if buttons & down != 0 {
        let others = [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
        let is_meant = held(VK_CONTROL.0) && !others.iter().any(|key| held(key.0));
        with(|s| s.down = (is_meant && s.hears.listens()).then(pointer));
        return;
    }
    let phase = with(|s| s.phase);
    if buttons & up != 0 {
        with(|s| s.down = None);
        // While files are over it, the drag says itself how it ends.
        if matches!(phase, Phase::Waits | Phase::Stays) {
            hide();
        }
        return;
    }
    if phase == Phase::Waits {
        let (middle, reach) = with(|s| (s.middle, s.reach));
        let at = pointer();
        let far = ((at.x - middle.0) as f32).hypot((at.y - middle.1) as f32);
        if far > reach {
            hide();
        }
        return;
    }
    let Some(from) = with(|s| s.down) else {
        return;
    };
    let at = pointer();
    // SAFETY: only asks.
    let (x, y) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    if (at.x - from.x).abs() > x || (at.y - from.y).abs() > y {
        with(|s| s.down = None);
        wait_at(at);
    }
}

/// The ring is there from now on, though nobody sees it.
fn wait_at(at: POINT) {
    let (screen, scale) = screen(at);
    let middle = shape::middle((at.x, at.y), scale, screen);
    let reach = shape::reach((at.x, at.y), middle, scale);
    let ring = with(|s| {
        (s.phase, s.middle, s.scale, s.reach) = (Phase::Waits, middle, scale, reach);
        s.discs[RING] = None;
        s.windows[RING]
    });
    let side = draw::side(scale);
    let Some(mut all) = Pixmap::new(side, side) else {
        return;
    };
    draw::reaches(&mut all, reach);
    is_there(ring, true);
    show(ring, &all, middle);
    raise(ring);
}

/// Whether the mouse finds this window.
fn is_there(window: HWND, there: bool) {
    // SAFETY: a window of this thread.
    unsafe {
        let old = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let through = WS_EX_TRANSPARENT.0 as isize;
        let new = if there { old & !through } else { old | through };
        if new != old {
            SetWindowLongPtrW(window, GWL_EXSTYLE, new);
        }
    }
}

/// The part of a screen programs may use, and how large things are on it.
fn screen(at: POINT) -> ((i32, i32, i32, i32), f32) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let (mut x, mut y) = (96, 96);
    // SAFETY: writes what is given here.
    unsafe {
        let monitor: HMONITOR = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    ((left, top, right, bottom), x as f32 / 96.0)
}

/// There is no ring any more. One that is seen fades, and is no place for files while it does.
fn hide() {
    drop(with(|s| s.quiet.take()));
    let (ring, fades, stayed) = with(|s| {
        let stayed = s.phase == Phase::Stays;
        s.phase = Phase::Hidden;
        s.files = Vec::new();
        s.chosen = None;
        let disc = &mut s.discs[RING];
        if let Some(disc) = disc {
            disc.motion.goes();
            disc.reach = None;
        }
        (s.windows[RING], disc.is_some(), stayed)
    });
    if stayed {
        hears();
    }
    is_there(ring, false);
    if !fades {
        // SAFETY: a window of this thread.
        let _ = unsafe { ShowWindow(ring, SW_HIDE) };
    }
}

/// Has everything move from now on, until there is nothing left.
fn go() {
    let ring = with(|s| {
        s.moved = Instant::now();
        s.windows[RING]
    });
    // SAFETY: a window of this thread. One that is there already is set anew.
    unsafe { SetTimer(Some(ring), MOVES, STEP, None) };
}

/// What becomes of a window.
enum Turn {
    Shows(Pixmap, (i32, i32)),
    Goes,
}

fn moves() {
    // When Ctrl is let go is not told, but asked.
    if with(|s| s.phase == Phase::Stays && !goes_on(s.held)) {
        hide();
    }
    holds();
    let turns = with(|s| {
        let now = Instant::now();
        let seconds = now.duration_since(s.moved).as_secs_f32();
        s.moved = now;
        [RING, AFTER].map(|n| s.turn(n, now, seconds))
    });
    let windows = with(|s| s.windows);
    for (window, turn) in windows.into_iter().zip(turns) {
        match turn {
            Some(Turn::Shows(map, at)) => show(window, &map, at),
            // SAFETY: a window of this thread.
            Some(Turn::Goes) => unsafe {
                let _ = ShowWindow(window, SW_HIDE);
            },
            None => {}
        }
    }
    let is_over = with(|s| {
        let is_over = s.discs.iter().all(Option::is_none);
        if is_over {
            s.painter.forget();
        }
        is_over
    });
    if is_over {
        // SAFETY: a window of this thread.
        let _ = unsafe { KillTimer(Some(windows[RING]), MOVES) };
    }
}

impl State {
    fn turn(&mut self, n: usize, now: Instant, seconds: f32) -> Option<Turn> {
        let disc = self.discs[n].as_mut()?;
        disc.motion.step(seconds);
        if n == AFTER {
            let stays = match disc.say {
                None => SILENT,
                // The work says when it ends, however long it takes.
                Some(Say::Going { .. }) => Duration::MAX,
                Some(Say::Opens { .. }) => OPENS,
                Some(Say::Done { .. }) => DONE,
                Some(Say::Failed { .. }) => FAILED,
                Some(Say::Ask { .. }) => ASK,
            };
            if now.duration_since(disc.said) > stays {
                disc.motion.goes();
            }
        }
        if disc.motion.is_gone() {
            self.discs[n] = None;
            return Some(Turn::Goes);
        }
        self.picture(n, now)
    }

    /// None if the last one is still right.
    fn picture(&mut self, n: usize, now: Instant) -> Option<Turn> {
        let disc = self.discs[n].as_mut()?;
        let since = |then: Instant| now.duration_since(then).as_secs_f32();
        let said = since(disc.said);
        // The arrow shimmers, the lamps run, and a tick is drawn.
        let is_still = match disc.say {
            None if n == RING => self.chosen.is_none(),
            None => false,
            Some(Say::Going {
                count: None,
                part: 0.0,
                ..
            }) => false,
            Some(Say::Opens { .. }) => false,
            Some(_) => said > 0.5,
        };
        let rests = is_still && disc.motion.rests();
        if rests && disc.is_drawn {
            return None;
        }
        let scene = Scene {
            parts: &disc.parts,
            files: disc.files,
            now: disc.motion.now(),
            say: disc.say.as_ref(),
            time: since(disc.opened),
            said,
            dark: self.dark,
            scale: disc.scale,
        };
        let map = self.painter.paint_on(&scene, Some(&mut disc.background));
        disc.is_drawn = rests && map.is_some();
        let mut map = map?;
        if let Some(reach) = disc.reach {
            draw::reaches(&mut map, reach);
        }
        Some(Turn::Shows(map, disc.at))
    }
}

fn blend() -> BLENDFUNCTION {
    BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..BLENDFUNCTION::default()
    }
}

/// Puts the picture into the window, with its middle there.
fn show(window: HWND, map: &Pixmap, middle: (i32, i32)) {
    let (width, height) = (map.width() as i32, map.height() as i32);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    // SAFETY: what is made is taken down again, and as much is written as was asked for.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        if let (Ok(picture), false) = (made, bits.is_null()) {
            let to = std::slice::from_raw_parts_mut(bits as *mut [u8; 4], map.pixels().len());
            for (to, [r, g, b, a]) in to.iter_mut().zip(map.data().as_chunks::<4>().0) {
                *to = [*b, *g, *r, *a];
            }
            let old = SelectObject(dc, picture.into());
            let at = POINT {
                x: middle.0 - width / 2,
                y: middle.1 - height / 2,
            };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let _ = UpdateLayeredWindow(
                window,
                None,
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend()),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(picture.into());
        }
        let _ = DeleteDC(dc);
    }
}

/// To be seen, over all others.
fn raise(window: HWND) {
    // SAFETY: a window of this thread.
    unsafe {
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
    }
}

/// Said by the last ring, or where it was if nothing is left of it.
fn tell(say: Say) {
    let is_going = matches!(say, Say::Going { .. });
    if with(|s| {
        s.is_quiet &= is_going;
        s.is_quiet
    }) {
        return;
    }
    let opens = with(|s| {
        let now = Instant::now();
        let opens = s.discs[AFTER].is_none();
        let disc = s.discs[AFTER].get_or_insert_with(|| Disc {
            parts: Vec::new(),
            files: 0,
            motion: Motion::opens_small(),
            say: None,
            opened: now,
            said: now,
            at: s.middle,
            scale: s.scale,
            reach: None,
            is_drawn: false,
            background: draw::Background::default(),
        });
        // It may just have been going away.
        disc.motion.comes();
        disc.motion.done(match &say {
            Say::Going { part, .. } => *part,
            Say::Opens { .. } => 0.0,
            Say::Done { .. } | Say::Failed { .. } | Say::Ask { .. } => 1.0,
        });
        (disc.say, disc.said, disc.is_drawn) = (Some(say), now, false);
        opens.then_some(s.windows[AFTER])
    });
    if let Some(after) = opens {
        go();
        moves();
        is_there(after, true);
        raise(after);
    }
}

/// What is said next is said there, and what was said is gone.
fn here(at: POINT) {
    let (screen, scale) = screen(at);
    let after = with(|s| {
        // A ring that is open keeps its place: what is said comes to where it was.
        if s.phase == Phase::Hidden {
            (s.middle, s.scale) = (shape::middle((at.x, at.y), scale, screen), scale);
        }
        s.is_quiet = false;
        s.discs[AFTER] = None;
        s.windows[AFTER]
    });
    // SAFETY: a window of this thread.
    let _ = unsafe { ShowWindow(after, SW_HIDE) };
}

/// The hotkey went down here: the ring opens, and the pointer is in its middle.
fn pressed(at: POINT) {
    // A game that had the screen only now is not to lose more than this once.
    let is_on = looks();
    let keys = with(|s| {
        let hold = s.hold.as_ref()?;
        (is_on && s.phase == Phase::Hidden).then_some(hold.keys)
    });
    let Some(keys) = keys else {
        return;
    };
    let mut parts = with(|s| s.hears.held());
    parts.truncate(MOST);
    if parts.is_empty() {
        return;
    }
    let quiet = hold::quiet(keys);
    let (screen, scale) = screen(at);
    let middle = shape::middle((at.x, at.y), scale, screen);
    if middle != (at.x, at.y) {
        // At the edge of the screen there would be no way in some directions.
        // SAFETY: no pointers.
        let _ = unsafe { SetCursorPos(middle.0, middle.1) };
    }
    let ring = with(|s| {
        let now = Instant::now();
        s.discs[RING] = Some(Disc {
            parts,
            files: 0,
            motion: Motion::opens(),
            say: None,
            opened: now,
            said: now,
            at: middle,
            scale,
            reach: None,
            is_drawn: false,
            background: draw::Background::default(),
        });
        (s.phase, s.chosen, s.middle, s.scale) = (Phase::Held, None, middle, scale);
        s.quiet = Some(quiet);
        s.windows[RING]
    });
    go();
    moves();
    is_there(ring, true);
    raise(ring);
}

/// Which part is that way from the middle, however far: a flick ends anywhere.
fn towards(at: POINT) -> Option<usize> {
    with(|s| {
        let disc = s.discs[RING].as_ref()?;
        let to = |at: i32, middle: i32| (at - middle) as f32 / disc.scale;
        let ways = disc.parts.iter().map(|p| p.way);
        shape::at(to(at.x, disc.at.0), to(at.y, disc.at.1), ways)
    })
}

/// While the hotkey is held what is that way is chosen. When it is let go is asked, not told.
fn holds() {
    let (is_held, is_down) = with(|s| {
        let key = s.hold.as_ref().map_or(0, |h| h.keys.key());
        (s.phase == Phase::Held, (s.held)(key))
    });
    match () {
        () if !is_held => {}
        () if is_escaped() => hide(),
        () if is_down => chooses(towards(pointer())),
        () => let_go(pointer()),
    }
}

/// Whether Esc went down while the hotkey was held.
fn is_escaped() -> bool {
    with(|s| s.quiet.as_ref().is_some_and(Quiet::is_escaped) || (s.held)(VK_ESCAPE.0))
}

fn let_go(at: POINT) {
    // It may be told of the button before it was asked for the key.
    if is_escaped() {
        hide();
        return;
    }
    let part = towards(at);
    chooses(part);
    let id = with(|s| Some(s.discs[RING].as_ref()?.parts.get(part?)?.id));
    let Some(id) = id else {
        hide();
        return;
    };
    drop(with(|s| s.quiet.take()));
    drops();
    with(|s| s.hears.opens(id));
}

/// Files were dropped on a ring of another program that was here.
fn takes(mut parts: Vec<Part>, files: usize, id: u8, at: (i32, i32)) {
    parts.truncate(MOST);
    let chosen = parts.iter().position(|p| p.id == id);
    let chosen = chosen.map(|n| (n, parts[n].way));
    let (_, scale) = screen(POINT { x: at.0, y: at.1 });
    let mut motion = Motion::opened(chosen);
    motion.drops();
    let after = with(|s| {
        let now = Instant::now();
        s.discs[AFTER] = Some(Disc {
            parts,
            files,
            motion,
            say: None,
            opened: now,
            said: now,
            at,
            scale,
            reach: None,
            is_drawn: false,
            background: draw::Background::default(),
        });
        if s.phase == Phase::Hidden {
            (s.middle, s.scale) = (at, scale);
        }
        s.is_quiet = false;
        s.windows[AFTER]
    });
    go();
    moves();
    is_there(after, true);
    raise(after);
}

/// What the ring was goes on as the other one, so that files can be dragged again while the work goes on.
fn drops() {
    let after = with(|s| {
        let mut disc = s.discs[RING].take()?;
        disc.motion.drops();
        (disc.said, disc.reach, disc.is_drawn) = (Instant::now(), None, false);
        s.discs[AFTER] = Some(disc);
        s.phase = Phase::Hidden;
        s.chosen = None;
        s.is_quiet = false;
        Some(s.windows)
    });
    let Some([ring, after]) = after else {
        return;
    };
    moves();
    is_there(after, true);
    raise(after);
    is_there(ring, false);
    // SAFETY: a window of this thread.
    let _ = unsafe { ShowWindow(ring, SW_HIDE) };
}

#[implement(IDropTarget)]
struct Target;

fn files(data: &IDataObject) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let what = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: what is given is of the kind asked for, and is given back.
    unsafe {
        let Ok(mut medium) = data.GetData(&what) else {
            return Vec::new();
        };
        let list = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let all = (0..count).map(|n| {
            let length = DragQueryFileW(list, n, None) as usize;
            let mut name = vec![0; length + 1];
            let got = DragQueryFileW(list, n, Some(&mut name)) as usize;
            PathBuf::from(std::ffi::OsString::from_wide(&name[..got.min(length)]))
        });
        let all = all.collect();
        ReleaseStgMedium(&mut medium);
        all
    }
}

/// What is said to who they are dragged from: never that they were moved, or it would delete them.
fn answer(effect: *mut DROPEFFECT, takes: bool) {
    // SAFETY: OLE gives a place that is read and written.
    unsafe {
        let Some(effect) = effect.as_mut() else {
            return;
        };
        let can = |what: DROPEFFECT| effect.0 & what.0 != 0;
        *effect = match () {
            () if takes && can(DROPEFFECT_COPY) => DROPEFFECT_COPY,
            () if takes && can(DROPEFFECT_LINK) => DROPEFFECT_LINK,
            () => DROPEFFECT_NONE,
        };
    }
}

/// Which part is there. The pointer may be elsewhere by now.
fn under(at: &POINTL) -> Option<usize> {
    with(|s| {
        let disc = s.discs[RING].as_ref()?;
        let (x, y) = ((at.x - disc.at.0) as f32, (at.y - disc.at.1) as f32);
        // The shadow is a part of the window, but not of the ring.
        if x.hypot(y) > disc.reach? {
            return None;
        }
        let (x, y) = (x / disc.scale, y / disc.scale);
        shape::at(x, y, disc.parts.iter().map(|p| p.way))
    })
}

fn chooses(part: Option<usize>) {
    with(|s| {
        if std::mem::replace(&mut s.chosen, part) == part {
            return;
        }
        if let Some(disc) = &mut s.discs[RING] {
            let part = part.map(|n| (n, disc.parts[n].way));
            disc.motion.chooses(part);
        }
    });
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = files(data.ok()?);
        let stayed = with(|s| s.phase == Phase::Stays);
        let (ring, takes) = with(|s| {
            if s.phase == Phase::Stays {
                // Unless it is seen again, it goes.
                s.phase = Phase::Waits;
                if !goes_on(s.held) {
                    // Nobody asked since whether Ctrl is held.
                    return (s.windows[RING], false);
                }
                if s.files == files {
                    // It is still there, and stays as it is.
                    s.phase = Phase::Seen;
                    return (s.windows[RING], true);
                }
            }
            let mut parts = match files.is_empty() {
                true => Vec::new(),
                false => s.hears.offers(&files),
            };
            parts.truncate(MOST);
            let takes = !parts.is_empty();
            if takes {
                let now = Instant::now();
                s.discs[RING] = Some(Disc {
                    parts,
                    files: files.len(),
                    motion: Motion::opens(),
                    say: None,
                    opened: now,
                    said: now,
                    at: s.middle,
                    scale: s.scale,
                    reach: Some(s.reach),
                    is_drawn: false,
                    background: draw::Background::default(),
                });
                (s.files, s.phase, s.chosen) = (files, Phase::Seen, None);
            }
            (s.windows[RING], takes)
        });
        if stayed {
            hears();
        }
        answer(effect, takes);
        if takes {
            go();
        } else {
            // Not at once: it is asked right now.
            // SAFETY: a window of this thread.
            let _ = unsafe { PostMessageW(Some(ring), AWAY, WPARAM(0), LPARAM(0)) };
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let takes = with(|s| s.phase == Phase::Seen);
        answer(effect, takes);
        if takes {
            chooses(under(at));
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        chooses(None);
        // It is called when the drag ends as well.
        let stays = with(|s| {
            let stays = s.phase == Phase::Seen && goes_on(s.held);
            if stays {
                s.phase = Phase::Stays;
            }
            stays
        });
        if stays {
            hears();
        } else {
            hide();
        }
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let under = under(at);
        chooses(under);
        let chosen = with(|s| {
            let disc = s.discs[RING].as_ref()?;
            let (id, at) = (disc.parts.get(under?)?.id, disc.at);
            Some((std::mem::take(&mut s.files), id, at))
        });
        answer(effect, chosen.is_some());
        let Some((files, id, at)) = chosen else {
            hide();
            return Ok(());
        };
        match with(|s| s.hears.chosen(files, id, at)) {
            Next::Here => drops(),
            Next::Elsewhere => hide(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};

    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};

    use super::*;

    static CTRL: AtomicBool = AtomicBool::new(true);
    static BUTTON: AtomicBool = AtomicBool::new(true);
    static ESC: AtomicBool = AtomicBool::new(false);
    static OPENED: AtomicU8 = AtomicU8::new(99);

    fn pretends(key: u16) -> bool {
        match key {
            k if k == VK_CONTROL.0 => CTRL.load(SeqCst),
            k if k == VK_ESCAPE.0 => ESC.load(SeqCst),
            _ => BUTTON.load(SeqCst),
        }
    }

    struct One;

    impl Hears for One {
        fn offers(&self, files: &[PathBuf]) -> Vec<Part> {
            if files[0].ends_with("text.rs") {
                return Vec::new();
            }
            vec![Part {
                id: 7,
                name: "JPG".into(),
                note: String::new(),
                way: 0,
                icon: None,
            }]
        }

        fn chosen(&self, _: Vec<PathBuf>, _: u8, _: (i32, i32)) -> Next {
            Next::Here
        }

        fn held(&self) -> Vec<Part> {
            let part = |id: u8| Part {
                id,
                name: format!("Dota {id}"),
                note: String::new(),
                way: 90 * u16::from(id),
                icon: None,
            };
            (0..4).map(part).collect()
        }

        fn opens(&self, id: u8) {
            OPENED.store(id, SeqCst);
        }
    }

    /// The timer is not waited for.
    fn later() -> bool {
        for _ in 0..80 {
            with(|s| s.moved -= Duration::from_millis(16));
            moves();
        }
        with(|s| s.discs[RING].is_some())
    }

    /// Without the keys of this computer: what Windows would tell is called.
    fn held_and_let_go(at: POINTL) {
        let keys = Keys::Together {
            mods: 0,
            key: VK_LBUTTON.0,
        };
        let ring = with(|s| s.windows[RING]);
        let point = |x: i32, y: i32| POINT {
            x: at.x + x,
            y: at.y + y,
        };
        let begins = || {
            BUTTON.store(true, SeqCst);
            ESC.store(false, SeqCst);
            OPENED.store(99, SeqCst);
            // None that a person may press: this has the keys only while the test runs.
            let rare = Keys::Together { mods: 7, key: 0x87 };
            let mut hold = Hold::new(ring, rare, true, Vec::new());
            hold.iter_mut().for_each(|h| h.keys = keys);
            with(|s| s.hold = hold);
        };
        begins();
        if with(|s| s.hold.is_none()) {
            // Another run has them.
            return;
        }
        let opens = || {
            hide();
            assert!(!later());
            pressed(point(0, 0));
            assert!(with(|s| s.phase == Phase::Held));
        };
        // The middle is nothing, and any distance is as good as another.
        opens();
        let_go(point(9, 9));
        assert!(!later() && OPENED.load(SeqCst) == 99);
        for (to, id) in [((0, -900), 0), ((70, 5), 1), ((-300, 40), 3)] {
            opens();
            let_go(point(to.0, to.1));
            assert_eq!(OPENED.load(SeqCst), id);
            assert!(with(|s| s.phase == Phase::Hidden && s.quiet.is_none()));
            assert!(with(|s| s.discs[AFTER].is_some()));
        }
        // Esc is before all that is told after it.
        OPENED.store(99, SeqCst);
        opens();
        ESC.store(true, SeqCst);
        let_go(point(0, -90));
        assert!(OPENED.load(SeqCst) == 99 && with(|s| s.phase == Phase::Hidden));
        ESC.store(false, SeqCst);
        // It is the end of it, and a drag does not begin meanwhile.
        OPENED.store(99, SeqCst);
        opens();
        moved(RI_MOUSE_BUTTON_1_DOWN);
        assert!(with(|s| s.down.is_none() && s.phase == Phase::Held));
        ESC.store(true, SeqCst);
        assert!(!later() && OPENED.load(SeqCst) == 99);
        assert!(with(|s| s.phase == Phase::Hidden && s.quiet.is_none()));
        drop(with(|s| s.hold.take()));
    }

    /// Nothing is typed: what Windows would tell is called.
    fn pressed_twice() {
        let (left, other) = (Key::Ctrl { right: false }, Key::Other);
        let ring = with(|s| s.windows[RING]);
        let hold = Hold::new(ring, Keys::CtrlTwice, true, Vec::new());
        assert!(hold.is_some() && who_hears_keys() == Some(ring));
        with(|s| s.hold = hold);
        // Neither is there another key with it.
        BUTTON.store(false, SeqCst);
        ESC.store(false, SeqCst);
        let waited = || {
            // SAFETY: as Windows calls it.
            unsafe { hear(ring, WM_TIMER, WPARAM(TWICE), LPARAM(0)) };
            with(|s| s.phase == Phase::Held)
        };
        let twice = || {
            hide();
            assert!(!later());
            OPENED.store(99, SeqCst);
            CTRL.store(true, SeqCst);
            for (is_down, at) in [(true, 0), (false, 80), (true, 200)] {
                typed(left, is_down, at);
            }
        };
        // Held, and let go that way.
        twice();
        assert!(waited());
        let at = with(|s| s.discs[RING].as_ref().unwrap().at);
        let_go(POINT {
            x: at.0 + 90,
            y: at.1,
        });
        assert_eq!(OPENED.load(SeqCst), 1);
        typed(left, false, 900);

        // Let go at once it was for whatever else has two presses.
        twice();
        typed(left, false, 260);
        CTRL.store(false, SeqCst);
        assert!(!waited());

        // Another key or the wheel, before there is a ring and after.
        let presses: [fn(); 4] = [
            || typed(Key::Other, true, 230),
            || typed(Key::Ctrl { right: true }, true, 230),
            || clicked(RI_MOUSE_WHEEL),
            || {
                with(|s| s.discs[RING].iter_mut().for_each(|d| d.at = (-9_000, 0)));
                clicked(RI_MOUSE_BUTTON_1_DOWN);
            },
        ];
        for press in presses {
            twice();
            press();
            assert!(!waited());
            typed(left, false, 300);
            twice();
            assert!(waited());
            press();
            assert!(with(|s| s.phase == Phase::Hidden) && !later());
            assert_eq!(OPENED.load(SeqCst), 99);
            typed(left, false, 300);
        }
        typed(other, false, 310);

        // Each leaves the keyboard to the other: files that left the ring, and a program in front that the keys are left to.
        hears();
        assert_eq!(who_hears_keys(), Some(ring));
        with(|s| s.phase = Phase::Stays);
        drop(with(|s| s.hold.take()));
        hears();
        assert_eq!(who_hears_keys(), Some(ring));
        escaped();
        assert!(with(|s| s.phase == Phase::Hidden));
        assert_eq!(who_hears_keys(), None);
    }

    #[test]
    fn it_stays_until_ctrl_is_let_go() {
        // SAFETY: the thread is the test's own, and has all of it.
        unsafe {
            let (_words, heard) = channel();
            let target = open(Box::new(One), heard, true).unwrap().unwrap();
            with(|s| s.held = pretends);
            let path = |name: &str| {
                let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name);
                let item: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None).unwrap();
                let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
                data
            };
            let (data, other) = (path("Cargo.toml"), path("src\\lib.rs"));
            let useless = path("src\\text.rs");
            let at = POINTL { x: 300, y: 300 };
            let enters = |data: &IDataObject| {
                let mut effect = DROPEFFECT_COPY;
                target
                    .DragEnter(data, MODIFIERKEYS_FLAGS(0), at, &mut effect)
                    .unwrap();
                assert_eq!(effect, DROPEFFECT_COPY);
                assert!(with(|s| s.phase == Phase::Seen));
            };
            let opened = || with(|s| s.discs[RING].as_ref().map(|d| d.opened));
            let begins = || {
                CTRL.store(true, SeqCst);
                BUTTON.store(true, SeqCst);
                ESC.store(false, SeqCst);
                wait_at(POINT { x: 300, y: 300 });
                enters(&data);
            };

            // Out of it and back again: it is the same ring, and still takes them. The keyboard is heard meanwhile only.
            let [ring, after] = with(|s| s.windows);
            begins();
            let first = opened();
            assert_eq!(who_hears_keys(), None);
            target.DragLeave().unwrap();
            assert_eq!(who_hears_keys(), Some(ring));
            assert!(later());
            enters(&data);
            assert_eq!(who_hears_keys(), None);
            assert_eq!(opened(), first);
            // Over it Ctrl may be let go before the button.
            CTRL.store(false, SeqCst);
            assert!(later());
            target.DragLeave().unwrap();
            assert!(!later());

            // Away from it Ctrl, the button and Esc each end it.
            for (key, is_down) in [(&CTRL, false), (&BUTTON, false), (&ESC, true)] {
                begins();
                target.DragLeave().unwrap();
                assert!(later());
                key.store(is_down, SeqCst);
                assert!(!later());
                assert!(with(|s| s.phase == Phase::Hidden && s.files.is_empty()));
            }

            // Another window that hears the keyboard goes on to.
            listen(KEYS, RIDEV_INPUTSINK, after).unwrap();
            begins();
            target.DragLeave().unwrap();
            assert_eq!(who_hears_keys(), Some(after));
            CTRL.store(false, SeqCst);
            assert!(!later());
            assert_eq!(who_hears_keys(), Some(after));
            listen(KEYS, RIDEV_REMOVE, HWND::default()).unwrap();

            // However much else is listened to.
            let many: Vec<_> = (1..=40)
                .map(|n| RAWINPUTDEVICE {
                    usUsagePage: 0xFF00,
                    usUsage: n,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: after,
                })
                .collect();
            RegisterRawInputDevices(&many, size_of::<RAWINPUTDEVICE>() as u32).unwrap();
            begins();
            target.DragLeave().unwrap();
            assert_eq!(who_hears_keys(), Some(ring));
            CTRL.store(false, SeqCst);
            assert!(!later());
            assert_eq!(who_hears_keys(), None);

            // Mouse messages may come before the timer.
            begins();
            target.DragLeave().unwrap();
            moved(if is_swapped() {
                RI_MOUSE_BUTTON_2_UP
            } else {
                RI_MOUSE_BUTTON_1_UP
            });
            assert!(!later());

            // Esc may be too short for anything but its message.
            begins();
            target.DragLeave().unwrap();
            escaped();
            assert!(!later());

            // Neither files that come back after Ctrl was let go are taken, nor others there is nothing to do with.
            let refuses = |data: &IDataObject| {
                let mut effect = DROPEFFECT_COPY;
                target
                    .DragEnter(data, MODIFIERKEYS_FLAGS(0), at, &mut effect)
                    .unwrap();
                assert_eq!(effect, DROPEFFECT_NONE);
                hear(with(|s| s.windows[RING]), AWAY, WPARAM(0), LPARAM(0));
                assert!(with(|s| s.phase == Phase::Hidden));
                assert!(!later());
            };
            begins();
            target.DragLeave().unwrap();
            CTRL.store(false, SeqCst);
            refuses(&data);
            begins();
            target.DragLeave().unwrap();
            refuses(&useless);

            // Other files are not taken for those that left.
            begins();
            target.DragLeave().unwrap();
            enters(&other);
            assert!(with(|s| s.files[0].ends_with("lib.rs")));

            // What was chosen elsewhere is said there, and all of it is on the screen.
            hide();
            tell(Say::Failed {
                what: "x".into(),
                then: String::new(),
            });
            here(POINT { x: 700, y: 500 });
            assert!(with(|s| s.discs[AFTER].is_none()));
            tell(Say::Done {
                what: "x".into(),
                then: String::new(),
            });
            assert_eq!(with(|s| s.discs[AFTER].as_ref().unwrap().at), {
                let (screen, scale) = screen(POINT { x: 700, y: 500 });
                shape::middle((700, 500), scale, screen)
            });

            // Files dropped on another ring go on here, where they were dropped.
            takes(One.offers(&["x".into()]), 3, 7, (640, 480));
            assert_eq!(with(|s| s.discs[AFTER].as_ref().unwrap().at), (640, 480));
            assert!(!later() && with(|s| s.discs[AFTER].is_some()));

            held_and_let_go(at);
            pressed_twice();

            PostQuitMessage(0);
            run(with(|s| s.windows[RING]), Some(target));
        }
    }
}

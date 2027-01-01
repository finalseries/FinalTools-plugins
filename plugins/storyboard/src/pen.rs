//! The pen of a tablet. GPUI tells of a mouse only, without how hard it is pressed and with fewer places in between, so the
//! window's messages are looked at before GPUI has them. What a pen does outside of the drawing stays a mouse's click.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, AsyncApp, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::{
    SetWindowFeedbackSetting, FEEDBACK_PEN_BARRELVISUALIZATION, FEEDBACK_PEN_DOUBLETAP,
    FEEDBACK_PEN_PRESSANDHOLD, FEEDBACK_PEN_RIGHTTAP, FEEDBACK_PEN_TAP,
};
use windows::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerPenInfo, GetPointerPenInfoHistory, GetPointerType,
    POINTER_FLAG_INCONTACT, POINTER_FLAG_SECONDBUTTON, POINTER_PEN_INFO,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, POINTER_INPUT_TYPE,
    PT_PEN, WM_NCDESTROY, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
};

use crate::tablet::{Ear, News};

/// `WM_TABLET_QUERYSYSTEMGESTURESTATUS`, and the answer: a pen that rests draws a dot and is no right click, and a quick
/// line is no flick.
const ASKS_FOR_GESTURES: u32 = 0x02cc;
const NO_GESTURES: isize = 0x1 | 0x8 | 0x10 | 0x10000;

/// The most places that are read between two messages.
const MOST: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Down(Touch),
    /// It goes down with a button held: the hand moves the page.
    Grab(Touch),
    Move(Touch),
    /// Where, if that is known. When the program was too slow for a whole stroke and the next one has begun, Windows has
    /// kept nothing of what was between the first place and this one.
    Up(Option<Touch>),
    /// Whether it is one at all.
    Is(News),
}

/// Where the pen is in the window, in its own pixels and parts of them, and how hard it is pressed, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub x: f32,
    pub y: f32,
    pub p: f32,
    /// The other end of the pen.
    pub eraser: bool,
}

type Tell = dyn Fn(Vec<Pen>, &mut Window, &mut App) -> bool;

struct Listener {
    window: AnyWindowHandle,
    cx: AsyncApp,
    tell: Rc<Tell>,
    /// The pen that draws.
    drawing: Cell<Option<u32>>,
    ear: Ear,
    /// What came while the program was in the middle of something.
    waiting: Rc<RefCell<Vec<Pen>>>,
}

pub fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

const ID: usize = 1;

/// Tells what the pen does in a window. The answer to [`Pen::Down`] and [`Pen::Grab`] is whether it does something there:
/// if not, it is a mouse until it is lifted. `minds`: whether a pen that comes as a mouse is told, too.
pub fn listen(
    window: &Window,
    cx: &App,
    minds: bool,
    tell: impl Fn(Vec<Pen>, &mut Window, &mut App) -> bool + 'static,
) {
    let Some(hwnd) = handle(window) else {
        return;
    };
    let listener = Box::into_raw(Box::new(Listener {
        window: window.window_handle(),
        cx: cx.to_async(),
        tell: Rc::new(tell),
        drawing: Cell::new(None),
        ear: Ear::new(hwnd, minds),
        waiting: Rc::default(),
    }));
    // SAFETY: the window is this thread's and lives. The listener is given back when the window goes, or here when it was
    // not taken; each setting is one number that outlives its call.
    unsafe {
        if !SetWindowSubclass(hwnd, Some(messages), ID, listener as usize).as_bool() {
            drop(Box::from_raw(listener));
            return;
        }
        for what in [
            FEEDBACK_PEN_BARRELVISUALIZATION,
            FEEDBACK_PEN_TAP,
            FEEDBACK_PEN_DOUBLETAP,
            FEEDBACK_PEN_PRESSANDHOLD,
            FEEDBACK_PEN_RIGHTTAP,
        ] {
            let off = 0i32;
            let _ = SetWindowFeedbackSetting(hwnd, what, 0, 4, Some((&raw const off).cast()));
        }
    }
}

unsafe extern "system" fn messages(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    listener: usize,
) -> LRESULT {
    let id = (w.0 & 0xffff) as u32;
    let listener = listener as *mut Listener;
    if message == WM_NCDESTROY {
        // SAFETY: this is the window's last message, and nothing else has the listener.
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(messages), ID);
            drop(Box::from_raw(listener));
            return DefSubclassProc(hwnd, message, w, l);
        }
    }
    // SAFETY: it lives until the window's last message, which is not handled inside of another.
    let own = unsafe { &*listener };
    if let Some(news) = own.ear.hears(message, w, l) {
        own.tell(vec![Pen::Is(news)]);
    }
    let drawing = own.drawing.get() == Some(id);
    match message {
        ASKS_FOR_GESTURES => return LRESULT(NO_GESTURES),
        WM_POINTERDOWN => {
            if let Some(down) = down(hwnd, id) {
                if own.now(vec![down]) == Some(true) {
                    own.drawing.set(Some(id));
                    return LRESULT(0);
                }
            }
        }
        // It was lifted where this window was not told of it.
        WM_POINTERUPDATE if drawing && !touches(id) => {
            own.drawing.set(None);
            own.tell(vec![Pen::Up(None)]);
        }
        WM_POINTERUPDATE if drawing => {
            own.tell(between(hwnd, id));
            return LRESULT(0);
        }
        // A window that comes to the front takes the pen from itself for a moment, and still draws. Another window that
        // takes it has it for good.
        WM_POINTERCAPTURECHANGED
            if drawing && (l.0 == 0 || l.0 == hwnd.0 as isize) && touches(id) =>
        {
            return LRESULT(0);
        }
        WM_POINTERUP | WM_POINTERCAPTURECHANGED if drawing => {
            own.drawing.set(None);
            let last = (message == WM_POINTERUP).then(|| lifted(hwnd, id));
            own.tell(vec![Pen::Up(last.flatten())]);
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the message as it came.
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

impl Listener {
    /// None when the program is in the middle of something.
    fn now(&self, what: Vec<Pen>) -> Option<bool> {
        let tell = |_, window: &mut Window, cx: &mut App| (self.tell)(what, window, cx);
        self.window.update(&mut self.cx.clone(), tell).ok()
    }

    /// Now, or a moment later. Nothing is lost and all stays in its order.
    fn tell(&self, what: Vec<Pen>) {
        self.waiting.borrow_mut().extend(what);
        let (tell, waiting) = (self.tell.clone(), self.waiting.clone());
        let all = move |_, window: &mut Window, cx: &mut App| {
            let all = std::mem::take(&mut *waiting.borrow_mut());
            if !all.is_empty() {
                tell(all, window, cx);
            }
        };
        let window = self.window;
        if window.update(&mut self.cx.clone(), all.clone()).is_err() {
            let later = async move |cx: &mut AsyncApp| drop(window.update(cx, all));
            self.cx.spawn(later).detach();
        }
    }
}

/// The pen that touches, if it is one.
fn down(hwnd: HWND, id: u32) -> Option<Pen> {
    let mut kind = POINTER_INPUT_TYPE::default();
    let mut info = POINTER_PEN_INFO::default();
    // SAFETY: both outlive the calls that write them.
    unsafe {
        GetPointerType(id, &mut kind).ok()?;
        if kind != PT_PEN {
            return None;
        }
        GetPointerPenInfo(id, &mut info).ok()?;
    }
    let second = info.pointerInfo.pointerFlags.0 & POINTER_FLAG_SECONDBUTTON.0 != 0;
    let touch = touch(hwnd, &info);
    Some(if second || info.penFlags & PEN_FLAG_BARREL != 0 {
        Pen::Grab(touch)
    } else {
        Pen::Down(touch)
    })
}

/// Where the pen was when it was lifted.
fn lifted(hwnd: HWND, id: u32) -> Option<Touch> {
    let mut info = POINTER_PEN_INFO::default();
    // SAFETY: it outlives the call that writes it.
    unsafe { GetPointerPenInfo(id, &mut info).ok()? };
    Some(touch(hwnd, &info))
}

fn touches(id: u32) -> bool {
    let mut info = POINTER_PEN_INFO::default();
    // SAFETY: it outlives the call that writes it.
    let known = unsafe { GetPointerPenInfo(id, &mut info).is_ok() };
    known && info.pointerInfo.pointerFlags.0 & POINTER_FLAG_INCONTACT.0 != 0
}

/// Where it was since the last message, in the order it was there.
fn between(hwnd: HWND, id: u32) -> Vec<Pen> {
    let mut count = MOST;
    let mut all = vec![POINTER_PEN_INFO::default(); MOST as usize];
    // SAFETY: there is room for as many as `count` says.
    let read = unsafe { GetPointerPenInfoHistory(id, &mut count, Some(all.as_mut_ptr())) };
    if read.is_err() {
        return Vec::new();
    }
    all.truncate(count.min(MOST) as usize);
    all.iter()
        .rev()
        .map(|info| Pen::Move(touch(hwnd, info)))
        .collect()
}

fn touch(hwnd: HWND, info: &POINTER_PEN_INFO) -> Touch {
    let at = info.pointerInfo.ptPixelLocationRaw;
    let mut origin = POINT::default();
    let (mut device, mut display) = (RECT::default(), RECT::default());
    let from = info.pointerInfo.sourceDevice;
    // SAFETY: all of them outlive the calls that write them.
    let known = unsafe {
        let _ = ScreenToClient(hwnd, &mut origin);
        GetPointerDeviceRects(from, &mut device, &mut display).is_ok()
    };
    let fine = info.pointerInfo.ptHimetricLocationRaw;
    let part = |v: i32, (a, b): (i32, i32), (c, d): (i32, i32), whole: i32| {
        let exact = (v - a) as f32 / (b - a).max(1) as f32 * (d - c) as f32 + c as f32;
        // A driver that has it for another screen or a part of one says something else than Windows.
        if known && (exact - whole as f32).abs() < 1.5 {
            exact
        } else {
            whole as f32
        }
    };
    let across = ((device.left, device.right), (display.left, display.right));
    let down = ((device.top, device.bottom), (display.top, display.bottom));
    let p = match info.penMask & PEN_MASK_PRESSURE {
        0 => 0.5,
        _ => info.pressure as f32 / 1024.,
    };
    Touch {
        x: part(fine.x, across.0, across.1, at.x) + origin.x as f32,
        y: part(fine.y, down.0, down.1, at.y) + origin.y as f32,
        p: p.clamp(0., 1.),
        eraser: info.penFlags & (PEN_FLAG_ERASER | PEN_FLAG_INVERTED) != 0,
    }
}

/// Whether the person has Windows' animations on.
pub fn moves() -> bool {
    use windows::core::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut on = BOOL(1);
    let to = Some((&raw mut on).cast());
    let how = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: the setting is a BOOL, which outlives the call.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, how) };
    on.as_bool()
}

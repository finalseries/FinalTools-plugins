//! A window that stands in FinalTools' panel (`Kind::Window` in the tree): FinalTools shows it, places it and hides it, and keeps
//! the keyboard. It has no frame and no ground of its own, is never active, and what is drawn in it comes softly each time
//! it is shown, as FinalTools' own panels do.

use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    px, size, Animation, AnimationExt, AnyWindowHandle, App, AsyncApp, Bounds, IntoElement, Styled,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The room under the input row of a panel whose manifest says `large`, unless the screen is smaller.
pub const LARGE: (f32, f32) = (980., 592.);
/// How long what is in the window takes to come, and from how far under its place.
const COMES: Duration = Duration::from_millis(200);
const RISES: f32 = 10.;

/// A window as FinalTools' panel wants it: hidden, without a frame or a ground. [`stand`] does the rest once it is there.
pub fn options((width, height): (f32, f32), cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        // It is never active, and as lively as one that is.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

/// A window that can stand in the panel.
#[derive(Clone)]
pub struct Stand {
    handle: u64,
    /// How often it was shown.
    shown: Rc<Cell<usize>>,
    /// It takes the keyboard when it is pressed.
    active: Rc<Cell<bool>>,
}

/// What stands before the window's procedure knows. It goes with the window.
struct Before {
    window: AnyWindowHandle,
    cx: AsyncApp,
    shown: Rc<Cell<usize>>,
    active: Rc<Cell<bool>>,
}

/// Makes the window one that can stand in the panel. None when Windows does not let it.
pub fn stand(window: &gpui::Window, cx: &App) -> Option<Stand> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let hwnd = HWND(handle.hwnd.get() as _);
    let (shown, active) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let before = Box::into_raw(Box::new(Before {
        window: window.window_handle(),
        cx: cx.to_async(),
        shown: shown.clone(),
        active: active.clone(),
    }));
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    // SAFETY: the window is this thread's and lives. `before` is given back when the window goes, or here when it was not
    // taken.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        let more = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, more | WS_EX_NOACTIVATE.0 as isize);
        if !SetWindowSubclass(hwnd, Some(stands), ID, before as usize).as_bool() {
            drop(Box::from_raw(before));
            return None;
        }
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags | SWP_NOOWNERZORDER);
    }
    let handle = hwnd.0 as usize as u64;
    Some(Stand {
        handle,
        shown,
        active,
    })
}

impl Stand {
    /// What the tree says of the window.
    pub fn handle(&self) -> u64 {
        self.handle
    }

    /// For something in it that the person types into by itself, as a web page: the window takes the keyboard now and whenever
    /// it is pressed, until it is not `on` any more. Not for the middle of something that has the [`App`], since the window
    /// is told at once. Whoever switches it off gives the keyboard back to FinalTools.
    pub fn activate(&self, on: bool) {
        self.active.set(on);
        let hwnd = HWND(self.handle as usize as _);
        // SAFETY: the window is this thread's; one that is gone does nothing.
        unsafe {
            let more = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let no = WS_EX_NOACTIVATE.0 as isize;
            let more = if on { more & !no } else { more | no };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, more);
            if on {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// All that is in the window: it comes softly each time FinalTools shows it, or stands there at once where the person has
    /// Windows' animations off.
    pub fn comes<E: IntoElement + Styled + 'static>(&self, all: E) -> impl IntoElement {
        let moves = moves();
        let how = Animation::new(COMES).with_easing(|t| 1. - (1. - t).powi(3));
        all.with_animation(("comes", self.shown.get()), how, move |all, t| {
            let t = if moves { t } else { 1. };
            all.opacity(t).top(px(RISES * (1. - t)))
        })
    }
}

/// Whether Windows animates what is inside windows.
pub fn moves() -> bool {
    let mut on = windows_core::BOOL(1);
    let into = Some((&raw mut on).cast());
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: the answer is of the size that is asked for.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, into, flags) };
    read.is_err() || on.as_bool()
}

const ID: usize = 1;

unsafe extern "system" fn stands(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    before: usize,
) -> LRESULT {
    let before = before as *mut Before;
    // SAFETY: `before` lives until the window's last message, and the messages have what Windows says they have.
    unsafe {
        match message {
            WM_MOUSEACTIVATE if !(*before).active.get() => return LRESULT(MA_NOACTIVATE as isize),
            // FinalTools has given it its size there already.
            WM_DPICHANGED => {
                let mut place = RECT::default();
                if GetWindowRect(hwnd, &mut place).is_ok() {
                    let place = (&raw const place).cast::<c_void>();
                    return DefSubclassProc(hwnd, message, w, LPARAM(place as isize));
                }
            }
            WM_WINDOWPOSCHANGING => {
                let to = &*(l.0 as *const WINDOWPOS);
                if to.flags.contains(SWP_SHOWWINDOW) && !IsWindowVisible(hwnd).as_bool() {
                    (*before).comes(hwnd);
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(stands), ID);
                drop(Box::from_raw(before));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}

impl Before {
    /// It is about to be shown. What it had when it was hidden is not to be seen again: the first picture of its coming is
    /// drawn now.
    fn comes(&self, hwnd: HWND) {
        self.shown.set(self.shown.get() + 1);
        let window = self.window;
        let again = move |cx: &mut AsyncApp| window.update(cx, |_, w, _| w.refresh());
        if again(&mut self.cx.clone()).is_ok() {
            // SAFETY: a message to a window of this thread.
            unsafe { SendMessageW(hwnd, WM_PAINT, None, None) };
        } else {
            // In the middle of something: a moment later.
            let later = async move |cx: &mut AsyncApp| drop(again(cx));
            self.cx.spawn(later).detach();
        }
    }
}

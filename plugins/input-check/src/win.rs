//! What is asked of Windows about windows: the one in FinalTools' panel, the input window it stands in, and one of its own.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The plug-in's window, and the one that has the keyboard while it is tested: FinalTools' input window for one in the
/// panel, which is never active itself, and else the same. As numbers, for other threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub own: isize,
    pub front: isize,
}

impl Place {
    pub fn new(own: HWND, front: HWND) -> Place {
        Place {
            own: own.0 as isize,
            front: front.0 as isize,
        }
    }

    /// Whether the keyboard is there now, and the person sees what is done with it. Nothing is listened to otherwise.
    pub fn holds(self) -> bool {
        // SAFETY: only asks. A window that is gone is not visible.
        unsafe {
            GetForegroundWindow().0 as isize == self.front
                && IsWindowVisible(HWND(self.own as _)).as_bool()
        }
    }
}

pub fn handle_of(window: &gpui::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// The window that `own` stands in, if it is in front: FinalTools puts `own` under the input row, as wide as its input
/// window and within it.
pub fn stands_in(own: HWND) -> Option<Place> {
    let place = |window| {
        let mut place = RECT::default();
        // SAFETY: only asks, and the place outlives the call.
        unsafe { GetWindowRect(window, &mut place) }
            .ok()
            .map(|()| place)
    };
    // SAFETY: only asks.
    let (front, seen) = unsafe { (GetForegroundWindow(), IsWindowVisible(own).as_bool()) };
    if !seen || front == own || front.is_invalid() {
        return None;
    }
    is_within(place(own)?, place(front)?).then(|| Place::new(own, front))
}

fn is_within(own: RECT, input: RECT) -> bool {
    (own.left, own.right) == (input.left, input.right)
        && own.left < own.right
        && own.top > input.top
        && own.top < own.bottom
        && own.bottom <= input.bottom
}

/// Makes the window one that can stand in FinalTools' panel: without a frame or a shadow, and never active, also when it is
/// pressed. FinalTools gives it its place. Its handle, as the number that FinalTools is told.
pub fn stand(window: &gpui::Window) -> Option<u64> {
    let hwnd = handle_of(window)?;
    let flags = SWP_NOMOVE
        | SWP_NOSIZE
        | SWP_NOZORDER
        | SWP_NOACTIVATE
        | SWP_FRAMECHANGED
        | SWP_NOOWNERZORDER;
    // SAFETY: the window is this thread's and lives, and what is put before its procedure needs nothing but the messages.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        let more = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, more | WS_EX_NOACTIVATE.0 as isize);
        SetWindowSubclass(hwnd, Some(stands), 1, 0).ok().ok()?;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
    }
    Some(hwnd.0 as usize as u64)
}

unsafe extern "system" fn stands(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the message as it came, but for the place in it, which outlives the call.
    unsafe {
        match message {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // FinalTools has given it its size there already.
            WM_DPICHANGED => {
                let mut place = RECT::default();
                match GetWindowRect(hwnd, &mut place) {
                    Ok(()) => DefSubclassProc(hwnd, message, w, LPARAM(&raw const place as isize)),
                    Err(_) => DefSubclassProc(hwnd, message, w, l),
                }
            }
            _ => DefSubclassProc(hwnd, message, w, l),
        }
    }
}

/// Whether the person has Windows' animations on.
pub fn moves() -> bool {
    use windows::core::BOOL;
    let mut on = BOOL(1);
    let to = Some((&raw mut on).cast());
    let how = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: the setting is a BOOL, which outlives the call.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, how) };
    on.as_bool()
}

/// The icon, and a frame as dark as the rest: the system's own setting may be another than FinalTools'.
pub fn dress(window: &gpui::Window, dark: bool) {
    let Some(hwnd) = handle_of(window) else {
        return;
    };
    let dark = i32::from(dark);
    // SAFETY: the window is this thread's and lives; the picture and the number outlive the calls that read them. The
    // icon is made once for a window and ends with the process.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let has = SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_BIG as usize)), None);
        if has.0 == 0 {
            let png = include_bytes!("window.png");
            let icon = CreateIconFromResourceEx(png, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR);
            if let Ok(icon) = icon {
                for which in [ICON_BIG, ICON_SMALL] {
                    let icon = LPARAM(icon.0 as isize);
                    SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(icon));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_input_window_is_what_the_panel_stands_in() {
        let place = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let input = place(100, 200, 1570, 1160);
        assert!(is_within(place(100, 272, 1570, 1160), input));
        // With a line of FinalTools' own under it.
        assert!(is_within(place(100, 272, 1570, 1124), input));
        for other in [
            // A window that is as large as the screen, one beside it, and one that is itself.
            place(0, 0, 2560, 1440),
            place(1600, 200, 2000, 1160),
            place(100, 272, 1570, 1160),
        ] {
            assert!(
                !is_within(place(100, 272, 1570, 1160), other),
                "{}",
                other.left
            );
        }
        assert!(!is_within(RECT::default(), RECT::default()));
    }
}

//! Keys, the mouse and what a screen reader has, in the windows of the stage.

use windows::core::{w, BSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::stage::{nap, until, Shown};

/// As if that key was pressed with those held, by whoever has the focus.
pub fn press(shown: Shown, held: &[VIRTUAL_KEY], key: VIRTUAL_KEY) {
    let to = focus(shown);
    let mut keys = [0; 256];
    for held in held {
        keys[usize::from(held.0)] = 0x80;
    }
    // SAFETY: only what is given and taken by the threads of this process.
    unsafe {
        let own = GetCurrentThreadId();
        let theirs = GetWindowThreadProcessId(shown.window, None);
        let _ = AttachThreadInput(own, theirs, true);
        let _ = SetKeyboardState(&keys);
        PostMessageW(Some(to), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(1)).unwrap();
        // It may be gone, for this.
        let _ = PostMessageW(Some(to), WM_KEYUP, WPARAM(key.0.into()), LPARAM(1));
        heard(shown);
        let _ = SetKeyboardState(&[0; 256]);
        let _ = AttachThreadInput(own, theirs, false);
    }
}

/// Waits until whatever was posted before was done, however busy the computer is: the content gets a sign that nobody sees, after
/// that.
#[track_caller]
pub fn heard(shown: Shown) {
    let content = Some(shown.content);
    // SAFETY: only asks, and the signs are those of Windows.
    unsafe {
        let now = SendMessageW(shown.content, WM_GETICON, None, None).0;
        let [one, other] = [IDI_WARNING, IDI_QUESTION].map(|n| LoadIconW(None, n).unwrap());
        let next = if now == one.0 as isize { other } else { one }.0 as isize;
        let _ = PostMessageW(content, WM_SETICON, WPARAM(0), LPARAM(next));
        until("the key", || {
            !IsWindow(content).as_bool()
                || SendMessageW(shown.content, WM_GETICON, None, None).0 == next
        });
    }
}

pub fn focus(shown: Shown) -> HWND {
    let mut how = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure says how long it is.
    unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(shown.window, None), &mut how) }.unwrap();
    how.hwndFocus
}

#[track_caller]
pub fn has_focus(shown: Shown, window: HWND) {
    until("the focus", || focus(shown) == window);
}

pub fn seen(shown: Shown, class: PCWSTR) -> Option<HWND> {
    let mut at = None;
    // SAFETY: only asks.
    unsafe {
        while let Ok(one) = FindWindowExW(Some(shown.window), at, class, PCWSTR::null()) {
            if GetWindowLongW(one, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
                return Some(one);
            }
            at = Some(one);
        }
    }
    None
}

pub fn field(shown: Shown) -> Option<HWND> {
    seen(shown, w!("EDIT"))
}

pub fn side(shown: Shown) -> Option<HWND> {
    seen(shown, w!("FinalTools.Preview.Side"))
}

/// How wide it is, in dots.
pub fn width(window: HWND) -> i32 {
    let mut at = RECT::default();
    // SAFETY: only asks.
    unsafe { GetClientRect(window, &mut at) }.unwrap();
    at.right
}

/// How far to the right it begins on the screen, in dots.
pub fn left(window: HWND) -> i32 {
    let mut at = RECT::default();
    // SAFETY: only asks.
    unsafe { GetWindowRect(window, &mut at) }.unwrap();
    at.left
}

/// Writes that in place of what is in the field.
pub fn write(shown: Shown, text: &str) {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let text = LPARAM(text.as_ptr() as isize);
    // SAFETY: the text outlives the call, and the window is this process's.
    unsafe { SendMessageW(field(shown).unwrap(), WM_SETTEXT, None, Some(text)) };
}

pub fn mouse(window: HWND, message: u32, (x, y): (i32, i32)) {
    let held = if message == WM_LBUTTONUP { 0 } else { 1 };
    let at = LPARAM((y << 16 | x & 0xFFFF) as isize);
    // SAFETY: the window is this process's.
    unsafe { SendMessageW(window, message, Some(WPARAM(held)), Some(at)) };
}

pub fn click(window: HWND, at: (i32, i32)) {
    mouse(window, WM_LBUTTONDOWN, at);
    mouse(window, WM_LBUTTONUP, at);
    nap(60);
}

pub fn drag(window: HWND, from: (i32, i32), to: (i32, i32)) {
    mouse(window, WM_LBUTTONDOWN, from);
    mouse(
        window,
        WM_MOUSEMOVE,
        ((from.0 + to.0) / 2, (from.1 + to.1) / 2),
    );
    mouse(window, WM_MOUSEMOVE, to);
    mouse(window, WM_LBUTTONUP, to);
    nap(60);
}

/// What a screen reader has.
pub struct Reader(pub IUIAutomation);

pub type Element = IUIAutomationElement;

impl Reader {
    pub fn new() -> Reader {
        // SAFETY: this thread has an apartment as long as it runs.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let all: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            // Before it does something it has the window come to the front, for which it waits two seconds: that is never done
            // on this desktop.
            all.SetAutoSetFocus(false).unwrap();
            Reader(all.into())
        }
    }

    pub fn of(&self, window: HWND) -> Element {
        // SAFETY: only asks.
        unsafe { self.0.ElementFromHandle(window) }.unwrap()
    }

    pub fn inside(&self, of: &Element) -> Vec<Element> {
        let mut all = Vec::new();
        // SAFETY: only asks.
        unsafe {
            let walker = self.0.RawViewWalker().unwrap();
            let mut next = walker.GetFirstChildElement(of);
            while let Ok(one) = next {
                next = walker.GetNextSiblingElement(&one);
                all.push(one);
            }
        }
        all
    }

    /// The first of that kind with that name, however deep.
    #[track_caller]
    pub fn find(&self, shown: Shown, kind: UIA_CONTROLTYPE_ID, name: &str) -> Element {
        let mut around = vec![self.of(shown.content)];
        while let Some(of) = around.pop() {
            for one in self.inside(&of) {
                if kind_of(&one) == kind && name_of(&one) == name {
                    return one;
                }
                around.push(one);
            }
        }
        panic!("no {name}");
    }

    pub fn text(&self, shown: Shown) -> IUIAutomationTextPattern {
        // SAFETY: only asks.
        unsafe {
            self.of(shown.content)
                .GetCurrentPatternAs(UIA_TextPatternId)
        }
        .unwrap()
    }

    #[track_caller]
    pub fn found(&self, shown: Shown, what: &str) -> IUIAutomationTextRange {
        // SAFETY: only asks.
        unsafe {
            let all = self.text(shown).DocumentRange().unwrap();
            let found = all.FindText(&BSTR::from(what), false, false);
            found.unwrap_or_else(|error| panic!("{what}: {error}"))
        }
    }

    /// Where that is seen in the content, in dots of the screen.
    #[track_caller]
    pub fn areas(&self, shown: Shown, what: &str) -> Vec<RECT> {
        shown.drawn();
        // SAFETY: only asks, and what is there is copied before it is let go of.
        unsafe {
            let all = self.found(shown, what).GetBoundingRectangles().unwrap();
            let mut places = std::ptr::null_mut();
            let count = self.0.SafeArrayToRectNativeArray(all, &mut places).unwrap();
            let copied = match count {
                0 => Vec::new(),
                count => std::slice::from_raw_parts(places, count as usize).to_vec(),
            };
            CoTaskMemFree(Some(places.cast()));
            SafeArrayDestroy(all).unwrap();
            copied
        }
    }

    /// The left end and the right end of the first of those, in the middle of the line, from the corner of the content.
    #[track_caller]
    pub fn place(&self, shown: Shown, what: &str) -> ((i32, i32), (i32, i32)) {
        // What changes between finding it and asking where it is leaves none until it is drawn again.
        let mut looks = (0..20).map(|_| self.areas(shown, what));
        let all = looks.find(|all| !all.is_empty());
        let at = all.unwrap_or_else(|| panic!("{what} is not seen"))[0];
        let mut from = POINT {
            x: at.left,
            y: (at.top + at.bottom) / 2,
        };
        // SAFETY: only asks.
        let _ = unsafe { ScreenToClient(shown.content, &mut from) };
        let to = from.x + at.right - at.left;
        ((from.x + 1, from.y), (to - 1, from.y))
    }

    pub fn picked(&self, shown: Shown) -> String {
        shown.drawn();
        // SAFETY: only asks.
        unsafe {
            let all = self.text(shown).GetSelection().unwrap();
            assert_eq!(all.Length().unwrap(), 1);
            said(&all.GetElement(0).unwrap())
        }
    }
}

pub fn said(range: &IUIAutomationTextRange) -> String {
    // SAFETY: only asks.
    String::from_utf16_lossy(&unsafe { range.GetText(-1) }.unwrap())
}

pub fn name_of(of: &Element) -> String {
    // SAFETY: only asks.
    String::from_utf16_lossy(&unsafe { of.CurrentName() }.unwrap())
}

pub fn kind_of(of: &Element) -> UIA_CONTROLTYPE_ID {
    // SAFETY: only asks.
    unsafe { of.CurrentControlType() }.unwrap()
}

pub fn number(of: &Element, what: UIA_PROPERTY_ID) -> i32 {
    // SAFETY: only asks.
    let value = unsafe { of.GetCurrentPropertyValue(what) }.unwrap();
    i32::try_from(&value).unwrap_or(-1)
}

/// The link the keys are at. None also if the content changed while it was gone through.
pub fn at_link(reader: &Reader, shown: Shown) -> Option<String> {
    shown.drawn();
    let mut around = vec![reader.of(shown.content)];
    while let Some(of) = around.pop() {
        // SAFETY: only asks.
        let (has_focus, kind) = unsafe { (of.CurrentHasKeyboardFocus(), of.CurrentControlType()) };
        if has_focus.is_ok_and(|is| is.as_bool()) && kind == Ok(UIA_HyperlinkControlTypeId) {
            // SAFETY: as above.
            let name = unsafe { of.CurrentName() }.ok()?;
            return Some(String::from_utf16_lossy(&name));
        }
        around.extend(reader.inside(&of));
    }
    None
}

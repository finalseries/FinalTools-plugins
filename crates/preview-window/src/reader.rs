//! What a screen reader has of the content: a window with a name, as any, that can say something without having the focus.
//! What Windows makes of a window by itself cannot: who hears of it is not told where it came from. In it is each line of a
//! card, one after another, or the text as such ([`Whole`]).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::core::{implement, IUnknown, Interface, Result, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::body::Script;
use crate::desk::Id;
use crate::outline::Way;
use crate::reading::{array, News, Now, Reading, Whole};
use crate::system::window;

/// All of it is asked for on the thread of the window.
pub(crate) struct Lines {
    pub window: isize,
    /// Each with where it is in the window.
    all: Mutex<Vec<(String, RECT)>>,
    pub text: Arc<Reading>,
    /// Of a text, whose name changes with every row it is moved by.
    name: Mutex<String>,
}

/// Where that part of the window is on the screen.
pub(crate) fn on_screen(of: isize, at: RECT) -> UiaRect {
    let mut corner = POINT {
        x: at.left,
        y: at.top,
    };
    // SAFETY: only asks.
    let _ = unsafe { ClientToScreen(window(of), &mut corner) };
    UiaRect {
        left: corner.x.into(),
        top: corner.y.into(),
        width: (at.right - at.left).into(),
        height: (at.bottom - at.top).into(),
    }
}

impl Lines {
    fn all(&self) -> MutexGuard<'_, Vec<(String, RECT)>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// All of the content.
    pub fn root(self: &Arc<Self>) -> IRawElementProviderFragment {
        Content(self.clone()).into()
    }

    fn all_of(&self) -> RECT {
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let _ = unsafe { GetClientRect(window(self.window), &mut inside) };
        inside
    }

    /// Whether the keys are in it.
    pub fn has_focus(&self) -> bool {
        // SAFETY: only asks.
        (unsafe { GetFocus() }) == window(self.window)
    }

    fn on_screen(&self, at: RECT) -> UiaRect {
        on_screen(self.window, at)
    }
}

/// There is none, which is no error.
pub(crate) fn none<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Content(Arc<Lines>);

impl Content {
    fn line(&self, n: usize) -> Result<IRawElementProviderFragment> {
        if n >= self.0.all().len() {
            return none();
        }
        Ok(Line(self.0.clone(), n).into())
    }
}

impl IRawElementProviderSimple_Impl for Content_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        // On the thread of the window, whoever asks.
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> Result<IUnknown> {
        if what != UIA_TextPatternId || !self.0.text.is_text() {
            return none();
        }
        ITextProvider::from(Whole(self.0.text.clone())).cast()
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let is_text = self.0.text.is_text();
        Ok(if what == UIA_ControlTypePropertyId && is_text {
            UIA_DocumentControlTypeId.0.into()
        } else if what == UIA_NamePropertyId && is_text {
            let name = self.0.name.lock().unwrap_or_else(PoisonError::into_inner);
            BSTR::from(name.as_str()).into()
        } else if what == UIA_IsKeyboardFocusablePropertyId {
            true.into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            (self.0.has_focus() && self.0.text.link().is_none()).into()
        } else {
            // The rest is as Windows knows it, and the name that of the window.
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: only asks, of a window of this thread's.
        unsafe { UiaHostProviderFromHwnd(window(self.0.window)) }
    }
}

impl IRawElementProviderFragment_Impl for Content_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let count = self.0.all().len();
        let to = if way == NavigateDirection_FirstChild {
            Some(Way::First)
        } else if way == NavigateDirection_LastChild {
            Some(Way::Last)
        } else {
            None
        };
        if let Some(element) = to.and_then(|way| self.0.outer(way)) {
            return Ok(element.into());
        }
        if way == NavigateDirection_FirstChild {
            self.line(0)
        } else if way == NavigateDirection_LastChild {
            self.line(count.wrapping_sub(1))
        } else {
            // What is around it Windows knows.
            none()
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // That of the window.
        none()
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self.0.on_screen(self.0.all_of()))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> Result<()> {
        // Windows does so for a window.
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Content(self.0.clone()).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Content_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let is_in = |at: &UiaRect| {
            (at.left..at.left + at.width).contains(&x) && (at.top..at.top + at.height).contains(&y)
        };
        if !is_in(&self.0.on_screen(self.0.all_of())) {
            return none();
        }
        let place = self.0.text.place_at(x, y);
        if let Some(element) = place.and_then(|at| self.0.element_at(at, (x, y))) {
            return Ok(element.into());
        }
        let found = {
            let all = self.0.all();
            all.iter().position(|(_, at)| is_in(&self.0.on_screen(*at)))
        };
        // Between the lines there is only the whole of it.
        found.map_or_else(|| Ok(Content(self.0.clone()).into()), |n| self.line(n))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let link = self.0.text.link().filter(|_| self.0.has_focus());
        let link = link.and_then(|at| self.0.around(&at));
        link.map_or_else(none, |link| Ok(link.into()))
    }
}

/// The line with this number, whatever stands there now.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment)]
struct Line(Arc<Lines>, usize);

impl Line {
    fn get(&self) -> Result<(String, RECT)> {
        let all = self.0.all();
        let gone = || windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into();
        all.get(self.1).cloned().ok_or_else(gone)
    }
}

impl IRawElementProviderSimple_Impl for Line_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (says, at) = self.get()?;
        Ok(if what == UIA_NamePropertyId {
            BSTR::from(says).into()
        } else if what == UIA_ControlTypePropertyId {
            UIA_TextControlTypeId.0.into()
        } else if what == UIA_IsControlElementPropertyId || what == UIA_IsContentElementPropertyId {
            true.into()
        } else if what == UIA_IsKeyboardFocusablePropertyId {
            false.into()
        } else if what == UIA_IsOffscreenPropertyId {
            let inside = self.0.all_of();
            (at.bottom <= inside.top || at.top >= inside.bottom).into()
        } else {
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Line_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let root = Content(self.0.clone());
        if way == NavigateDirection_Parent {
            Ok(root.into())
        } else if way == NavigateDirection_NextSibling {
            root.line(self.1 + 1)
        } else if way == NavigateDirection_PreviousSibling {
            root.line(self.1.wrapping_sub(1))
        } else {
            none()
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let id = [UiaAppendRuntimeId as i32, self.1 as i32];
        array(VT_I4, id.iter().map(|part| std::ptr::from_ref(part).cast()))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let (_, at) = self.get()?;
        let inside = self.0.all_of();
        // Only what is seen of it.
        let at = RECT {
            top: at.top.clamp(inside.top, inside.bottom),
            bottom: at.bottom.clamp(inside.top, inside.bottom),
            ..at
        };
        Ok(self.0.on_screen(at))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Content(self.0.clone()).into())
    }
}

pub(crate) struct Reader {
    window: HWND,
    lines: Arc<Lines>,
    content: IRawElementProviderSimple,
}

impl Reader {
    pub fn new(id: Id, window: HWND) -> Reader {
        let lines = Arc::new_cyclic(|lines| Lines {
            window: window.0 as isize,
            all: Mutex::default(),
            text: Arc::new(Reading::new(id, window.0 as isize, lines.clone())),
            name: Mutex::default(),
        });
        let content = Content(lines.clone()).into();
        Reader {
            window,
            lines,
            content,
        }
    }

    /// The lines there are now, and where in the window.
    pub fn set(&self, lines: Vec<(String, RECT)>) {
        let now = lines.len();
        let before = std::mem::replace(&mut *self.lines.all(), lines).len();
        // A number that is another one now is no news: it may be one all the time.
        if before == now {
            return;
        }
        // SAFETY: only tells.
        unsafe {
            if UiaClientsAreListening().as_bool() {
                let how = StructureChangeType_ChildrenInvalidated;
                let _ = UiaRaiseStructureChangedEvent(&self.content, how, std::ptr::null_mut(), 0);
            }
        }
    }

    /// The text there is now, if it is one, and what it is called.
    pub fn read(&self, script: Option<Script>, name: String) {
        *self
            .lines
            .name
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = name;
        let news = self.lines.text.set(script.map(|script| Now {
            letters: Arc::downgrade(&script.letters),
            outline: script.outline.as_ref().map(Arc::downgrade),
            picked: script.picked,
            link: script.link,
            seen: script.seen,
        }));
        let event = match news {
            News::Nothing => return,
            News::Picked => UIA_Text_TextSelectionChangedEventId,
            News::Link(at) => return self.lines.at_link(&at),
            News::Text => UIA_Text_TextChangedEventId,
        };
        // SAFETY: only tells.
        unsafe {
            if UiaClientsAreListening().as_bool() {
                if news == News::Text {
                    let how = StructureChangeType_ChildrenInvalidated;
                    let none = std::ptr::null_mut();
                    let _ = UiaRaiseStructureChangedEvent(&self.content, how, none, 0);
                }
                let _ = UiaRaiseAutomationEvent(&self.content, event);
            }
        }
    }

    /// The answer to `WM_GETOBJECT`, if that is asked for here.
    pub fn answer(&self, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: with what came with the message, for a window of this thread's.
        let answer = || unsafe { UiaReturnRawElementProvider(self.window, w, l, &self.content) };
        (l.0 as i32 == UiaRootObjectId).then(answer)
    }

    pub fn say(&self, says: &str) {
        // SAFETY: the texts outlive the calls.
        unsafe {
            if !UiaClientsAreListening().as_bool() {
                return;
            }
            let (says, what) = (BSTR::from(says), BSTR::from("preview"));
            let _ = UiaRaiseNotificationEvent(
                &self.content,
                NotificationKind_ActionCompleted,
                NotificationProcessing_MostRecent,
                &says,
                &what,
            );
        }
    }

    /// The window goes. Whoever still has something of it finds nothing there.
    pub fn end(&self) {
        self.lines.all().clear();
        self.lines.text.set(None);
        // SAFETY: as Windows wants to be told of it.
        unsafe {
            UiaReturnRawElementProvider(self.window, WPARAM(0), LPARAM(0), None);
            let _ = UiaDisconnectProvider(&self.content);
        }
    }
}

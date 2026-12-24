//! What a screen reader has of the content: a window with a name, as any, that can say something without having the focus.
//! What Windows makes of a window by itself cannot: who hears of it is not told where it came from.

use windows::core::{implement, IUnknown, Result, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

use crate::system::window;

#[implement(IRawElementProviderSimple)]
struct Content(isize);

impl IRawElementProviderSimple_Impl for Content_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        // On the thread of the window, whoever asks.
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        // None, which is no error.
        Err(windows::core::Error::empty())
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(if what == UIA_IsKeyboardFocusablePropertyId {
            true.into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            // SAFETY: only asks.
            (unsafe { GetFocus() } == window(self.0)).into()
        } else {
            // The rest is as Windows knows it, and the name that of the window.
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: only asks, of a window of this thread's.
        unsafe { UiaHostProviderFromHwnd(window(self.0)) }
    }
}

pub(crate) struct Reader {
    window: HWND,
    content: IRawElementProviderSimple,
}

impl Reader {
    pub fn new(window: HWND) -> Reader {
        let content = Content(window.0 as isize).into();
        Reader { window, content }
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
        // SAFETY: as Windows wants to be told of it.
        unsafe {
            UiaReturnRawElementProvider(self.window, WPARAM(0), LPARAM(0), None);
            let _ = UiaDisconnectProvider(&self.content);
        }
    }
}

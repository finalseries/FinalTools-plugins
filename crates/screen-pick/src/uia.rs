//! What is asked of Windows: which windows there are, and through UI Automation what is in them.

use std::time::{Duration, Instant};

use windows::core::{w, Interface, Result, BOOL, BSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_Full, CUIAutomation8, IUIAutomation, IUIAutomation2,
    IUIAutomationCacheRequest, IUIAutomationElement, TreeScope, TreeScope_Children,
    TreeScope_Element, UIA_BoundingRectanglePropertyId, UIA_ComboBoxControlTypeId,
    UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_NamePropertyId, UIA_ValueValuePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, GWL_EXSTYLE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::tree::{Facts, Rect, Source, Tree};

/// How long a program may take to answer one question. One that hangs is left at its window.
const ANSWER: Duration = Duration::from_millis(1_000);
/// And a window to hide.
const HIDING: Duration = Duration::from_millis(600);

impl From<RECT> for Rect {
    fn from(r: RECT) -> Rect {
        Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Window {
    pub handle: isize,
    pub rect: Rect,
    pub process: u32,
}

impl Window {
    /// What is written in its title bar.
    pub fn title(&self) -> String {
        let mut text = [0; 512];
        // SAFETY: no more is written than there is room for. Of another program's window it is what Windows has of it, so that
        // one that hangs is not waited for.
        let length = unsafe { GetWindowTextW(HWND(self.handle as _), &mut text) };
        let length = length.max(0) as usize;
        String::from_utf16_lossy(&text[..length])
    }

    /// The file of the program it is of.
    pub fn program(&self) -> Option<String> {
        let mut path = [0; 1024];
        let mut length = path.len() as u32;
        // SAFETY: no more is written than there is room for, and what is opened is closed.
        unsafe {
            let process =
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.process).ok()?;
            let to = PWSTR(path.as_mut_ptr());
            let said = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, to, &mut length);
            let _ = CloseHandle(process);
            said.ok()?;
        }
        let path = String::from_utf16_lossy(&path[..length as usize]);
        path.rsplit('\\').next().map(Into::into)
    }
}

/// The windows that are on the screen, the one in front first. Those a press goes through are none.
pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the list below, which outlives the call; the rest only asks, and says how much room there is.
        unsafe {
            let how = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            if !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
                || how & WS_EX_TRANSPARENT.0 != 0
            {
                return true.into();
            }
            let mut hidden = 0_u32;
            let size = size_of_val(&hidden) as u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut hidden).cast(), size);
            let mut rect = RECT::default();
            let size = size_of_val(&rect) as u32;
            let to = (&raw mut rect).cast();
            let told = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, to, size);
            let rect = Rect::from(rect);
            if hidden == 0 && told.is_ok() && !rect.is_empty() {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                (*(all.0 as *mut Vec<Window>)).push(Window {
                    handle: window.0 as isize,
                    rect,
                    process,
                });
            }
        }
        true.into()
    }
    let mut all: Vec<Window> = Vec::new();
    // SAFETY: it calls back on this thread, before it returns.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// Has the window in front make room, if it is one of `process`, and waits until it did: FinalTools hides its own as soon as
/// another program is in front. That is then the one that was under it.
pub fn uncover(process: u32) {
    // SAFETY: only asks, and says which window is to be in front.
    unsafe {
        let front = GetForegroundWindow().0 as isize;
        let all = windows();
        let Some(at) = all
            .iter()
            .position(|w| w.handle == front && w.process == process)
        else {
            return;
        };
        let takes = |w: &&Window| {
            let how = GetWindowLongPtrW(HWND(w.handle as _), GWL_EXSTYLE) as u32;
            w.process != process && how & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) == 0
        };
        let next = all[at + 1..]
            .iter()
            .find(takes)
            .map(|w| HWND(w.handle as _));
        // With nothing else open there is the desktop.
        let next = next.or_else(|| FindWindowW(w!("Progman"), None).ok());
        if let Some(next) = next {
            let _ = SetForegroundWindow(next);
        }
        let until = Instant::now() + HIDING;
        while Instant::now() < until && windows().iter().any(|w| w.handle == front) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // The screen without it is there with the next picture, and surely with the one after that.
        let _ = DwmFlush();
        let _ = DwmFlush();
    }
}

/// For one thread, which has begun with COM.
#[derive(Clone)]
pub struct Uia {
    automation: IUIAutomation,
    parts: IUIAutomationCacheRequest,
    one: IUIAutomationCacheRequest,
}

impl Uia {
    pub fn new() -> Result<Uia> {
        // SAFETY: calls on objects made here.
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let limits: IUIAutomation2 = automation.cast()?;
            let limit = ANSWER.as_millis() as u32;
            limits.SetConnectionTimeout(limit)?;
            limits.SetTransactionTimeout(limit)?;
            let request = |scope| -> Result<IUIAutomationCacheRequest> {
                let request = automation.CreateCacheRequest()?;
                for what in [
                    UIA_BoundingRectanglePropertyId,
                    UIA_ControlTypePropertyId,
                    UIA_NamePropertyId,
                    UIA_IsPasswordPropertyId,
                    UIA_IsOffscreenPropertyId,
                    UIA_ValueValuePropertyId,
                ] {
                    request.AddProperty(what)?;
                }
                request.SetAutomationElementMode(AutomationElementMode_Full)?;
                request.SetTreeFilter(&automation.ControlViewCondition()?)?;
                request.SetTreeScope(scope)?;
                Ok(request)
            };
            let parts = request(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
            let one = request(TreeScope_Element)?;
            Ok(Uia {
                automation,
                parts,
                one,
            })
        }
    }

    pub fn tree(&self, window: &Window) -> Result<Tree<Uia>> {
        // SAFETY: a window that is gone by now is an error.
        let root = unsafe {
            self.automation
                .ElementFromHandleBuildCache(HWND(window.handle as _), &self.one)?
        };
        let mut facts = facts(&root);
        // With the shadow that it has for the program, and without for the eye.
        facts.rect = window.rect;
        Ok(Tree::new(self.clone(), root, facts))
    }
}

/// What came with it.
fn facts(element: &IUIAutomationElement) -> Facts {
    // SAFETY: all of this was asked for with the element, and is read from it.
    unsafe {
        let kind = element.CachedControlType().unwrap_or_default();
        let secret = element.CachedIsPassword().is_ok_and(|is| is.as_bool());
        // A page's is its address, which may hold what opens it.
        let typed = [UIA_EditControlTypeId, UIA_ComboBoxControlTypeId].contains(&kind) && !secret;
        let value = typed.then(|| {
            element
                .GetCachedPropertyValue(UIA_ValueValuePropertyId)
                .ok()
        });
        let value = value.flatten().and_then(|v| BSTR::try_from(&v).ok());
        Facts {
            rect: element.CachedBoundingRectangle().unwrap_or_default().into(),
            kind: kind.0,
            name: element
                .CachedName()
                .map(|n| String::from_utf16_lossy(&n))
                .unwrap_or_default(),
            value: value
                .map(|v| String::from_utf16_lossy(&v))
                .unwrap_or_default(),
            secret,
            away: element.CachedIsOffscreen().is_ok_and(|is| is.as_bool()),
        }
    }
}

impl Source for Uia {
    type Node = IUIAutomationElement;

    fn parts(&mut self, of: &IUIAutomationElement) -> Option<Vec<(IUIAutomationElement, Facts)>> {
        // SAFETY: calls on live objects of this thread.
        unsafe {
            let fresh = of.BuildUpdatedCache(&self.parts).ok()?;
            // No list is an empty one.
            let Ok(all) = fresh.GetCachedChildren() else {
                return Some(Vec::new());
            };
            let count = all.Length().ok()?;
            let parts = (0..count).filter_map(|n| all.GetElement(n).ok());
            Some(
                parts
                    .map(|part| (facts(&part), part))
                    .map(|(f, p)| (p, f))
                    .collect(),
            )
        }
    }
}

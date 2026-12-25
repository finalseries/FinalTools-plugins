//! What File Explorer says of its lists, through the interfaces it has for that: nothing is copied, clicked or selected.
//! Every call here waits for File Explorer.

use std::cell::OnceCell;
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::ffi::OsStringExt;

use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Storage::EnhancedStorage::{PKEY_DateModified, PKEY_Size};
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemServices::{
    SFGAO_FILESYSTEM, SFGAO_FLAGS, SFGAO_FOLDER, SFGAO_STREAM,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::Ime::{ImmGetDefaultIMEWnd, IME_CMODE_NATIVE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};

use crate::before::{Focus, List};
use crate::item::{Item, What};
use crate::machine::{Reading, Source, Standing};
use crate::reader::{Explorer, Way};
use crate::win;

/// Windows' own File Explorer.
pub struct Real;

impl Way for Real {
    type Explorer = Shell;

    fn open(&self) -> Shell {
        // An apartment of its own, as the window of a view is told to no other (`RPC_E_CANTCALLOUT_ININPUTSYNCCALL`). It has
        // no windows of its own and gives no object of its own away, so nobody calls it while it waits for a question.
        // SAFETY: this thread's own, for as long as it runs: every object is of this thread and dropped before `Shell` is.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            // Or a call that hangs could not be given up.
            let _ = CoEnableCallCancellation(None);
        }
        Shell::default()
    }

    fn take_back(&self, thread: u32) {
        win::take_back(thread);
    }
}

#[derive(Default)]
pub struct Shell {
    tabs: Vec<Tab>,
    automation: OnceCell<IUIAutomation>,
}

/// A tab File Explorer was asked about before.
struct Tab {
    source: Source,
    browser: IShellBrowser,
    /// None for the desktop.
    page: Option<IWebBrowser2>,
}

type Said<T> = windows::core::Result<T>;

impl Drop for Shell {
    fn drop(&mut self) {
        self.tabs.clear();
        self.automation.take();
        // SAFETY: the counterpart of the one in `open`, after everything that needs it.
        unsafe { CoUninitialize() };
    }
}

impl Explorer for Shell {
    fn list(&mut self, list: List) -> Option<Reading> {
        let tab = win::tab_of(list.window, list.view);
        let source = Source {
            window: list.window,
            tab,
        };
        // Only a list of a window File Explorer has on its own list.
        self.reading(source).filter(|r| r.view == list.view)
    }

    fn front(&mut self, source: Source) -> Option<Reading> {
        let tab = win::front_tab(source.window, source.tab)?;
        self.reading(Source { tab, ..source })
    }

    fn has_input_method(&mut self, window: isize) -> bool {
        const WM_IME_CONTROL: u32 = 0x0283;
        const IMC_GETCONVERSIONMODE: usize = 1;
        const IMC_GETOPENSTATUS: usize = 5;
        // SAFETY: only asks, and the answer is written to a number that outlives the call.
        let ask = |what| unsafe {
            let to = ImmGetDefaultIMEWnd(HWND(window as _));
            let mut answer = 0;
            SendMessageTimeoutW(
                to,
                WM_IME_CONTROL,
                WPARAM(what),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                200,
                Some(&mut answer),
            );
            answer as u32
        };
        ask(IMC_GETOPENSTATUS) != 0 && ask(IMC_GETCONVERSIONMODE) & IME_CMODE_NATIVE.0 != 0
    }

    fn forget(&mut self) {
        self.tabs.clear();
        self.automation.take();
    }
}

impl Shell {
    fn reading(&mut self, source: Source) -> Option<Reading> {
        if let Some(at) = self.tabs.iter().position(|t| t.source == source) {
            match self.read(&self.tabs[at]) {
                Ok(reading) => return Some(reading),
                // It is another one's by now, or File Explorer is a new one.
                Err(_) => drop(self.tabs.remove(at)),
            }
        }
        self.tabs
            .retain(|t| win::standing(t.source) != Standing::Closed);
        let tab = find(source).ok().flatten()?;
        let reading = self.read(&tab).ok()?;
        self.tabs.push(tab);
        Some(reading)
    }

    fn read(&self, tab: &Tab) -> Said<Reading> {
        // SAFETY: calls to objects this thread holds. What they allocate for it is freed by `text`.
        unsafe {
            let shown = tab.browser.QueryActiveShellView()?;
            let view = shown.GetWindow()?.0 as isize;
            let folder: IFolderView2 = shown.cast()?;
            let (mut place, mut busy) = (0, false);
            if let Some(page) = &tab.page {
                busy = page.Busy()?.as_bool();
                let address = page.LocationURL()?;
                if !address.is_empty() {
                    let mut hasher = DefaultHasher::new();
                    address.hash(&mut hasher);
                    place = hasher.finish() | 1;
                }
            }
            let selected = folder.ItemCount(SVGIO_SELECTION)?;
            // By the index, which is the order they are seen in, sorted and grouped as they are.
            // The list of the desktop looks for one after the index that is given, the others from there on.
            let index = folder.GetSelectedItem(-1).ok().filter(|&index| index >= 0);
            let first = match index.map_or_else(|| folder.GetSelectedItem(0), Ok) {
                Ok(index) if index >= 0 && selected > 0 => {
                    let mut first = item(&folder.GetItem(index)?)?;
                    if tab.page.is_none() {
                        first.spot = spot(&folder, index, view);
                    }
                    Some(first)
                }
                _ if selected == 0 => None,
                // It may be on its way from one to another. Not known is not "nothing".
                Ok(_) => return Err(E_FAIL.into()),
                Err(error) => return Err(error),
            };
            Ok(Reading {
                source: tab.source,
                view,
                place,
                busy,
                heading: self.is_heading(&folder, view),
                selected: selected.unsigned_abs(),
                first,
            })
        }
    }

    /// Whether the focus is in the list and yet on none of its items. Only a list with groups has something else in it,
    /// and the pages of Windows' own, which are not drawn as the others.
    fn is_heading(&self, folder: &IFolderView2, view: isize) -> bool {
        let now = win::now();
        let here = matches!(now.focus, Focus::List(list) if list.view == view);
        // SAFETY: as in `read`.
        let grouped = unsafe {
            let mut by = PROPERTYKEY::default();
            folder.GetGroupBy(&mut by, None).is_ok() && by != PROPERTYKEY::default()
        };
        if !here || (!grouped && !win::is_page(now.focused)) {
            return false;
        }
        let kind = self.focused_kind();
        // Not known is not an item.
        !kind.is_ok_and(|kind| ITEMS.contains(&kind))
    }

    fn focused_kind(&self) -> Said<UIA_CONTROLTYPE_ID> {
        // SAFETY: as in `read`.
        unsafe {
            let automation = match self.automation.get() {
                Some(automation) => automation,
                None => {
                    let new = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
                    self.automation.get_or_init(|| new)
                }
            };
            automation.GetFocusedElement()?.CurrentControlType()
        }
    }
}

/// What may have the focus in a list besides a heading: an item, or the list as a whole.
const ITEMS: [UIA_CONTROLTYPE_ID; 5] = [
    UIA_ListItemControlTypeId,
    UIA_DataItemControlTypeId,
    UIA_ListControlTypeId,
    UIA_DataGridControlTypeId,
    UIA_TreeItemControlTypeId,
];

/// The tab, among all the windows of File Explorer.
fn find(source: Source) -> Said<Option<Tab>> {
    // SAFETY: as in `read`.
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        if win::is_desktop(source.window) {
            let (nowhere, mut window) = (VARIANT::default(), 0);
            let how = SWFO_NEEDDISPATCH;
            let desktop =
                windows.FindWindowSW(&nowhere, &nowhere, SWC_DESKTOP, &mut window, how)?;
            let services: IServiceProvider = desktop.cast()?;
            let browser = services.QueryService(&SID_STopLevelBrowser)?;
            return Ok(Some(Tab {
                source,
                browser,
                page: None,
            }));
        }
        for n in 0..windows.Count()? {
            // One may go while the others are asked.
            let tab = windows
                .Item(&VARIANT::from(n))
                .and_then(|w| tab(&w, source));
            if let Ok(Some(tab)) = tab {
                return Ok(Some(tab));
            }
        }
        Ok(None)
    }
}

/// # Safety
/// On a thread that may call it.
unsafe fn tab(window: &IDispatch, source: Source) -> Said<Option<Tab>> {
    // SAFETY: as the caller says.
    unsafe {
        let page: IWebBrowser2 = window.cast()?;
        if page.HWND()?.0 != source.window {
            return Ok(None);
        }
        let services: IServiceProvider = page.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?.GetWindow()?;
        let its = win::tab_of(source.window, view.0 as isize);
        Ok((its == source.tab).then_some(Tab {
            source,
            browser,
            page: Some(page),
        }))
    }
}

/// # Safety
/// On a thread that may call it.
unsafe fn item(item: &IShellItem) -> Said<Item> {
    // SAFETY: as the caller says.
    unsafe {
        let asked = SFGAO_FILESYSTEM | SFGAO_FOLDER | SFGAO_STREAM;
        let is = item.GetAttributes(asked).unwrap_or(SFGAO_FLAGS(0));
        let name = |kind| item.GetDisplayName(kind).map(|t| text(t));
        let id = name(SIGDN_DESKTOPABSOLUTEPARSING)?;
        let title = OsString::from_wide(&name(SIGDN_NORMALDISPLAY)?);
        let title = title.to_string_lossy().into_owned();
        let on_disk = is & SFGAO_FILESYSTEM == SFGAO_FILESYSTEM;
        let path = name(SIGDN_FILESYSPATH).ok().filter(|_| on_disk);
        // An archive is a folder for File Explorer, and a file all the same.
        let folder = is & SFGAO_FOLDER == SFGAO_FOLDER && is & SFGAO_STREAM != SFGAO_STREAM;
        let own = name(SIGDN_PARENTRELATIVEPARSING)?;
        let what = match (&path, folder) {
            (None, _) => What::Other,
            (_, true) => What::Folder,
            (_, false) => What::File,
        };
        let (mut size, mut modified) = (None, None);
        if what == What::Other && !folder {
            if let Ok(item) = item.cast::<IShellItem2>() {
                size = item.GetUInt64(&PKEY_Size).ok();
                let time = item.GetFileTime(&PKEY_DateModified).ok();
                modified =
                    time.map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime));
            }
        }
        Ok(Item {
            what,
            path: path.map(|p| OsString::from_wide(&p)),
            name: OsString::from_wide(&own),
            title,
            size,
            modified,
            id,
            spot: None,
        })
    }
}

/// Where on the screen an item of this list is.
///
/// # Safety
/// On a thread that may call it.
unsafe fn spot(folder: &IFolderView2, index: i32, view: isize) -> Option<(i32, i32)> {
    // SAFETY: as the caller says; the id is freed, as it is this process's.
    unsafe {
        let id = folder.Item(index).ok()?;
        let at = folder.GetItemPosition(id);
        CoTaskMemFree(Some(id.cast_const().cast()));
        let mut at = at.ok()?;
        // In the dots of the screen, whatever this process takes for one.
        let before = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let done = ClientToScreen(HWND(view as _), &mut at).as_bool();
        SetThreadDpiAwarenessContext(before);
        done.then_some((at.x, at.y))
    }
}

/// # Safety
/// `text` is one this process is to free, and ends with a 0.
unsafe fn text(text: PWSTR) -> Vec<u16> {
    // SAFETY: as the caller says; it is not used after it is freed.
    unsafe {
        let copy = text.as_wide().to_vec();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

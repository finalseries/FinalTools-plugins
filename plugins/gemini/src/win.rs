//! What is asked of Windows: the Gemini app's page through UI Automation, the clipboard, and the browser.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;
use std::time::{Duration, Instant};

use ft_plugin_guest::outlive;
use windows::core::{w, Result, BOOL, BSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, FILETIME, HANDLE, HGLOBAL, HWND, LPARAM, SYSTEMTIME,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{SafeArrayDestroy, CF_UNICODETEXT};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTimeEx,
    DYNAMIC_TIME_ZONE_INFORMATION,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, ExpandCollapseState_Collapsed, IUIAutomation, IUIAutomation2,
    IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, IUIAutomationValuePattern,
    TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_ExpandCollapsePatternId, UIA_HyperlinkControlTypeId, UIA_InvokePatternId,
    UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_RadioButtonControlTypeId, UIA_ValuePatternId,
    UIA_ValueValuePropertyId,
};
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, GetClassNameW, GetForegroundWindow,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync,
    HWND_MESSAGE, SW_RESTORE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

use crate::app::{self, place, Button, Gemini, Look, Place};
use ai_line::who::Who;

/// How long one question to the app's page may take.
const ANSWER: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(50);
/// How long the list of models has to open.
const LIST: Duration = Duration::from_secs(3);

/// The app as Google's installer puts it there, for this Windows account.
fn program() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let exe = Path::new(&local).join(r"Google\Gemini\Gemini.exe");
    exe.is_file().then_some(exe)
}

/// When yesterday and this day began on the wall, in Unix seconds.
pub fn days() -> Result<[u64; 2]> {
    // SAFETY: it only gives a structure back.
    days_at(unsafe { GetLocalTime() }, None)
}

/// The same at `now` in `zone`, or in this computer's. A day in which the clocks change has 23 or 25 hours.
fn days_at(now: SYSTEMTIME, zone: Option<&DYNAMIC_TIME_ZONE_INFORMATION>) -> Result<[u64; 2]> {
    /// Hundreds of nanoseconds.
    const SECOND: u64 = 10_000_000;
    /// From 1601 to 1970.
    const UNIX: u64 = 11_644_473_600;
    let ticks = |time: &SYSTEMTIME| -> Result<u64> {
        let mut file = FILETIME::default();
        // SAFETY: both structures live through the call.
        unsafe { SystemTimeToFileTime(time, &mut file) }?;
        Ok(u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime))
    };
    let today = SYSTEMTIME {
        wYear: now.wYear,
        wMonth: now.wMonth,
        wDay: now.wDay,
        ..Default::default()
    };
    // The day before in the calendar, whatever its hours.
    let before = ticks(&today)? - 86_400 * SECOND;
    let before = FILETIME {
        dwLowDateTime: before as u32,
        dwHighDateTime: (before >> 32) as u32,
    };
    let mut yesterday = SYSTEMTIME::default();
    // SAFETY: as above.
    unsafe { FileTimeToSystemTime(&before, &mut yesterday) }?;
    let began = |day: &SYSTEMTIME| -> Result<u64> {
        let mut utc = SYSTEMTIME::default();
        // SAFETY: as above; without a zone it is this computer's.
        unsafe { TzSpecificLocalTimeToSystemTimeEx(zone.map(std::ptr::from_ref), day, &mut utc) }?;
        Ok((ticks(&utc)? / SECOND).saturating_sub(UNIX))
    };
    Ok([began(&yesterday)?, began(&today)?])
}

/// Whether there is an app here that takes a question.
pub fn installed(who: Who) -> bool {
    match who {
        Who::Gemini => program().is_some(),
        Who::Claude => opens(w!("claude")),
        // Neither says how its app would be given one.
        Who::ChatGpt | Who::Grok => false,
    }
}

/// Whether an app opens addresses that begin so.
fn opens(scheme: PCWSTR) -> bool {
    let mut length = 0;
    // SAFETY: only the length of the app's name is asked for.
    let found = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_FRIENDLYAPPNAME,
            scheme,
            None,
            None,
            &mut length,
        )
    };
    found.is_ok() && length > 1
}

/// Opens an address in the person's browser, or in the Claude app when it is one of its; both go on when the plug-in ends.
pub fn browse(url: &str) -> bool {
    let known = ["https://", "http://", "claude://claude.ai/"];
    if !known.iter().any(|k| url.starts_with(k)) {
        return false;
    }
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let system = Path::new(&root).join("System32");
    let mut command = Command::new(system.join("rundll32.exe"));
    // It reads the rest of its line as the address, quotes and all.
    command.raw_arg("url.dll,FileProtocolHandler").raw_arg(url);
    outlive(command.current_dir(system), 0).spawn().is_ok()
}

/// Puts a text on the clipboard. Whether it is there.
pub fn copy(text: &str) -> bool {
    let copied = || -> Result<()> {
        // SAFETY: each window, block and handle is this function's own. The block is as long as what is written to it and
        // is the clipboard's once `SetClipboardData` took it. Without a window to own it, the clipboard takes nothing after
        // it was emptied.
        unsafe {
            let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
            let none = WINDOW_EX_STYLE(0);
            let owner = CreateWindowExW(
                none,
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?;
            let put = || -> Result<()> {
                // Another program may have it for a moment.
                let open = || OpenClipboard(Some(owner));
                (0..10)
                    .find_map(|_| {
                        open()
                            .map_err(|_| std::thread::sleep(Duration::from_millis(20)))
                            .ok()
                    })
                    .map_or_else(open, Ok)?;
                let put = || -> Result<()> {
                    EmptyClipboard()?;
                    let block = GlobalAlloc(GMEM_MOVEABLE, 2 * units.len())?;
                    let given = write(block, &units).and_then(|()| {
                        SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(block.0)))
                    });
                    if given.is_err() {
                        let _ = GlobalFree(Some(block));
                    }
                    given.map(|_| ())
                };
                let done = put();
                let _ = CloseClipboard();
                done
            };
            let done = put();
            let _ = DestroyWindow(owner);
            done
        }
    };
    copied().is_ok()
}

/// # Safety
/// `block` is as long as `units`, and nobody else's.
unsafe fn write(block: HGLOBAL, units: &[u16]) -> Result<()> {
    unsafe {
        let at = GlobalLock(block).cast::<u16>();
        if at.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        at.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(block);
    }
    Ok(())
}

/// The app's windows that are on the screen or in the task bar, the one in front first.
fn windows_of_the_app() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives `EnumWindows`.
        unsafe {
            if is_the_apps(window) {
                (*(list.0 as *mut Vec<HWND>)).push(window);
            }
        }
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: the callback is called before this returns, on this thread.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut list as isize)) };
    list
}

fn is_the_apps(window: HWND) -> bool {
    // SAFETY: the buffers outlive the calls that write to them, and the handle is closed once.
    unsafe {
        let mut class = [0u16; 32];
        let length = GetClassNameW(window, &mut class) as usize;
        if !IsWindowVisible(window).as_bool()
            || String::from_utf16_lossy(&class[..length]) != "Chrome_WidgetWin_1"
        {
            return false;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return false;
        };
        let (mut path, mut length) = ([0u16; 1024], 1024);
        let named = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        let path = String::from_utf16_lossy(&path[..length as usize]).to_ascii_lowercase();
        named.is_ok() && path.contains(r"\google\gemini\") && path.ends_with(r"\gemini.exe")
    }
}

/// COM on this thread, for as long as this is there.
struct Com;

impl Com {
    fn new() -> Result<Com> {
        // Kept for the whole process. A panel that closes and opens again has one thread leave while another comes, and when
        // the last one leaves, UI Automation is taken out of memory with its own threads still in it.
        static STAYS: Once = Once::new();
        // SAFETY: it only counts one more that uses COM, and is never taken back.
        STAYS.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
        // SAFETY: undone once, by `drop`, on the same thread, since this never leaves it; and only when it was done.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe { CoUninitialize() };
    }
}

pub struct App {
    began: Instant,
    window: Option<HWND>,
    page: Page,
    automation: IUIAutomation,
    wanted: IUIAutomationCondition,
    cache: IUIAutomationCacheRequest,
    // After all that is of COM.
    _com: Com,
}

/// What the last look found.
#[derive(Default)]
struct Page {
    edit: Option<IUIAutomationElement>,
    start: Option<IUIAutomationElement>,
    mode: Option<IUIAutomationElement>,
    buttons: Vec<(Vec<i32>, IUIAutomationElement)>,
}

impl App {
    pub fn new() -> Result<App> {
        let com = Com::new()?;
        // SAFETY: COM is there for as long as what is made here.
        unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetTransactionTimeout(ANSWER.as_millis() as u32)?;
            let automation: IUIAutomation = windows::core::Interface::cast(&automation)?;
            let kinds = [
                UIA_EditControlTypeId,
                UIA_ButtonControlTypeId,
                UIA_HyperlinkControlTypeId,
                UIA_DocumentControlTypeId,
            ];
            let mut wanted: Option<IUIAutomationCondition> = None;
            for kind in kinds {
                let one = automation
                    .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))?;
                wanted = Some(match wanted {
                    Some(others) => automation.CreateOrCondition(&others, &one)?,
                    None => one,
                });
            }
            let cache = automation.CreateCacheRequest()?;
            for property in [
                UIA_ControlTypePropertyId,
                UIA_ClassNamePropertyId,
                UIA_NamePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_ValueValuePropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            Ok(App {
                began: Instant::now(),
                window: None,
                page: Page::default(),
                wanted: wanted.unwrap_or(automation.CreateTrueCondition()?),
                automation,
                cache,
                _com: com,
            })
        }
    }

    /// The plan of whoever is signed in, when a window of the app is open. Nothing there is touched.
    pub fn plan(&self) -> Option<String> {
        let windows = windows_of_the_app().into_iter();
        let mut plans = windows.filter_map(|window| self.plan_in(window).ok().flatten());
        plans.next()
    }

    fn plan_in(&self, window: HWND) -> Result<Option<String>> {
        // SAFETY: calls of COM objects this holds.
        unsafe {
            let button = VARIANT::from(UIA_ButtonControlTypeId.0);
            let button = self
                .automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &button)?;
            let root = self.automation.ElementFromHandle(window)?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &button, &self.cache)?;
            for i in 0..all.Length()? {
                let element = all.GetElement(i)?;
                let class = string(&element.CachedClassName()?);
                if class.split(' ').any(|c| c == "account-switcher-trigger") {
                    return Ok(app::plan(&string(&element.CachedName()?)));
                }
            }
        }
        Ok(None)
    }

    /// UI Automation's name for an element.
    fn id(&self, element: &IUIAutomationElement) -> Result<Vec<i32>> {
        // SAFETY: the array is this one's to free, and so is the copy of it.
        unsafe {
            let array: *mut SAFEARRAY = element.GetRuntimeId()?;
            let mut numbers = std::ptr::null_mut();
            let count = self
                .automation
                .IntSafeArrayToNativeArray(array, &mut numbers);
            let id = count.map(|count| {
                if numbers.is_null() {
                    return Vec::new();
                }
                std::slice::from_raw_parts(numbers, count as usize).to_vec()
            });
            CoTaskMemFree(Some(numbers.cast()));
            let _ = SafeArrayDestroy(array);
            id
        }
    }

    fn look_at(&self, window: HWND) -> Result<Option<(Look, Page)>> {
        let mut page = Page::default();
        let mut buttons = Vec::new();
        let (mut at, mut draft): (Option<Place>, Option<String>) = (None, None);
        let mut mode = None;
        // The one of the side bar while that is open; when it is closed there is another with the same address.
        let (mut known, mut other) = (None, None);
        // SAFETY: calls of COM objects this holds.
        unsafe {
            let root = self.automation.ElementFromHandle(window)?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &self.wanted, &self.cache)?;
            for i in 0..all.Length()? {
                let element = all.GetElement(i)?;
                let class = string(&element.CachedClassName()?);
                let value = || -> Result<String> {
                    let value = element.GetCachedPropertyValue(UIA_ValueValuePropertyId)?;
                    // What has no value of its own has another kind here, and reads as nothing.
                    Ok(BSTR::try_from(&value)
                        .map(|v| string(&v))
                        .unwrap_or_default())
                };
                let has = |name: &str| class.split(' ').any(|c| c == name);
                let kind = element.CachedControlType()?;
                if kind == UIA_DocumentControlTypeId {
                    at = at.or(place(&value()?));
                } else if kind == UIA_EditControlTypeId && has("ql-editor") && page.edit.is_none() {
                    // While it is empty its value is the hint that stands there.
                    let empty = has("ql-blank");
                    let mut content = if empty { String::new() } else { value()? };
                    // A draft that reads as nothing is still one.
                    if !empty && content.is_empty() {
                        content.push(' ');
                    }
                    draft = Some(content);
                    page.edit = Some(element);
                } else if kind == UIA_HyperlinkControlTypeId {
                    if has("side-nav-sparkle-button") {
                        known = known.or(Some(element));
                    } else if !has("query-text-link") && place(&value()?) == Some(Place::New) {
                        other = other.or(Some(element));
                    }
                } else if kind == UIA_ButtonControlTypeId {
                    let id = self.id(&element)?;
                    if has("input-area-switch") {
                        mode = Some(string(&element.CachedName()?));
                        page.mode = Some(element.clone());
                    }
                    buttons.push(Button {
                        id: id.clone(),
                        name: string(&element.CachedName()?),
                        enabled: element.CachedIsEnabled()?.as_bool(),
                    });
                    page.buttons.push((id, element));
                }
            }
        }
        page.start = known.or(other);
        Ok(at.map(|place| {
            let start = page.start.is_some();
            let look = Look {
                place,
                draft,
                start,
                mode,
                buttons,
            };
            (look, page)
        }))
    }
}

impl App {
    /// Chooses in the list that `button` opens, and leaves it closed. Whether there was one to choose.
    fn choose_in(&self, window: HWND, button: &IUIAutomationElement, model: &str) -> Result<bool> {
        // SAFETY: calls of COM objects this holds.
        unsafe {
            let list = button.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            )?;
            let radio = VARIANT::from(UIA_RadioButtonControlTypeId.0);
            let radio = self
                .automation
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &radio)?;
            list.Expand()?;
            let began = Instant::now();
            let chosen = || -> Result<bool> {
                let root = self.automation.ElementFromHandle(window)?;
                let all = root.FindAll(TreeScope_Descendants, &radio)?;
                for i in 0..all.Length()? {
                    let one = all.GetElement(i)?;
                    if string(&one.CurrentName()?).contains(model) {
                        return Ok(invoke(&one));
                    }
                }
                Ok(false)
            };
            // A page that is changing just now is looked at again.
            let mut done = chosen().unwrap_or(false);
            while !done && began.elapsed() < LIST {
                std::thread::sleep(PAUSE);
                done = chosen().unwrap_or(false);
            }
            // It closes by itself once one was chosen, but for a moment.
            std::thread::sleep(PAUSE);
            if list.CurrentExpandCollapseState()? != ExpandCollapseState_Collapsed {
                list.Collapse()?;
            }
            Ok(done)
        }
    }
}

fn string(text: &BSTR) -> String {
    String::from_utf16_lossy(text)
}

/// Whether the app was asked to press it. An answer that did not come in time does not say that it was not pressed.
fn invoke(element: &IUIAutomationElement) -> bool {
    // SAFETY: calls of COM objects that are held.
    unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .map(|pattern| pattern.Invoke())
            .is_ok()
    }
}

impl Gemini for App {
    fn surface(&mut self) -> bool {
        let window = self
            .window
            .or_else(|| windows_of_the_app().first().copied());
        if let Some(window) = window {
            // SAFETY: a window that is gone by now is an error, no more.
            unsafe {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindowAsync(window, SW_RESTORE);
                }
                if GetForegroundWindow() != window {
                    let _ = SetForegroundWindow(window);
                }
            }
            return true;
        }
        let Some(exe) = program() else { return false };
        let folder = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        // One that runs already shows its window for this, and it stays when the plug-in ends.
        outlive(Command::new(exe).current_dir(folder), 0)
            .spawn()
            .is_ok()
    }

    fn look(&mut self) -> Option<Look> {
        for window in windows_of_the_app() {
            if self.window.is_some_and(|chosen| chosen != window) {
                continue;
            }
            // A page that is changing just now is looked at again.
            if let Ok(Some((look, page))) = self.look_at(window) {
                self.window = Some(window);
                self.page = page;
                return Some(look);
            }
        }
        None
    }

    fn start(&mut self) {
        if let Some(link) = &self.page.start {
            invoke(link);
        }
    }

    fn choose(&mut self, model: &str) {
        if let (Some(window), Some(button)) = (self.window, &self.page.mode) {
            // What came of it is seen by the next look.
            let _ = self.choose_in(window, button, model);
        }
    }

    fn write(&mut self, text: &str) {
        let Some(edit) = &self.page.edit else { return };
        // SAFETY: calls of COM objects that are held.
        unsafe {
            let value = edit.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId);
            let _ = value.and_then(|v| v.SetValue(&BSTR::from(text)));
        }
    }

    fn press(&mut self, button: &Button) -> bool {
        let found = self.page.buttons.iter().find(|(id, _)| *id == button.id);
        found.is_some_and(|(_, element)| invoke(element))
    }

    fn pause(&mut self) -> Duration {
        std::thread::sleep(PAUSE);
        self.began.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_known_by_the_addresses_it_opens() {
        assert!(opens(w!("https")));
        assert!(!opens(w!("nobody-opens-this")));
        println!("the Claude app: {}", installed(Who::Claude));
    }

    /// Reads what the Gemini app shows now, if it is open, and changes nothing.
    #[test]
    fn the_app_that_is_open_is_read() {
        let mut app = App::new().unwrap();
        let began = Instant::now();
        let look = app.look();
        let seen = look.map(|l| (l.place, l.draft.is_some(), l.start, l.buttons.len()));
        println!("{seen:?} in {} ms", began.elapsed().as_millis());
    }

    /// What a batch file starts is in the job as well, and ends with it.
    #[test]
    fn a_day_in_which_the_clocks_change_is_shorter_or_longer() {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let new_york = "Eastern Standard Time".encode_utf16();
        for (to, from) in zone.TimeZoneKeyName.iter_mut().zip(new_york) {
            *to = from;
        }
        let days = |month, day| {
            let now = SYSTEMTIME {
                wYear: 2026,
                wMonth: month,
                wDay: day,
                wHour: 9,
                ..Default::default()
            };
            days_at(now, Some(&zone)).unwrap()
        };
        assert_eq!(days(1, 1), [1_767_157_200, 1_767_243_600]);
        for (month, day, hours) in [(3, 9, 23), (3, 10, 24), (11, 2, 25), (11, 3, 24)] {
            let [yesterday, today] = days(month, day);
            assert_eq!(today - yesterday, hours * 3_600, "{month}-{day}");
        }
        let [yesterday, today] = super::days().unwrap();
        assert!((22..=26).contains(&((today - yesterday) / 3_600)));
    }

    #[test]
    #[ignore = "looks at the open Gemini app"]
    fn the_app_says_the_plan() {
        let began = Instant::now();
        let plan = App::new().unwrap().plan();
        println!("{plan:?} in {} ms", began.elapsed().as_millis());
        assert!(plan.is_some());
    }

    /// Opens the list of models in the Gemini app and chooses the one that is on, so that nothing changes.
    #[test]
    #[ignore = "opens a list in the Gemini app"]
    fn a_model_is_chosen_in_the_app() {
        let mut app = App::new().unwrap();
        let mode = app.look().and_then(|l| l.mode).expect("the app is open");
        let known = ["Helium", "Neon", "Carbon"];
        let on = known.into_iter().find(|m| mode.contains(m)).unwrap();
        let (window, button) = (app.window.unwrap(), app.page.mode.clone().unwrap());
        for (model, there) in [(on, true), ("nobody", false)] {
            let began = Instant::now();
            assert_eq!(app.choose_in(window, &button, model).ok(), Some(there));
            println!("{model} in {} ms", began.elapsed().as_millis());
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(app.look().unwrap().mode.as_ref(), Some(&mode));
        }
    }
}

//! What a screen reader is told, and what other programs find on the clipboard.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Accessibility::*;

use super::*;

const TEXT: u32 = 13;

/// All that is said from when it is made on, as another process hears it.
pub struct Words {
    client: IUIAutomation,
    all: Arc<Mutex<Vec<String>>>,
    process: Child,
    /// Dialogs that were there before, which are somebody else's.
    others: Vec<HWND>,
}

/// In which Windows asks for a program.
fn dialogs() -> Vec<HWND> {
    let mut all = Vec::new();
    // SAFETY: only asks.
    unsafe {
        let class = windows::core::w!("Open With");
        while let Ok(next) = FindWindowExW(None, all.last().copied(), class, None) {
            all.push(next);
        }
        all.retain(|w| IsWindowVisible(*w).as_bool());
    }
    all
}

impl Words {
    pub fn hear() -> Words {
        let mut process = Command::new(WORKER)
            .args(["--hear", &std::process::id().to_string()])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "hears");
        let all = Arc::<Mutex<Vec<String>>>::default();
        let to = all.clone();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                to.lock().unwrap().push(line);
            }
        });
        // SAFETY: this thread has an apartment as long as it runs.
        let client = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap()
        };
        Words {
            client,
            all,
            process,
            others: dialogs(),
        }
    }

    #[track_caller]
    pub fn until(&self, what: &str) {
        let by = Instant::now() + ms(3_000);
        while !self.all.lock().unwrap().iter().any(|s| s.contains(what)) {
            assert!(Instant::now() < by, "{what} in {:?}", self.all);
            nap(10);
        }
    }

    pub fn took(&self) -> Vec<String> {
        std::mem::take(&mut self.all.lock().unwrap())
    }

    /// The name, the type, whether it can be used, and whether by keys, of each that is seen.
    pub fn buttons(&self, window: HWND) -> Vec<(String, UIA_CONTROLTYPE_ID, bool, bool)> {
        let all = children(window, windows::core::w!("Button")).into_iter();
        // SAFETY: only asks.
        unsafe {
            all.filter(|b| IsWindowVisible(*b).as_bool())
                .map(|b| {
                    let is = self.client.ElementFromHandle(b).unwrap();
                    (
                        String::from_utf16_lossy(&is.CurrentName().unwrap()),
                        is.CurrentControlType().unwrap(),
                        is.CurrentIsEnabled().unwrap().as_bool(),
                        is.CurrentIsKeyboardFocusable().unwrap().as_bool(),
                    )
                })
                .collect()
        }
    }

    /// Each line of the content that is one by itself, with where it is on the screen.
    pub fn lines(&self, window: HWND) -> Vec<(String, RECT)> {
        let content = children(window, windows::core::w!("FinalTools.Preview.Content"))[0];
        let mut lines = Vec::new();
        // SAFETY: only asks.
        unsafe {
            let all = self.client.RawViewWalker().unwrap();
            let of = self.client.ElementFromHandle(content).unwrap();
            let mut next = all.GetFirstChildElement(&of);
            while let Ok(line) = next {
                assert_eq!(line.CurrentControlType(), Ok(UIA_TextControlTypeId));
                let at = line.CurrentBoundingRectangle().unwrap();
                let says = String::from_utf16_lossy(&line.CurrentName().unwrap());
                let middle = POINT {
                    x: (at.left + at.right) / 2,
                    y: (at.top + at.bottom) / 2,
                };
                if at.bottom > at.top && IsWindowVisible(window).as_bool() {
                    let there = self.client.ElementFromPoint(middle).unwrap();
                    let there = String::from_utf16_lossy(&there.CurrentName().unwrap());
                    assert_eq!(there, says, "the one there is the one that says so");
                }
                lines.push((says, at));
                next = all.GetNextSiblingElement(&line);
            }
        }
        lines
    }

    /// The one in which Windows asks for a program for files of this kind, which only this test has. Any other one is
    /// somebody else's.
    pub fn dialog(&self, kind: &str) -> Option<HWND> {
        let mut all = dialogs();
        all.retain(|w| !self.others.contains(w) && self.names(*w, kind));
        assert!(all.len() < 2, "there is only one for it");
        all.pop()
    }

    fn names(&self, window: HWND, what: &str) -> bool {
        // SAFETY: only asks. It may be gone at any time, and then it names nothing.
        let named = || unsafe {
            let of = self.client.ElementFromHandle(window)?;
            let all = of.FindAll(TreeScope_Subtree, &self.client.CreateTrueCondition()?)?;
            for n in 0..all.Length()? {
                let name = all.GetElement(n)?.CurrentName()?;
                if String::from_utf16_lossy(&name).contains(what) {
                    return Ok(true);
                }
            }
            windows::core::Result::Ok(false)
        };
        named().unwrap_or(false)
    }

    /// Picks the program of the tests, for this once.
    pub fn pick(&self, dialog: HWND) {
        let text = |b: windows::core::Result<windows::core::BSTR>| {
            b.map(|b| String::from_utf16_lossy(&b)).unwrap_or_default()
        };
        // By its whole name, or that with what Windows adds to one it has not listed before.
        let is_it = |name: &str| {
            let name = name.strip_suffix("，新标记").unwrap_or(name);
            name == "preview-window-test-worker"
        };
        // SAFETY: the dialog is one this test had opened.
        unsafe {
            let of = self.client.ElementFromHandle(dialog).unwrap();
            let every = self.client.CreateTrueCondition().unwrap();
            // Windows shows the dialog before it has listed the programs.
            let by = Instant::now() + ms(8_000);
            let (all, program) = loop {
                let all = of.FindAll(TreeScope_Descendants, &every).unwrap();
                let all: Vec<_> = (0..all.Length().unwrap())
                    .filter_map(|n| all.GetElement(n).ok())
                    .collect();
                let program = all.iter().position(|e| {
                    e.CurrentControlType() == Ok(UIA_ListItemControlTypeId)
                        && is_it(&text(e.CurrentName()))
                });
                if let Some(program) = program {
                    break (all, program);
                }
                if Instant::now() >= by {
                    self.cancel(dialog);
                    let names: Vec<_> = all.iter().map(|e| text(e.CurrentName())).collect();
                    panic!("the program is not in {names:?}");
                }
                nap(100);
            };
            let program: IUIAutomationSelectionItemPattern = all[program]
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .unwrap();
            program.Select().unwrap();
            nap(300);
            let is_once = |e: &&IUIAutomationElement| {
                text(e.CurrentAutomationId()) == "OpenWith_SingleButton"
            };
            let once = all.iter().find(is_once);
            let once: IUIAutomationInvokePattern = once
                .expect("for this once")
                .GetCurrentPatternAs(UIA_InvokePatternId)
                .unwrap();
            once.Invoke().unwrap();
        }
    }

    pub fn cancel(&self, dialog: HWND) {
        // SAFETY: the dialog is one this test had opened.
        let _ = unsafe { PostMessageW(Some(dialog), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Words {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// A window nobody sees, for the clipboard: held by none, it is not kept from others by every Windows.
struct Owner(HWND);

impl Owner {
    fn new() -> Owner {
        let (class, at) = (windows::core::w!("STATIC"), WINDOW_EX_STYLE(0));
        let (none, over) = (WINDOW_STYLE(0), Some(HWND_MESSAGE));
        // SAFETY: it is destroyed again.
        let made =
            unsafe { CreateWindowExW(at, class, None, none, 0, 0, 0, 0, over, None, None, None) };
        Owner(made.unwrap())
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: this thread made it.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Has the clipboard until it is dropped. A window made for that goes after the clipboard is closed.
pub struct Held(Option<Owner>);

impl Held {
    pub fn new() -> Held {
        let owner = Owner::new();
        let mut held = Held::by(Some(owner.0)).expect("another program has the clipboard");
        held.0 = Some(owner);
        held
    }

    /// Whoever writes to it needs a window.
    fn by(window: Option<HWND>) -> Option<Held> {
        for _ in 0..50 {
            // SAFETY: it is closed again.
            if unsafe { OpenClipboard(window) }.is_ok() {
                return Some(Held(None));
            }
            nap(20);
        }
        None
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: this thread opened it.
        let _ = unsafe { CloseClipboard() };
    }
}

/// None if there is something else than plain text on it.
pub fn clipboard() -> Option<String> {
    let _held = Held::new();
    text_on_it()
}

/// While it is open.
fn text_on_it() -> Option<String> {
    // SAFETY: the text ends with a 0, and is Windows' as long as the clipboard is open.
    unsafe {
        // Text as Windows has it by itself, in its four ways: what else there is would be lost.
        let mut format = 0;
        loop {
            format = EnumClipboardFormats(format);
            match format {
                0 => break,
                1 | 7 | 13 | 16 => {}
                _ => return None,
            }
        }
        let memory = HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let locked = GlobalLock(memory);
        if locked.is_null() {
            return None;
        }
        let text = PCWSTR(locked.cast()).to_string().ok();
        let _ = GlobalUnlock(memory);
        text
    }
}

/// What was on the clipboard, which is there again once this is dropped, whatever became of the test: in the place of what the
/// test puts there, and of nothing else.
pub struct Kept {
    pub before: String,
    pub ours: String,
}

impl Drop for Kept {
    fn drop(&mut self) {
        // No panic: there may be one already.
        if let Err(error) = put_on_clipboard(&self.before, &self.ours) {
            println!("  THE CLIPBOARD IS NOT AS IT WAS: {error}");
        }
    }
}

/// If the other text is there.
fn put_on_clipboard(text: &str, in_place_of: &str) -> windows::core::Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the window is this thread's and outlives the clipboard being open. The memory is as long as the text, and
    // Windows' once it has taken it.
    unsafe {
        let (class, at) = (windows::core::w!("STATIC"), WINDOW_EX_STYLE(0));
        let none = WINDOW_STYLE(0);
        let owner = Some(HWND_MESSAGE);
        let window = CreateWindowExW(at, class, None, none, 0, 0, 0, 0, owner, None, None, None)?;
        let put = || {
            // First, for once it is empty there is no way back.
            let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
            let memory = windows::core::Owned::new(memory);
            let to = GlobalLock(*memory).cast::<u16>();
            if to.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
            let _ = GlobalUnlock(*memory);
            let held = Held::by(Some(window)).ok_or(windows::core::Error::from(E_ACCESSDENIED));
            let done = held.and_then(|_held| {
                if text_on_it().as_deref() != Some(in_place_of) {
                    return Ok(false);
                }
                EmptyClipboard()?;
                SetClipboardData(TEXT, Some(HANDLE(memory.0))).map(|_| true)
            });
            if matches!(done, Ok(true)) {
                std::mem::forget(memory);
            }
            done.map(|_| ())
        };
        let done = put();
        let _ = DestroyWindow(window);
        done
    }
}

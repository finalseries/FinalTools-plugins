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

    /// The one in which Windows asks for a program.
    pub fn dialog(&self) -> Option<HWND> {
        // SAFETY: only asks.
        let found = unsafe { FindWindowExW(None, None, windows::core::w!("Open With"), None) };
        // SAFETY: only asks.
        found
            .ok()
            .filter(|w| unsafe { IsWindowVisible(*w) }.as_bool())
    }

    /// Picks the program of the tests, for this once.
    pub fn pick(&self, dialog: HWND) {
        let text = |b: windows::core::Result<windows::core::BSTR>| {
            b.map(|b| String::from_utf16_lossy(&b)).unwrap_or_default()
        };
        // SAFETY: the dialog is one this test had opened.
        unsafe {
            let of = self.client.ElementFromHandle(dialog).unwrap();
            let every = self.client.CreateTrueCondition().unwrap();
            let all = of.FindAll(TreeScope_Descendants, &every).unwrap();
            let all: Vec<_> = (0..all.Length().unwrap())
                .filter_map(|n| all.GetElement(n).ok())
                .collect();
            let program = all.iter().find(|e| {
                e.CurrentControlType() == Ok(UIA_ListItemControlTypeId)
                    && text(e.CurrentName()) == "preview-window-test-worker"
            });
            let program: IUIAutomationSelectionItemPattern = program
                .unwrap()
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .unwrap();
            program.Select().unwrap();
            nap(300);
            let is_it = |e: &&IUIAutomationElement| {
                text(e.CurrentAutomationId()) == "OpenWith_SingleButton"
            };
            let once = all.iter().find(is_it);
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

/// Has the clipboard until it is dropped.
pub struct Held;

impl Held {
    pub fn new() -> Held {
        for _ in 0..50 {
            // SAFETY: it is closed again.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Held;
            }
            nap(20);
        }
        panic!("another program has the clipboard");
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
        let text = PCWSTR(GlobalLock(memory).cast()).to_string().ok();
        let _ = GlobalUnlock(memory);
        text
    }
}

pub fn put_on_clipboard(text: &str) {
    let _held = Held::new();
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as long as the text, and Windows' from then on.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2).unwrap();
        let to = GlobalLock(memory).cast::<u16>();
        std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
        let _ = GlobalUnlock(memory);
        EmptyClipboard().unwrap();
        SetClipboardData(TEXT, Some(HANDLE(memory.0))).unwrap();
    }
}

//! Texts in the windows that ship, as they are on the screen.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use preview_text::{body, LIMIT};
use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Remote, Setup, Windows};
use safe_read::Config;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WORKER: &str = env!("CARGO_BIN_EXE_preview-text-test-worker");

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[track_caller]
fn until(what: &str, done: impl Fn() -> bool) -> Duration {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(8), "{what}");
        nap(3);
    }
    since.elapsed()
}

struct Stage {
    folder: PathBuf,
    remote: Remote,
    thread: Option<JoinHandle<()>>,
    /// Let go of last: there is one screen, and one folder.
    _alone: MutexGuard<'static, ()>,
}

impl Stage {
    fn new() -> Stage {
        static ALONE: Mutex<()> = Mutex::new(());
        // One that failed has cleaned up as well.
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (give, given) = channel();
        let thread = std::thread::spawn(move || {
            let mut config = Config::new(WORKER);
            config.arguments = vec!["--read".into()];
            config.ahead = false;
            let setup = Setup {
                config,
                make: Box::new(body::make),
                opener: WORKER.into(),
                open: "--open",
                said: Box::new(|_| {}),
            };
            let (windows, remote) = Windows::new(setup).unwrap();
            give.send(remote).unwrap();
            windows.run().unwrap();
        });
        let folder = std::env::temp_dir().join(format!("preview-text-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Stage {
            folder,
            remote: given.recv().unwrap(),
            thread: Some(thread),
            _alone: alone,
        }
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.folder.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    /// As when Space is pressed on it, until all of it is there.
    #[track_caller]
    fn show(&self, path: &Path) -> Shown {
        let name = path.file_name().unwrap();
        self.remote.tell(Order::Show {
            subject: Subject {
                what: What::File,
                path: Some(path.into()),
                name: name.into(),
                title: name.to_string_lossy().into_owned(),
                size: None,
                modified: None,
                id: Vec::new(),
            },
            total: 1,
            window: 0,
            spot: None,
            pressed: Some(tick()),
        });
        let name = name.to_string_lossy().into_owned();
        let found = std::cell::Cell::new(None);
        until(&name, || {
            found.set(Shown::find());
            found.get().is_some_and(|shown| {
                let says = shown.says();
                says.starts_with(&name) && says.contains('%') && !says.contains("正在")
            })
        });
        found.get().unwrap()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.remote.end();
        let ended = self.thread.take().unwrap().join();
        let _ = std::fs::remove_dir_all(&self.folder);
        if !std::thread::panicking() {
            ended.unwrap();
        }
    }
}

#[derive(Clone, Copy)]
struct Shown {
    window: HWND,
    content: HWND,
}

fn title(window: HWND) -> String {
    let mut text = [0; 1_024];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

type Dot = [u8; 3];

/// What is seen of a window, red first.
struct Look {
    size: (usize, usize),
    dots: Vec<Dot>,
}

impl Look {
    /// How many dots of such a colour there are in that part of it, in dots of the screen.
    fn count(&self, x: std::ops::Range<usize>, is: impl Fn(Dot) -> bool) -> usize {
        let rows = self.dots.chunks(self.size.0);
        let part = rows.flat_map(|row| &row[x.start..x.end.min(row.len())]);
        part.filter(|dot| is(**dot)).count()
    }
}

/// Far from grey.
fn is_coloured([r, g, b]: Dot) -> bool {
    r.max(g).max(b) - r.min(g).min(b) > 40
}

impl Shown {
    fn find() -> Option<Shown> {
        let mut at = None;
        // SAFETY: only asks, and writes the one number.
        unsafe {
            while let Ok(window) = FindWindowExW(None, at, w!("FinalTools.Preview"), PCWSTR::null())
            {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                if process == std::process::id() {
                    let name = w!("FinalTools.Preview.Content");
                    let content = FindWindowExW(Some(window), None, name, PCWSTR::null()).ok()?;
                    return Some(Shown { window, content });
                }
                at = Some(window);
            }
        }
        None
    }

    fn says(&self) -> String {
        title(self.content)
    }

    #[track_caller]
    fn becomes(&self, words: &str) -> Duration {
        until(&format!("{words} in {}", self.says()), || {
            self.says().contains(words)
        })
    }

    fn button(&self, name: &str) -> HWND {
        let mut at = None;
        // SAFETY: only asks.
        unsafe {
            while let Ok(button) =
                FindWindowExW(Some(self.window), at, w!("Button"), PCWSTR::null())
            {
                if title(button).starts_with(name) {
                    return button;
                }
                at = Some(button);
            }
        }
        panic!("no {name}");
    }

    /// Without the mouse, and without the focus.
    fn press(&self, name: &str) {
        let id = LPARAM(self.button(name).0 as isize);
        let what = WPARAM((BN_CLICKED as usize) << 16);
        // SAFETY: as Windows says that a button was pressed.
        unsafe { SendMessageW(self.window, WM_COMMAND, Some(what), Some(id)) };
        nap(120);
    }

    fn wheel(&self, message: u32, notches: i16, ctrl: bool) {
        let mut at = POINT { x: 200, y: 200 };
        // SAFETY: the window is this process's, and the message says where the mouse is on the screen.
        unsafe {
            let _ = ClientToScreen(self.content, &mut at);
            let turned = usize::from((notches * 120) as u16) << 16 | if ctrl { 8 } else { 0 };
            let at = LPARAM((at.y << 16 | at.x & 0xFFFF) as isize);
            SendMessageW(self.content, message, Some(WPARAM(turned)), Some(at));
        }
        nap(120);
    }

    /// Where one writes what is looked for, if that is there.
    fn field(&self) -> Option<HWND> {
        // SAFETY: only asks.
        let field = unsafe { FindWindowExW(Some(self.window), None, w!("EDIT"), PCWSTR::null()) };
        field
            .ok()
            .filter(|f| unsafe { IsWindowVisible(*f) }.as_bool())
    }

    /// As if that was written where one writes what is looked for, which is opened first.
    #[track_caller]
    fn look_for(&self, what: &str) {
        if self.field().is_none() {
            self.press("搜索");
            until("the field", || self.field().is_some());
        }
        let what: Vec<u16> = what.encode_utf16().chain([0]).collect();
        let (end, what) = (what.len(), LPARAM(what.as_ptr() as isize));
        let field = self.field().unwrap();
        // SAFETY: the text outlives the call. What is written next comes behind it.
        unsafe {
            SendMessageW(field, WM_SETTEXT, None, Some(what));
            SendMessageW(
                field,
                EM_SETSEL,
                Some(WPARAM(end)),
                Some(LPARAM(end as isize)),
            );
        }
    }

    /// The left button goes down at the first of these, in dots of the content, and up at the last.
    fn drag(&self, all: &[(i32, i32)]) {
        let send = |message, (x, y): (i32, i32)| {
            let at = LPARAM((y << 16 | x & 0xFFFF) as isize);
            // SAFETY: the window is this process's.
            unsafe { SendMessageW(self.content, message, Some(WPARAM(1)), Some(at)) };
            nap(60);
        };
        send(WM_LBUTTONDOWN, all[0]);
        for at in all {
            send(WM_MOUSEMOVE, *at);
        }
        send(WM_LBUTTONUP, all[all.len() - 1]);
    }

    /// For the menu that is open, which hears of the keys of this window.
    fn key(&self, key: VIRTUAL_KEY) {
        self.key_in(self.window, key);
    }

    fn key_in(&self, window: HWND, key: VIRTUAL_KEY) {
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(Some(window), WM_KEYDOWN, key, LPARAM(0)) }.unwrap();
        nap(60);
    }

    fn look(&self, of: HWND) -> Look {
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut inside = RECT::default();
            GetClientRect(of, &mut inside).unwrap();
            let (w, h) = (inside.right, inside.bottom);
            let mut dots = vec![[0_u8; 4]; (w * h) as usize];
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, w, h);
            let before = SelectObject(to, picture.into());
            // With what is drawn by other means than of old.
            assert!(PrintWindow(of, to, PRINT_WINDOW_FLAGS(1 | 2)).as_bool());
            SelectObject(to, before);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let into = Some(dots.as_mut_ptr().cast());
            GetDIBits(to, picture, 0, h as u32, into, &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(picture.into());
            let _ = DeleteDC(to);
            ReleaseDC(None, screen);
            Look {
                size: (w as usize, h as usize),
                dots: dots.iter().map(|[b, g, r, _]| [*r, *g, *b]).collect(),
            }
        }
    }

    /// For somebody to look at, in the folder that `PREVIEW_PICTURES` names, if it names one.
    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        let look = self.look(self.window);
        let mut file = format!("P6 {} {} 255\n", look.size.0, look.size.1).into_bytes();
        file.extend(look.dots.iter().flatten());
        std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), file).unwrap();
    }
}

/// Whether one of this process is open: any other is somebody else's.
fn menu() -> bool {
    let mut at = None;
    // SAFETY: only asks, and writes the one number. That is what Windows calls the window of a menu.
    unsafe {
        while let Ok(menu) = FindWindowExW(None, at, w!("#32768"), PCWSTR::null()) {
            let mut process = 0;
            GetWindowThreadProcessId(menu, Some(&mut process));
            if process == std::process::id() && IsWindowVisible(menu).as_bool() {
                return true;
            }
            at = Some(menu);
        }
    }
    false
}

/// Of this process: what it has for itself, in memory or not. The one that reads has ended by then.
fn memory() -> usize {
    let mut how = PROCESS_MEMORY_COUNTERS_EX2::default();
    // SAFETY: the structure says how long it is.
    unsafe {
        let size = size_of_val(&how) as u32;
        GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut how).cast(), size).unwrap();
    }
    how.PrivateUsage
}

const CODE: &str = "// A comment, 註解\nfn main() {\n\tlet name = \"text 文字 👨‍👩‍👧\";\n\tprintln!(\"{name}\", 42);\n}\n";

#[test]
#[ignore = "takes the screen"]
fn a_text_is_seen_as_the_person_wants_it() {
    let stage = Stage::new();
    let long = format!("/* {} */\n", "a long line of many words ".repeat(40));
    // What is no text may only be further down than it is looked for.
    let more = "let a\u{202E} = 1;\u{200B}\n// abc אבג דהו 123\n\x1B[0m\n".repeat(90) + "\0\n";
    let shown = stage.show(&stage.file("a.rs", format!("{CODE}{long}{more}")));
    shown.becomes("第 1 行起，共 277 行");
    nap(200);
    shown.keep("code");
    let look = shown.look(shown.content);
    assert!(look.count(0..look.size.0, is_coloured) > 500);

    // It is larger, and the window is not.
    shown.wheel(WM_MOUSEWHEEL, 2, true);
    shown.becomes("140%");
    assert_eq!(shown.look(shown.content).size, look.size);
    shown.keep("larger");
    shown.wheel(WM_MOUSEWHEEL, 99, true);
    shown.becomes("400%");
    shown.keep("largest");
    shown.wheel(WM_MOUSEWHEEL, -99, true);
    shown.becomes("60%");
    shown.keep("smallest");
    shown.press("原始大小");
    shown.becomes("100%");

    shown.press("自动换行：开");
    shown.press("自动换行：关");
    shown.press("自动换行：开");
    shown.keep("not-wrapped");
    let before = shown.look(shown.content);
    shown.wheel(WM_MOUSEHWHEEL, 5, false);
    shown.keep("aside");
    assert!(shown.look(shown.content).dots != before.dots);
    // Without numbers there is room for more of the text.
    shown.wheel(WM_MOUSEHWHEEL, -9, false);
    assert!(shown.look(shown.content).dots == before.dots);
    let coloured = |shown: &Shown| shown.look(shown.content).count(0..60, is_coloured);
    let before = coloured(&shown);
    shown.press("行号：开");
    assert!(coloured(&shown) > before);
    shown.keep("no-numbers");
    shown.press("行号：关");
    shown.press("自动换行：关");

    let mixed = "שלום abc עולם 123.\nabc שלום\n".to_string()
        + &"مرحبا بالعالم ".repeat(60)
        + "\nend\na\tb\tאב\nabc\tb\tאב\nabc\tb\tab\n";
    let right = stage.show(&stage.file("right.txt", &mixed));
    nap(200);
    right.keep("right");
    right.press("自动换行：开");
    right.keep("right-one-row");
    right.press("自动换行：关");
    let same = stage.show(&stage.file("right.py", &mixed));
    nap(200);
    same.keep("right-code");
    // What it begins with is at the right of all the spaces.
    let far = format!("{}{}", "שלום עולם".repeat(4), " ".repeat(3_000));
    let far = stage.show(&stage.file("far.txt", far));
    far.press("自动换行：开");
    far.press("行号：开");
    let text = |look: &Look| {
        let back = look.dots[look.dots.len() / 2 + 40];
        let differs = |dot: Dot| dot.iter().zip(back).any(|(a, b)| a.abs_diff(b) > 90);
        look.count(20..look.size.0 - 20, differs)
    };
    assert_eq!(text(&far.look(far.content)), 0);
    far.wheel(WM_MOUSEHWHEEL, 250, false);
    far.wheel(WM_MOUSEHWHEEL, 250, false);
    far.keep("far");
    assert!(text(&far.look(far.content)) > 200);
    far.press("自动换行：关");
    far.press("行号：关");
    let patch = "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n same\n";
    let patch = stage.show(&stage.file("a.diff", patch));
    nap(200);
    patch.keep("patch");
}

#[test]
#[ignore = "takes the screen"]
fn another_encoding_is_chosen_with_the_keyboard() {
    let stage = Stage::new();
    let line = b"\xA4\xA4\xA4\xE5\xAA\xBA\xA4\xE5\xA6\x72\r\n";
    let path = stage.file("big5.txt", line.repeat(600));
    let shown = stage.show(&path);
    shown.wheel(WM_MOUSEWHEEL, -50, false);
    shown.press("编码");
    until("the menu", menu);
    // Esc closes that, and not the window.
    shown.key(VK_ESCAPE);
    until("no menu", || !menu());
    assert!(Shown::find().is_some());
    shown.press("编码");
    until("the menu", menu);
    shown.key(VK_DOWN);
    shown.key(VK_RETURN);
    shown.becomes("有部分文字无法用这种编码解读");
    shown.becomes("编码 UTF-8。");
    shown.keep("broken");
    // It is where it was.
    shown.becomes("第 151 行起");

    // What is chosen is for this file and not for the next one.
    let other = stage.show(&stage.file("other.txt", "a\n"));
    other.becomes("编码 UTF-8。");
    let shown = stage.show(&path);
    shown.becomes("（推测）");
    shown.becomes("第 1 行起");
}

/// What a screen reader has of the content.
struct Reader {
    client: IUIAutomation,
    content: IUIAutomationElement,
    text: IUIAutomationTextPattern,
}

impl Reader {
    fn new(shown: &Shown) -> Reader {
        // SAFETY: this thread has an apartment as long as it runs.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let client: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
            let content = client.ElementFromHandle(shown.content).unwrap();
            let text = content.GetCurrentPatternAs(UIA_TextPatternId).unwrap();
            Reader {
                client,
                content,
                text,
            }
        }
    }

    fn picked(&self) -> String {
        // SAFETY: only asks.
        unsafe { says(&self.text.GetSelection().unwrap().GetElement(0).unwrap()) }
    }
}

/// Where the first of it is seen on the screen, and how large that is.
fn place(part: &IUIAutomationTextRange) -> Option<(f64, f64, f64, f64)> {
    // SAFETY: there are as many as it says, and it is let go of.
    unsafe {
        let all = part.GetBoundingRectangles().unwrap();
        let count = (*all).rgsabound[0].cElements as usize;
        let at = std::slice::from_raw_parts((*all).pvData.cast::<f64>(), count);
        let first = at.first_chunk().map(|[x, y, w, h]| (*x, *y, *w, *h));
        SafeArrayDestroy(all).unwrap();
        first
    }
}

fn says(part: &IUIAutomationTextRange) -> String {
    // SAFETY: only asks.
    String::from_utf16_lossy(&unsafe { part.GetText(-1) }.unwrap())
}

#[test]
#[ignore = "takes the screen"]
fn a_text_is_searched_selected_and_read_aloud() {
    let stage = Stage::new();
    let some = "fn some() {\n\tlet name = \"文字\"; // a name\n}\n\n";
    let path = stage.file("a.rs", some.repeat(100));
    let shown = stage.show(&path);
    let reader = Reader::new(&shown);
    // SAFETY: a client asks, and what it asks for is this test's.
    unsafe {
        assert_eq!(
            reader.content.CurrentControlType(),
            Ok(UIA_DocumentControlTypeId)
        );
        let whole = reader.text.DocumentRange().unwrap();
        assert_eq!(says(&whole), some.repeat(100));
        // By lines, and by words.
        let part = whole.Clone().unwrap();
        part.ExpandToEnclosingUnit(TextUnit_Line).unwrap();
        assert_eq!(says(&part), "fn some() {\n");
        assert_eq!(part.Move(TextUnit_Line, 5), Ok(5));
        assert_eq!(says(&part), "\tlet name = \"文字\"; // a name\n");
        part.ExpandToEnclosingUnit(TextUnit_Word).unwrap();
        assert_eq!(part.Move(TextUnit_Word, 2), Ok(2));
        assert_eq!(says(&part), "name ");
        assert_eq!(part.Move(TextUnit_Character, 1), Ok(1));
        assert_eq!(says(&part), "a");
        assert_eq!(part.Move(TextUnit_Line, -99), Ok(-5));
        assert_eq!(part.Move(TextUnit_Line, 9_999), Ok(399));
        assert_eq!(says(&part), "\n");
        let is_read_only = whole.GetAttributeValue(UIA_IsReadOnlyAttributeId).unwrap();
        assert_eq!(bool::try_from(&is_read_only), Ok(true));
        let seen = reader
            .text
            .GetVisibleRanges()
            .unwrap()
            .GetElement(0)
            .unwrap();
        assert!(says(&whole).starts_with(&says(&seen)));
        let places = seen.GetBoundingRectangles().unwrap();
        assert!((*places).rgsabound[0].cElements >= 4 * 10);
        // Each word is where it is, and what is there is that word.
        let name = whole.FindText(&"name".into(), false, true).unwrap();
        let at = place(&name).unwrap();
        let content = reader.content.CurrentBoundingRectangle().unwrap();
        assert!(
            at.0 > f64::from(content.left) + 100.0 && at.2 < 80.0,
            "{at:?}"
        );
        let middle = POINT {
            x: (at.0 + at.2 / 2.0) as i32,
            y: (at.1 + at.3 / 2.0) as i32,
        };
        let there = reader.text.RangeFromPoint(middle).unwrap();
        assert_eq!((says(&there), place(&there)), (String::new(), None));
        there.ExpandToEnclosingUnit(TextUnit_Word).unwrap();
        assert_eq!(says(&there), "name ");

        // What it finds it can have selected, and seen.
        let found = whole.FindText(&"文字".into(), true, false).unwrap();
        found.Select().unwrap();
        until("it is selected", || reader.picked() == "文字");
        shown.becomes("选取了第 398 行的文字");
        whole.ScrollIntoView(true).unwrap();
        shown.becomes("第 1 行起");
        found.ScrollIntoView(true).unwrap();
        shown.becomes("第 37");
        whole.ScrollIntoView(true).unwrap();
        shown.becomes("第 1 行起");
        let line = whole.Clone().unwrap();
        line.ExpandToEnclosingUnit(TextUnit_Line).unwrap();
        line.Move(TextUnit_Line, 199).unwrap();
        line.ScrollIntoView(true).unwrap();
        shown.becomes("第 200 行起");
        line.ScrollIntoView(false).unwrap();
        shown.becomes("第 17");
        whole.ScrollIntoView(true).unwrap();
        shown.becomes("第 1 行起");
        shown.keep("read");

        // It is looked for from what is selected on.
        shown.look_for("NAME");
        shown.becomes("搜索“NAME”：200 / 200");
        shown.press("关闭搜索");
        let first = whole.FindText(&"fn".into(), false, false).unwrap();
        first.Select().unwrap();
        shown.becomes("选取了第 1 行的文字");
        shown.look_for("NAME");
        shown.becomes("搜索“NAME”：1 / 200");
        until("it is selected", || reader.picked() == "name");
        nap(200);
        shown.keep("search");
        shown.press("下一个");
        shown.becomes("：2 / 200");
        shown.press("上一个");
        shown.press("上一个");
        shown.becomes("：200 / 200");
        shown.press("区分大小写：关");
        shown.becomes("找不到");
        shown.keep("search-none");
        shown.press("区分大小写：开");
        shown.look_for("e");
        shown.becomes("搜索“e”：1 / 400");
        shown.keep("search-many");
        shown.press("关闭搜索");
        until("it is closed", || !shown.says().contains("搜索"));
        assert_eq!(reader.picked(), "");

        // With the mouse, over several lines.
        shown.drag(&[(90, 40), (160, 60), (120, 130)]);
        until("it is selected", || reader.picked().contains('\n'));
        shown.keep("selected");
        let picked = reader.picked();
        assert!(some.repeat(3).contains(&picked), "{picked}");
        shown.press("自动换行：开");
        shown.press("自动换行：关");
        assert_eq!(reader.picked(), picked);

        // What it had of another text is nothing any more.
        shown.press("编码");
        until("the menu", menu);
        shown.key(VK_DOWN);
        shown.key(VK_DOWN);
        shown.key(VK_RETURN);
        shown.becomes("UTF-16");
        assert!(whole.GetText(-1).is_err());
        assert!(whole.Compare(&line).is_err());
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        assert!(whole.CompareEndpoints(start, &line, end).is_err());
        assert!(whole.MoveEndpointByRange(start, &line, end).is_err());
        assert_eq!(
            reader
                .client
                .CompareElements(&reader.content, &reader.content),
            Ok(true.into())
        );
    }

    // What goes the other way, in rows and in one.
    let mixed = "שלום abc עולם 123 abc.\nabc שלום abc\n".to_string()
        + &"مرحبا abc بالعالم ".repeat(60)
        + "\nend abc\n";
    let right = stage.show(&stage.file("right.txt", &mixed));
    right.look_for("abc");
    right.becomes("：1 / 65");
    nap(200);
    right.keep("search-right");
    right.press("自动换行：开");
    nap(100);
    right.keep("search-right-one-row");
    right.press("自动换行：关");
    let size = right.look(right.content).size;
    right.drag(&[(size.0 as i32 - 60, 15), (size.0 as i32 / 2, 75)]);
    nap(100);
    right.keep("selected-right");
    let reader = Reader::new(&right);
    assert!(mixed.contains(&reader.picked()) && reader.picked().len() > 40);
}

#[test]
#[ignore = "takes the screen"]
fn keys_search_and_esc_closes_one_thing_at_a_time() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("a.txt", "one two\n".repeat(50) + ".*\n"));
    shown.look_for("two");
    let field = shown.field().unwrap();
    shown.becomes("搜索“two”：1 / 50");
    shown.key_in(field, VK_RETURN);
    shown.becomes("：2 / 50");
    shown.key_in(field, VK_F3);
    shown.becomes("：3 / 50");
    // A space is one more letter, and does not close it.
    shown.key_in(field, VK_SPACE);
    until("it is written", || title(field) == "two ");
    shown.becomes("搜索“two ”：找不到");
    shown.look_for(".*");
    shown.becomes("搜索“.*”：1 / 1");
    // What is too much is not taken, and what comes after the first line neither.
    shown.look_for(&"o".repeat(1_001));
    until("it is cut", || title(field).len() == 1_000);
    shown.look_for("one\r\ntwo");
    shown.becomes("搜索“one”：");
    until("it is one line", || title(field) == "one");

    shown.press("编码");
    until("the menu", menu);
    shown.key(VK_ESCAPE);
    until("no menu", || !menu());
    assert!(shown.field().is_some());
    shown.key_in(field, VK_ESCAPE);
    until("no field", || shown.field().is_none());
    assert!(Shown::find().is_some());
    assert_eq!(title(field), "", "nothing of it is kept");
    // F3 opens it again. Another file has nothing to look for.
    shown.key_in(shown.content, VK_F3);
    until("the field", || shown.field().is_some());
    shown.look_for("one");
    let next = stage.show(&stage.file("b.txt", "one\n"));
    until("no field", || next.field().is_none());
    assert!(!next.says().contains("搜索"));
}

/// The largest there are of each kind: how soon something of them is seen, all of them is, and the end; and how much memory
/// they take.
#[test]
#[ignore = "takes the screen, and a while"]
fn the_largest_are_soon_there_and_take_little() {
    let stage = Stage::new();
    let of = |bit: &[u8]| {
        let mut all = bit.repeat(LIMIT as usize / bit.len() + 1);
        all.truncate(LIMIT as usize);
        all
    };
    let log = "2026-12-26 12:00:00.000 INFO  some words of a log that is long, 以及一些中文\r\n";
    let code = CODE.repeat((1 << 20) / CODE.len());
    let files = [
        ("log.log", of(log.as_bytes())),
        ("ends.txt", of(b"\n")),
        ("one.txt", of(b"one line and no end ")),
        ("right.txt", of("שלום עולם ".as_bytes())),
        ("one-wide.txt", of("中".as_bytes())),
        ("big5.txt", of(b"\xA4\xA4\xA4\xE5\xAA\xBA\r\n")),
        (
            "broken.txt",
            [&b"abc \xFF\n"[..], &of(b"\xA4\xA4\xA4\xE5\xAA\xBA ")].concat(),
        ),
        ("marks.txt", of("a\u{301}\u{302}".as_bytes())),
        ("code.rs", code.into_bytes()),
        ("one-code.js", b"var a = 'b'; ".repeat((1 << 20) / 13)),
    ];
    let files = files.map(|(name, bytes)| {
        let shown = &bytes[..bytes.len().min(LIMIT as usize)];
        let lines = shown.iter().filter(|b| **b == b'\n').count();
        let lines = lines + usize::from(shown.last() != Some(&b'\n'));
        (name, stage.file(name, bytes), lines)
    });
    let small = stage.file("small.txt", "small\n");
    stage.show(&small);
    nap(500);
    let base = memory();
    for (name, path, lines) in files {
        let since = Instant::now();
        let shown = stage.show(&path);
        let first = since.elapsed();
        shown.becomes(&format!("共 {lines} 行。"));
        let all = since.elapsed();
        let mut slowest = Duration::ZERO;
        for n in 0..12 {
            let since = Instant::now();
            // The window answers once it has drawn.
            match n {
                0..6 => shown.wheel(WM_MOUSEWHEEL, -9, false),
                6 => shown.press("自动换行"),
                7 => shown.wheel(WM_MOUSEHWHEEL, 60, false),
                8 => shown.wheel(WM_MOUSEWHEEL, 1, true),
                9 => shown.press("自动换行"),
                _ => shown.wheel(WM_MOUSEWHEEL, -30_000 / 120, false),
            }
            shown.says();
            slowest = slowest.max(since.elapsed() - Duration::from_millis(120));
        }
        // There are hardly any more of anything than of the first of its letters.
        let mut longest = Duration::ZERO;
        for what in ["a", "zz", "\u{301}", "ש"] {
            shown.look_for(what);
            let words = format!("搜索“{what}”：");
            let is_done = || {
                let says = shown.says();
                says.contains(&words) && !says.contains("正在搜索")
            };
            longest = longest.max(until(what, || {
                is_done() && (shown.says().contains(" / ") || shown.says().contains("找不到"))
            }));
        }
        shown.press("上一个");
        shown.press("关闭搜索");
        println!("  is searched in {longest:?}");
        assert!(longest < Duration::from_millis(if cfg!(debug_assertions) { 4_000 } else { 400 }));
        nap(300);
        let took = memory().saturating_sub(base) >> 20;
        println!(
            "{name}: seen after {first:?}, all after {all:?}, answers in {slowest:?}, {took} MB"
        );
        shown.keep(name);
        assert!(first < Duration::from_millis(1_500), "{name}");
        assert!(slowest < Duration::from_millis(1_000), "{name}");
        assert!(took < 300, "{name}: {took} MB");
        shown.press("原始大小");
        stage.show(&small);
        nap(600);
        let left = memory().saturating_sub(base) >> 20;
        println!("  and {left} MB after it");
        // What Windows keeps of the fonts is in it.
        assert!(left < 40, "{name}: {left} MB");
    }
    // Nothing more is left each time.
    let code = stage.folder.join("code.rs");
    let mut left = Vec::new();
    for _ in 0..12 {
        stage.show(&code).becomes("100%");
        nap(250);
        stage.show(&small);
        nap(100);
        left.push(memory() >> 20);
    }
    println!("{left:?}");
    assert!(left[11] <= left[3] + 4, "{left:?}");
}

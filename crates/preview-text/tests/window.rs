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
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;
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

    /// For the menu that is open, which hears of the keys of this window.
    fn key(&self, key: VIRTUAL_KEY) {
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(Some(self.window), WM_KEYDOWN, key, LPARAM(0)) }.unwrap();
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
    let menu = || {
        // SAFETY: only asks. That is what Windows calls the window of a menu.
        unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) }
            .is_ok_and(|menu| unsafe { IsWindowVisible(menu) }.as_bool())
    };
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

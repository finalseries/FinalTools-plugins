//! PDF files in the windows that ship, as they are on the screen.
#![cfg(windows)]

mod common;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::make::*;
use common::{Folder, WORKER};
use preview_pdf::{body, Pdf};
use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Remote, Setup, Windows};
use safe_read::worker::Decoder;
use safe_read::Config;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Both processes together, over what there was before.
const MOST: usize = 300 << 20;
/// A build that is not made to be fast.
const SLOW: u32 = if cfg!(debug_assertions) { 10 } else { 1 };

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[track_caller]
fn until(what: &str, done: impl Fn() -> bool) -> Duration {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(20), "{what}");
        nap(1);
    }
    since.elapsed()
}

struct Stage {
    remote: Remote,
    thread: Option<JoinHandle<()>>,
    /// Let go of after that: the reader has a file in it.
    folder: Folder,
    /// Last: there is one screen.
    _alone: MutexGuard<'static, ()>,
}

impl Stage {
    fn new() -> Stage {
        static ALONE: Mutex<()> = Mutex::new(());
        // One that failed has cleaned up as well.
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!Pdf.formats().is_empty());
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
        Stage {
            remote: given.recv().unwrap(),
            thread: Some(thread),
            folder: Folder::new(),
            _alone: alone,
        }
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        self.folder.file(name, content)
    }

    fn ask(&self, path: &Path) {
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
    }

    /// As when Space is pressed on it, until its first page is there.
    #[track_caller]
    fn show(&self, path: &Path) -> Shown {
        self.ask(path);
        let name = path.file_name().unwrap().to_string_lossy();
        let found = Cell::new(None);
        until(&name, || {
            found.set(Shown::find());
            found.get().is_some_and(|shown| {
                let says = shown.says();
                let is_drawn = says.contains("PDF 文档。第") && says.contains('%');
                says.starts_with(&*name) && (is_drawn || says.contains("需要密码"))
            })
        });
        let shown = found.get().unwrap();
        shown.click();
        shown
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.remote.end();
        let ended = self.thread.take().unwrap().join();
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
    let mut text = [0; 2_048];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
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
        let since = Instant::now();
        while !self.says().contains(words) {
            let says = self.says();
            assert!(since.elapsed() < Duration::from_secs(20), "{words}: {says}");
            nap(1);
        }
        since.elapsed()
    }

    fn button(&self, name: &str) -> Option<HWND> {
        let mut at = None;
        // SAFETY: only asks.
        unsafe {
            while let Ok(button) =
                FindWindowExW(Some(self.window), at, w!("Button"), PCWSTR::null())
            {
                if title(button).starts_with(name) {
                    return Some(button);
                }
                at = Some(button);
            }
        }
        None
    }

    fn press(&self, name: &str) {
        let id = LPARAM(self.button(name).unwrap().0 as isize);
        let what = WPARAM((BN_CLICKED as usize) << 16);
        // SAFETY: as Windows says that a button was pressed.
        unsafe { SendMessageW(self.window, WM_COMMAND, Some(what), Some(id)) };
    }

    fn key(&self, key: VIRTUAL_KEY) {
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(Some(self.content), WM_KEYDOWN, key, LPARAM(0)) }.unwrap();
    }

    /// So that it hears of the keys.
    fn click(&self) {
        let at = Some(LPARAM(50 << 16 | 50));
        // SAFETY: the window is this process's.
        unsafe {
            SendMessageW(self.content, WM_LBUTTONDOWN, Some(WPARAM(1)), at);
            SendMessageW(self.content, WM_LBUTTONUP, None, at);
        }
    }

    fn wheel(&self, notches: i16) {
        let turned = WPARAM(usize::from((notches * 120) as u16) << 16);
        let mut inside = RECT::default();
        // SAFETY: the window is this process's.
        unsafe {
            GetWindowRect(self.content, &mut inside).unwrap();
            let (x, y) = (inside.left + 200, inside.top + 200);
            let at = LPARAM((y << 16 | x & 0xFFFF) as isize);
            SendMessageW(self.content, WM_MOUSEWHEEL, Some(turned), Some(at));
        }
    }

    /// Where the number of a page is written, if that is there.
    fn field(&self) -> Option<HWND> {
        // SAFETY: only asks.
        unsafe {
            let field = FindWindowExW(Some(self.window), None, w!("EDIT"), PCWSTR::null());
            field.ok().filter(|f| IsWindowVisible(*f).as_bool())
        }
    }

    /// Writes that number there, and presses Enter.
    #[track_caller]
    fn go_to(&self, number: &str) {
        self.press("转到页");
        until("the field", || self.field().is_some());
        let field = self.field().unwrap();
        let text: Vec<u16> = number.encode_utf16().chain([0]).collect();
        let text = LPARAM(text.as_ptr() as isize);
        // SAFETY: the text outlives the call, and the window is this process's.
        unsafe {
            SendMessageW(field, WM_SETTEXT, None, Some(text));
            PostMessageW(
                Some(field),
                WM_KEYDOWN,
                WPARAM(VK_RETURN.0.into()),
                LPARAM(0),
            )
            .unwrap();
        }
    }

    /// The page that is seen, by its mark, if one is seen whole. 0 is one that is not there yet.
    fn number(&self) -> u32 {
        let picture = self.picture(self.content);
        let (w, h) = (picture.w as f32, picture.h as f32);
        // SAFETY: only asks.
        let scale =
            unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.window) } as f32 / 96.0;
        let left = (w - 12.0 * scale - h * 0.75) / 2.0;
        let dark = |bit: u32| {
            let x = left + (50 + bit * 30) as f32 * h / 800.0;
            picture.at(x as i32, (770.0 * h / 800.0) as i32)[0] < 128
        };
        (0..16).filter(|bit| dark(*bit)).map(|bit| 1 << bit).sum()
    }

    /// Until that page is seen. How long that took.
    #[track_caller]
    fn seen(&self, number: u32) -> Duration {
        until(&format!("page {number}"), || self.number() == number)
    }

    /// For somebody to look at, in the folder that `PREVIEW_PICTURES` names, if it names one.
    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        nap(150);
        let picture = self.picture(self.window);
        let mut file = format!("P6 {} {} 255\n", picture.w, picture.h).into_bytes();
        file.extend(picture.dots.iter().flat_map(|[b, g, r, _]| [*r, *g, *b]));
        std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), file).unwrap();
    }

    fn picture(&self, window: HWND) -> Picture {
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut inside = RECT::default();
            GetClientRect(window, &mut inside).unwrap();
            let (w, h) = (inside.right, inside.bottom);
            let mut dots = vec![[0_u8; 4]; (w * h) as usize];
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, w, h);
            let before = SelectObject(to, picture.into());
            // With what is drawn by other means than of old.
            assert!(PrintWindow(window, to, PRINT_WINDOW_FLAGS(1 | 2)).as_bool());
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
            Picture { w, h, dots }
        }
    }
}

struct Picture {
    w: i32,
    h: i32,
    dots: Vec<[u8; 4]>,
}

impl Picture {
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        self.dots[(y * self.w + x) as usize]
    }
}

/// What this process has for itself, and those it started, whichever they are.
fn memory() -> usize {
    let (own, others) = memories();
    own + others
}

fn memories() -> (usize, usize) {
    let own = |process: HANDLE| {
        let mut how = PROCESS_MEMORY_COUNTERS_EX2::default();
        // SAFETY: the structure says how long it is.
        unsafe {
            let size = size_of_val(&how) as u32;
            // One that has just ended has none.
            let _ = GetProcessMemoryInfo(process, (&raw mut how).cast(), size);
        }
        how.PrivateUsage
    };
    // SAFETY: only asks; the handle that is opened is closed.
    unsafe {
        let mut others = 0;
        for id in started() {
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
                others += own(process);
                let _ = CloseHandle(process);
            }
        }
        (own(GetCurrentProcess()), others)
    }
}

/// The processes this one started that are there, without the one Windows has for its console.
fn started() -> Vec<u32> {
    let mut all = Vec::new();
    // SAFETY: the structure says how long it is, and the snapshot is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = entry.szExeFile.split(|c| *c == 0).next().unwrap();
            let is_console = String::from_utf16_lossy(name) == "conhost.exe";
            if entry.th32ParentProcessID == std::process::id() && !is_console {
                all.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// The most there is of [`memory`] as long as this lives.
struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<usize>>,
}

impl Watch {
    fn new() -> Watch {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let (mut most, mut each) = (0, (0, 0, 0));
            while !stopped.load(Ordering::Relaxed) {
                let (own, others) = memories();
                if own + others > most {
                    most = own + others;
                    each = (own >> 20, others >> 20, started().len());
                }
                nap(4);
            }
            println!("at most {each:?}");
            most
        });
        let thread = Some(thread);
        Watch { stop, thread }
    }

    fn stop(&mut self) -> Option<std::thread::Result<usize>> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().map(JoinHandle::join)
    }

    fn end(mut self) -> usize {
        self.stop().unwrap().unwrap()
    }
}

/// A test that fails leaves nobody behind who takes time from the next.
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A page that takes longer than there is time.
fn endless(doc: &mut Doc) -> String {
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 600 850]";
    let mut last = doc.stream(form, b"0 0 1 rg 10 10 5 5 re f");
    for _ in 0..9 {
        let used = format!("{form} /Resources <</XObject <</X {last} 0 R>>>>");
        last = doc.stream(&used, &b"/X Do ".repeat(10));
    }
    format!("/XObject <</X {last} 0 R>>")
}

#[test]
#[ignore = "takes the screen"]
fn the_page_that_is_seen_is_the_one_that_is_said() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("twenty.pdf", plain(20)));
    assert!(
        shown.says().contains("第 1 页，共 20 页"),
        "{}",
        shown.says()
    );
    nap(300);
    shown.keep("first");
    shown.press("适应整页");
    shown.seen(1);
    shown.keep("whole");
    for n in 2..=20 {
        shown.key(VK_NEXT);
        shown.becomes(&format!("第 {n} 页，共 20 页"));
        let took = shown.seen(n);
        assert!(took < Duration::from_millis(400) * SLOW, "{n}: {took:?}");
    }
    // Held down, up and down again: what is seen on the way goes the same way, and each is there where it belongs.
    for key in [VK_PRIOR, VK_NEXT] {
        let mut all = Vec::new();
        for _ in 0..19 {
            shown.key(key);
            nap(30);
            all.push(shown.number());
        }
        println!("held down: {all:?}");
        all.retain(|n| *n != 0);
        if key == VK_PRIOR {
            all.reverse();
        }
        assert!(all.is_sorted() && all.iter().all(|n| (1..=20).contains(n)));
        shown.becomes(if key == VK_PRIOR {
            "第 1 页，"
        } else {
            "第 20 页，"
        });
    }
    shown.seen(20);
    shown.key(VK_HOME);
    shown.seen(1);
    shown.key(VK_END);
    shown.seen(20);
    for n in ["7", "20", "1"] {
        shown.go_to(n);
        shown.becomes(&format!("第 {n} 页，"));
        shown.seen(n.parse().unwrap());
        assert!(shown.field().is_none());
    }
    shown.go_to("21");
    nap(300);
    assert!(shown.field().is_some() && shown.number() == 1);
    shown.keep("no such page");
}

#[test]
#[ignore = "takes the screen"]
fn it_is_made_larger_and_smaller_and_takes_little_memory() {
    let stage = Stage::new();
    let small = stage.file("small.pdf", plain(1));
    stage.show(&small);
    nap(500);
    let base = memory();
    let shown = stage.show(&stage.file("twenty.pdf", plain(20)));
    shown.press("原始大小");
    shown.becomes("100%");
    shown.keep("100");
    // What is there after so long is as clear as it gets.
    for button in ["放大", "放大", "适应宽度"] {
        shown.press(button);
        nap(400 * u64::from(SLOW));
        let soon = shown.picture(shown.content);
        nap(800);
        let later = shown.picture(shown.content);
        assert!(soon.dots == later.dots, "{button} takes too long");
    }
    let watch = Watch::new();
    for (button, last) in [("放大", "800%"), ("缩小", "25%"), ("放大", "800%")] {
        for _ in 0..20 {
            shown.press(button);
            nap(40);
        }
        shown.becomes(last);
        nap(600);
        shown.keep(last);
        // It goes on from there.
        (0..10).for_each(|_| shown.wheel(-1));
        nap(300);
    }
    shown.press("适应宽度");
    for (w, h) in [(500, 400), (1_400, 900), (700, 1_000)] {
        let how = SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER;
        // SAFETY: the window is this process's.
        unsafe { SetWindowPos(shown.window, None, 0, 0, w, h, how) }.unwrap();
        nap(300);
        shown.keep(&format!("{w} wide"));
    }
    let most = watch.end().saturating_sub(base);
    println!("both take {} MB at most", most >> 20);
    assert!(most < MOST, "{} MB", most >> 20);
}

#[test]
#[ignore = "takes the screen, and a while"]
fn of_five_thousand_pages_no_more_is_there_than_of_a_few() {
    let stage = Stage::new();
    stage.show(&stage.file("small.pdf", plain(1)));
    nap(500);
    let base = memory();
    let shown = stage.show(&stage.file("many.pdf", plain(5_001)));
    shown.becomes("只显示了一部分：前 5,000 页，共 5,001 页");
    shown.press("适应整页");
    shown.seen(1);
    let mut most = Vec::new();
    for hundred in 1..=10 {
        let watch = Watch::new();
        for _ in 0..100 {
            shown.key(VK_NEXT);
            nap(15);
        }
        let page = hundred * 100 + 1;
        shown.seen(page);
        most.push(watch.end().saturating_sub(base) >> 20);
    }
    println!("a hundred pages after the other take {most:?} MB at most");
    assert!(most.iter().all(|mb| mb << 20 < MOST));
    assert!(most[9] < most[1] + 40, "it does not go up and up");
    shown.key(VK_END);
    println!("the last one after {:?}", shown.seen(5_000));
    shown.becomes("第 5,000 页，共 5,000 页");
}

#[test]
#[ignore = "takes the screen, and a while"]
fn a_page_that_takes_too_long_is_left_out_and_what_was_seen_stays_when_the_file_is_gone() {
    let stage = Stage::new();
    let mut doc = Doc::new();
    let used = endless(&mut doc);
    let all: Vec<_> = (1..=5)
        .map(|n| match n {
            2 => (b"/X Do".to_vec(), "", &used[..]),
            n => (mark(n), "", ""),
        })
        .collect();
    let (_, root) = doc.pages(&all, "");
    let path = stage.file("endless.pdf", doc.save(root));
    let shown = stage.show(&path);
    shown.press("适应整页");
    shown.seen(1);
    shown.key(VK_NEXT);
    shown.becomes("第 2 页，共 5 页");
    // Nobody has to wait for it.
    shown.key(VK_NEXT);
    let took = shown.seen(3);
    println!("the next one after {took:?}");
    assert!(took < Duration::from_secs(4), "{took:?}");
    shown.key(VK_PRIOR);
    nap(1_000);
    shown.keep("on its way");
    let took = shown.becomes("这一页处理超过 8 秒，没有显示");
    println!("given up after {took:?}");
    shown.keep("too long");
    shown.key(VK_NEXT);
    shown.seen(3);
    nap(500);
    std::fs::remove_file(&path).unwrap();
    until("the reader is gone", || started().is_empty());
    assert_eq!(shown.number(), 3);
    shown.keep("gone");
    shown.key(VK_END);
    shown.becomes("第 5 页，共 5 页");
    nap(300);
    shown.keep("gone and not seen");
}

/// Files of all kinds, for somebody to look at: those in the folder that `PREVIEW_FILES` names.
#[test]
#[ignore = "takes the screen"]
fn others_are_there_soon() {
    let Some(folder) = std::env::var_os("PREVIEW_FILES") else {
        return;
    };
    let stage = Stage::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let since = Instant::now();
        let shown = stage.show(&path);
        let took = since.elapsed();
        nap(700);
        println!("{name}: {took:?}, {}", shown.says());
        shown.keep(&name);
        for _ in 0..3 {
            shown.key(VK_NEXT);
        }
        nap(700);
        shown.keep(&format!("{name} later"));
    }
}

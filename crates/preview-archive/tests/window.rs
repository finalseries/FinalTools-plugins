//! Archives in the windows that ship, as they are on the screen.
#![cfg(windows)]

#[path = "common/make.rs"]
mod make;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use make::*;
use preview_archive::{body, Archives, INDEX, ITEMS};
use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Remote, Setup, Windows};
use safe_read::worker::Decoder;
use safe_read::Config;
use windows::core::{w, BSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WORKER: &str = env!("CARGO_BIN_EXE_preview-archive-test-worker");
/// Both processes together, over what there was before.
const MOST: usize = 300 << 20;
/// What Windows takes for a while, or a build that is not made to be fast.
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
        assert!(!Archives.formats().is_empty());
        static FOLDERS: AtomicU32 = AtomicU32::new(0);
        // Its own, for all in it is deleted at the end: there may be one by that name from another time.
        let folder = std::iter::repeat_with(|| FOLDERS.fetch_add(1, Ordering::Relaxed))
            .map(|n| format!("preview-archive-{}-{n}", std::process::id()))
            .map(|name| std::env::temp_dir().join(name))
            .find(|folder| match std::fs::create_dir(folder) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("{}: {e}", folder.display()),
            })
            .unwrap();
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

    /// As when Space is pressed on it, until all of it is there.
    #[track_caller]
    fn show(&self, path: &Path) -> Shown {
        self.ask(path);
        let name = path.file_name().unwrap().to_string_lossy();
        let found = Cell::new(None);
        until(&name, || {
            found.set(Shown::find());
            found.get().is_some_and(|shown| {
                let says = shown.says();
                says.starts_with(&*name) && says.contains("没有实际验证") && !says.contains("正在")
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
        until(&format!("{words} in {}", self.says()), || {
            self.says().contains(words)
        })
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

    /// The left button goes down there and up again, in units of the content.
    fn click(&self, (x, y): (f32, f32), twice: bool) {
        // SAFETY: the window is this process's.
        unsafe {
            let scale = windows::Win32::UI::HiDpi::GetDpiForWindow(self.window) as f32 / 96.0;
            let (x, y) = ((x * scale) as isize, (y * scale) as isize);
            let at = Some(LPARAM(y << 16 | x));
            for down in [WM_LBUTTONDOWN, WM_LBUTTONDBLCLK]
                .into_iter()
                .take(1 + usize::from(twice))
            {
                SendMessageW(self.content, down, Some(WPARAM(1)), at);
                SendMessageW(self.content, WM_LBUTTONUP, None, at);
            }
        }
    }

    fn key(&self, key: VIRTUAL_KEY) {
        self.key_in(self.content, key);
    }

    fn key_in(&self, window: HWND, key: VIRTUAL_KEY) {
        let key = WPARAM(key.0.into());
        // SAFETY: the window is this process's.
        unsafe { PostMessageW(Some(window), WM_KEYDOWN, key, LPARAM(0)) }.unwrap();
    }

    /// How long it takes until something else is said.
    #[track_caller]
    fn key_done(&self, key: VIRTUAL_KEY) -> Duration {
        let before = self.says();
        let since = Instant::now();
        self.key(key);
        while self.says() == before {
            assert!(
                since.elapsed() < Duration::from_secs(20),
                "{key:?} {before}"
            );
            std::hint::spin_loop();
        }
        self.drawn();
        since.elapsed()
    }

    /// Until all there is now is drawn.
    fn drawn(&self) {
        // SAFETY: the window is this process's, and it answers once it has done so.
        let _ = unsafe { UpdateWindow(self.content) };
    }

    /// Opens the menu, and takes the one that many below the first, which is this. How long that took from the last key on.
    #[track_caller]
    fn choose(&self, number: usize, code: &str) -> Duration {
        self.press("编码");
        until("the menu", menu);
        // The menu hears of the keys of the window it is of.
        (0..=number).for_each(|_| self.key_in(self.window, VK_DOWN));
        nap(100);
        let since = Instant::now();
        self.key_in(self.window, VK_RETURN);
        self.becomes(&format!("名称编码 {code}。"));
        self.drawn();
        since.elapsed()
    }

    /// For somebody to look at, in the folder that `PREVIEW_PICTURES` names, if it names one.
    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        nap(150);
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut inside = RECT::default();
            GetClientRect(self.window, &mut inside).unwrap();
            let (w, h) = (inside.right, inside.bottom);
            let mut dots = vec![[0_u8; 4]; (w * h) as usize];
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, w, h);
            let before = SelectObject(to, picture.into());
            // With what is drawn by other means than of old.
            assert!(PrintWindow(self.window, to, PRINT_WINDOW_FLAGS(1 | 2)).as_bool());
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
            let mut file = format!("P6 {w} {h} 255\n").into_bytes();
            file.extend(dots.iter().flat_map(|[b, g, r, _]| [*r, *g, *b]));
            std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), file).unwrap();
        }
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

/// What this process has for itself, and those it started, whichever they are.
fn memory() -> usize {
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
        let mut all = own(GetCurrentProcess());
        for id in started() {
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
                all += own(process);
                let _ = CloseHandle(process);
            }
        }
        all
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
            let mut most = 0;
            while !stopped.load(Ordering::Relaxed) {
                most = most.max(memory());
                nap(4);
            }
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

/// Some of everything that is out of the ordinary.
fn varied() -> Vec<u8> {
    let locked = Zipped {
        flags: 1,
        ..zipped("docs/secret.docx", "needle-7f3a91")
    };
    let bomb = Zipped {
        sizes: Some((10_000, 50 << 20)),
        ..zipped("data/zeros.bin", "x")
    };
    let link = Zipped {
        how: (3, 0o120777 << 16),
        ..zipped("docs/latest", "report.pdf")
    };
    let long = format!("docs/{}.exe", "a very long name ".repeat(20));
    let past = format!("deep/{}.scr", "x".repeat(5_000));
    zip(&[
        zipped("readme.txt", "hello"),
        zipped("docs/", ""),
        zipped("docs/report 2.pdf", vec![0; 3_000]),
        zipped("docs/report 10.pdf", vec![0; 30]),
        locked,
        link,
        zipped(long, "x"),
        bomb,
        zipped("src/main.rs", "fn main() {}"),
        zipped("src/main.rs", "fn main() {}"),
        zipped("photos/2024/a.jpg", vec![0; 2_000]),
        zipped("photos/song.mp3", vec![0; 9_000]),
        zipped("photos/clip.mp4", vec![0; 9_000]),
        zipped("inner.zip", "PK"),
        zipped("a\u{202E}txt.exe", "x"),
        zipped("../../a.txt", "x"),
        zipped("/etc/passwd", "x"),
        zipped("Z:\\a.txt", "x"),
        zipped(past, "x"),
        zipped("", "x"),
    ])
}

#[test]
#[ignore = "takes the screen"]
fn a_list_is_gone_through_with_keys_and_mouse() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("varied.zip", varied()));
    assert!(
        shown.button("编码").is_some(),
        "the turned name is not marked"
    );
    let says = shown.says();
    assert!(
        says.contains("18 个文件 · 6 个文件夹 · 1 个链接 · 有加密的项目"),
        "{says}"
    );
    shown.keep("closed");
    // On the sign of the first row, and then with the keys.
    shown.click((60.0, 95.0), false);
    shown.becomes("已选取：");
    shown.key(VK_HOME);
    shown.becomes("名称异常的项目，分组，第 1 层，已收合");
    shown.key_done(VK_RIGHT);
    shown.becomes("已展开，3 项");
    shown.key_done(VK_RIGHT);
    shown.becomes("../../a.txt，文件，第 2 层，大小 1 字节，压缩后 1 字节，名称异常");
    shown.keep("odd");
    shown.key_done(VK_LEFT);
    shown.key_done(VK_LEFT);
    shown.becomes("已收合");
    for folder in ["data", "deep", "docs"] {
        shown.key_done(VK_DOWN);
        shown.becomes(&format!("已选取：{folder}，文件夹，第 1 层，已收合"));
        shown.key_done(VK_RIGHT);
        shown.key_done(VK_DOWN);
        shown.keep(folder);
        while !shown.says().contains("已展开") {
            shown.key_done(VK_LEFT);
        }
        let inside = if folder == "docs" { 5 } else { 1 };
        (0..inside).for_each(|_| _ = shown.key_done(VK_DOWN));
    }
    shown.key_done(VK_DOWN);
    shown.key_done(VK_DOWN);
    shown.becomes("src，文件夹");
    shown.key_done(VK_RIGHT);
    shown.key_done(VK_DOWN);
    shown.becomes("main.rs，文件，第 2 层，大小 12 字节，压缩后 12 字节，重复");
    shown.keep("again");
    shown.key_done(VK_END);
    shown.keep("end");
    // Nothing of it was unpacked, and nobody was started.
    until("the reader is gone", || started().is_empty());
    let files = std::fs::read_dir(&stage.folder).unwrap().count();
    assert_eq!(files, 1);

    let empty = stage.folder.join("empty.zip");
    std::fs::write(&empty, zip(&[])).unwrap();
    stage.ask(&empty);
    shown.becomes("这个压缩文件是空的");
    shown.keep("empty");
}

/// Something that listens hears of what is said, and finds each row.
#[test]
#[ignore = "takes the screen"]
fn a_screen_reader_finds_the_rows() {
    let stage = Stage::new();
    let shown = stage.show(&stage.file("varied.zip", varied()));
    // SAFETY: only asks, of a window of this process's from another thread than its own.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let client: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let rows = || {
            let content = client.ElementFromHandle(shown.content).unwrap();
            let all = client.CreateTrueCondition().unwrap();
            let all = content.FindAll(TreeScope_Children, &all).unwrap();
            let name = |n| all.GetElement(n).unwrap().CurrentName().unwrap();
            let names = (0..all.Length().unwrap()).map(name);
            names
                .map(|name: BSTR| String::from_utf16_lossy(&name))
                .collect::<Vec<_>>()
        };
        let all = rows();
        assert!(all.len() > 8, "{all:?}");
        assert!(all[0].starts_with("ZIP · "), "{all:?}");
        assert!(all
            .iter()
            .any(|row| row.starts_with("docs，文件夹，第 1 层，已收合")));
        shown.click((200.0, 95.0), true);
        until("it opens", || rows().iter().any(|r| r.contains("已展开")));
        assert_eq!(rows().iter().filter(|r| r.ends_with("已选取")).count(), 1);
    }
}

/// While a list is read the keys go on, nothing moves by itself, and another file is there at once.
#[test]
#[ignore = "takes the screen"]
fn what_is_read_for_long_can_be_used_and_left() {
    const PIECE: usize = 16 << 20;
    const PIECES: usize = 7;
    let stage = Stage::new();
    let small = stage.file("small.zip", zip(&[zipped("a/b.txt", "x")]));
    // Ten times five thousand files, and after each what takes a while to be gone over.
    let mut seed = 1_u32;
    let noise = (0..PIECE).map(|_| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        // Hardly ever the same for long, which is slow to unpack.
        u8::from(seed >> 16 & 7 == 0)
    });
    let piece = gz(&noise.collect::<Vec<_>>(), None, 0);
    let mut all = Vec::new();
    for part in 0..10 {
        let one = |n: usize| tarred(format!("{:02}/{:05}.txt", n % 9, n), b'0', "");
        // Later ones come before those that are there.
        let from = (9 - part) * 5_000;
        let mut some: Vec<u8> = (from..from + 5_000).flat_map(one).collect();
        some.extend(header(
            b"large",
            b'0',
            &binary((PIECE * PIECES) as i64),
            b"",
        ));
        all.extend(gz(&some, None, 0));
        (0..PIECES).for_each(|_| all.extend(&piece));
    }
    all.extend(gz(&tar(&[]), None, 0));
    let slow = stage.file("slow.tar.gz", all);
    stage.show(&small);
    stage.ask(&slow);
    let shown = Shown::find().unwrap();
    until("some of it", || {
        let says = shown.says();
        says.contains("slow") && says.contains("正在读取")
    });
    nap(100);
    shown.click((200.0, 95.0), false);
    shown.becomes("已选取：");
    shown.key(VK_HOME);
    shown.key_done(VK_RIGHT);
    let mut slowest = Duration::ZERO;
    for _ in 0..40 {
        slowest = slowest.max(shown.key_done(VK_DOWN));
    }
    shown.keep("reading");
    let selected = |says: String| says.split("已选取：").nth(1).unwrap().to_string();
    let before = shown.says();
    assert!(before.contains("正在读取"), "{before}");
    let since = Instant::now();
    until("all of it", || !shown.says().contains("正在读取"));
    println!(
        "read on for {:?}, a key at most {slowest:?}",
        since.elapsed()
    );
    assert_eq!(selected(shown.says()), selected(before));
    shown.becomes("50,010 个文件 · 9 个文件夹");
    assert!(slowest < Duration::from_millis(100) * SLOW);

    // Again, and away from it in the middle.
    stage.show(&small);
    stage.ask(&slow);
    until("some of it", || {
        let says = shown.says();
        says.contains("slow") && says.contains("正在读取")
    });
    nap(300);
    let since = Instant::now();
    stage.show(&small);
    let next = since.elapsed();
    let gone = until("the reader is gone", || started().is_empty());
    println!("the next one after {next:?}, the reader is gone {gone:?} later");
    assert!(next < Duration::from_millis(200) * SLOW);
}

/// Names of so many bytes each, all of them other letters, in the encoding this Windows is not in.
fn wide(count: usize, long: usize, folders: usize) -> Vec<Zipped> {
    let one = |n: usize| {
        let mut name = format!("{:02}/", n % folders).into_bytes();
        // From the letters there are most of.
        let letters = (0..).map(|at| 0xA440_u32 + ((n * 7 + at * 13) % 40) as u32);
        for letter in letters {
            if name.len() + 10 >= long {
                break;
            }
            name.extend(&letter.to_be_bytes()[2..]);
        }
        name.extend(format!("{n:06}.txt").bytes());
        zipped(name, "")
    };
    (0..count).map(one).collect()
}

/// The largest there are: how much memory both processes take, and how soon each key is answered.
#[test]
#[ignore = "takes the screen, and a while"]
fn the_largest_are_soon_there_and_take_little() {
    let stage = Stage::new();
    let small = stage.file("small.zip", zip(&[zipped("a/b.txt", "x")]));
    let count = ITEMS as usize;
    let long = INDEX as usize / count - 46 - 2;
    let deep = |n: usize| zipped(format!("{}{n:06}", format!("{}/", n % 7).repeat(63)), "");
    let one = |n: usize| tarred(format!("{:02}/{n:06}.txt", n % 20), b'0', "");
    let files = [
        (
            "many.tar.gz",
            gz(&tar(&(0..50_000).map(one).collect::<Vec<_>>()), None, 0),
        ),
        ("wide.zip", zip(&wide(count, 40, 1))),
        ("long.zip", zip(&wide(count, long, 1))),
        ("deep.zip", zip(&(0..count).map(deep).collect::<Vec<_>>())),
        ("large.7z", {
            let name =
                |n: usize| seven(&format!("{:02}/{n:06}{}", n % 3, "x".repeat(280)), Some(1));
            let index = seven_index(&(0..count).map(name).collect::<Vec<_>>());
            assert!(index.len() < INDEX as usize);
            let (how, packed) = lzma(&index, 1 << 26);
            packed_index(&how, &packed, index.len() as u64, crc32fast::hash(&index))
        }),
    ];
    let files = files.map(|(name, bytes)| (name, stage.file(name, bytes)));
    stage.show(&small);
    nap(500);
    until("the reader is gone", || started().is_empty());
    let base = memory();
    for (name, path) in &files {
        let watch = Watch::new();
        let since = Instant::now();
        let shown = stage.show(path);
        let all = since.elapsed();
        // The focus goes there, once there is something to press.
        nap(100);
        shown.click((200.0, 95.0), false);
        shown.becomes("已选取");
        shown.key(VK_HOME);
        nap(100);
        // Down to the first file there is.
        let mut opens = Duration::ZERO;
        while !shown.says().contains("，文件，") {
            opens = opens.max(shown.key_done(VK_RIGHT));
        }
        let mut keys: Vec<_> = (0..60).map(|_| shown.key_done(VK_DOWN)).collect();
        keys.extend((0..20).map(|_| shown.key_done(VK_NEXT)));
        keys.push(shown.key_done(VK_END));
        keys.extend((0..20).map(|_| shown.key_done(VK_PRIOR)));
        keys.sort();
        let (middle, slowest) = (keys[keys.len() / 2], keys[keys.len() - 1]);
        println!("{name}: all after {all:?}, opens in {opens:?}, a key in {middle:?}, at most {slowest:?}");
        assert!(opens < Duration::from_millis(500) * SLOW, "{name}");
        assert!(slowest < Duration::from_millis(100) * SLOW, "{name}");
        let mut switch = Duration::ZERO;
        if shown.button("编码").is_some() {
            shown.keep(name);
            for (number, code) in [(2, "GB18030"), (6, "IBM 437"), (1, "Big5")] {
                switch = switch.max(shown.choose(number, code));
            }
            println!("  another encoding in {switch:?}");
            assert!(switch < Duration::from_millis(400) * SLOW, "{name}");
        }
        nap(200);
        let most = watch.end().saturating_sub(base);
        println!("  both take {} MB at most", most >> 20);
        assert!(most < MOST, "{name}: {} MB", most >> 20);
        let since = Instant::now();
        stage.show(&small);
        let next = since.elapsed();
        nap(500);
        until("the reader is gone", || started().is_empty());
        let left = memory().saturating_sub(base) >> 20;
        println!("  the next one after {next:?}, and {left} MB are left");
        assert!(left < 40, "{name}: {left} MB");
    }
}

//! Pictures in the windows that ship, as they are on the screen.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::make::{self, seen, Dots, Png, BLUE, GREEN, RED, YELLOW};
use common::{Folder, WORKER};
use preview_image::body::{make, BACK};
use preview_image::copy::Copier;
use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Remote, Setup, Windows};
use safe_read::Config;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Stage {
    folder: Folder,
    remote: Remote,
    thread: Option<JoinHandle<()>>,
    /// One at a time: the windows of another would be found too. It goes last.
    _alone: MutexGuard<'static, ()>,
}

/// Has the thread that looks at the memory end, also when the test does not hold.
struct Done<'a>(&'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[track_caller]
fn until(what: &str, done: impl Fn() -> bool) {
    let by = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < by, "{what}");
        nap(5);
    }
}

impl Stage {
    fn new() -> Stage {
        static ONE: Mutex<()> = Mutex::new(());
        let alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (give, given) = channel();
        let thread = std::thread::spawn(move || {
            let mut config = Config::new(WORKER);
            config.arguments = vec!["--read".into()];
            config.ahead = false;
            let picture = make(Copier::new(WORKER.into(), "--copy"));
            let setup = Setup {
                config,
                make: Box::new(move |content, _| picture(content)),
                opener: WORKER.into(),
                open: "--open",
                said: Box::new(|_| {}),
            };
            let (windows, remote) = Windows::new(setup).unwrap();
            give.send(remote).unwrap();
            windows.run().unwrap();
        });
        Stage {
            folder: Folder::new(),
            remote: given.recv().unwrap(),
            thread: Some(thread),
            _alone: alone,
        }
    }

    /// As when Space is pressed on it.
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
        until("the picture", || {
            found.set(Shown::find());
            found.get().is_some_and(|s| {
                let says = s.says();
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

/// What is seen of the content, blue first.
struct Look {
    size: (u32, u32),
    dots: Vec<[u8; 4]>,
}

impl Look {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.dots[(y * self.size.0 + x) as usize]
    }

    /// Where the picture is, if its edges are not of the colour around it.
    fn middle(&self) -> [u8; 4] {
        self.at(self.size.0 / 2, self.size.1 / 2)
    }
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
    fn becomes(&self, words: &str) {
        until(&format!("{words} in {}", self.says()), || {
            self.says().contains(words)
        });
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
    }

    /// As Windows says that the mouse did this, there on the content.
    fn mouse(&self, message: u32, w: usize, x: u32, y: u32) {
        let at = LPARAM((y << 16 | x) as isize);
        // SAFETY: as above.
        unsafe { SendMessageW(self.content, message, Some(WPARAM(w)), Some(at)) };
    }

    fn wheel(&self, notches: i16, x: u32, y: u32) {
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: as above.
        let _ = unsafe { ClientToScreen(self.content, &mut at) };
        let turned = usize::from((notches * 120) as u16) << 16;
        self.mouse(
            WM_MOUSEWHEEL,
            turned,
            at.x as u16 as u32,
            at.y as u16 as u32,
        );
    }

    fn resize(&self, w: i32, h: i32) {
        let how = SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER;
        // SAFETY: the window is this process's.
        unsafe { SetWindowPos(self.window, None, 0, 0, w, h, how) }.unwrap();
    }

    fn look(&self) -> Look {
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut inside = RECT::default();
            GetClientRect(self.content, &mut inside).unwrap();
            let (w, h) = (inside.right, inside.bottom);
            let mut dots = vec![[0; 4]; (w * h) as usize];
            let screen = GetDC(None);
            let to = CreateCompatibleDC(Some(screen));
            let picture = CreateCompatibleBitmap(screen, w, h);
            let before = SelectObject(to, picture.into());
            // With what is drawn by other means than of old.
            assert!(PrintWindow(self.content, to, PRINT_WINDOW_FLAGS(1 | 2)).as_bool());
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
            dots.iter_mut().for_each(|d| d[3] = 255);
            Look {
                size: (w as u32, h as u32),
                dots,
            }
        }
    }

    /// For somebody to look at, in the folder that `PREVIEW_PICTURES` names, if it names one.
    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        let whole = Shown {
            window: self.window,
            content: self.window,
        };
        let look = whole.look();
        let dots = Dots::new(look.size, |x, y| seen(look.at(x, y)));
        let png = make::png(&dots, Png::default());
        std::fs::write(Path::new(&folder).join(format!("{name}.png")), png).unwrap();
    }
}

/// Each dot says where it is.
fn numbered(size: (u32, u32)) -> Dots {
    Dots::new(size, |x, y| {
        [x as u8, y as u8, (x >> 8 | (y >> 8) << 4) as u8, 255]
    })
}

fn number([b, g, r, _]: [u8; 4]) -> (u32, u32) {
    let (b, g, r) = (u32::from(b), u32::from(g), u32::from(r));
    (r | (b & 15) << 8, g | (b >> 4) << 8)
}

#[test]
#[ignore = "takes the screen"]
fn at_its_own_size_each_dot_is_what_it_was_and_the_rest_can_be_gone_to() {
    let stage = Stage::new();
    let (w, h) = (3_800, 3_000);
    let png = make::png(&numbered((w, h)), Png::default());
    let shown = stage.show(&stage.folder.file("a.png", png));
    shown.keep("whole");
    assert!(shown
        .says()
        .contains(&format!("图片。宽 {w}、高 {h} 像素。PNG。比例 ")));
    // Around it may be the mark that it has the focus.
    const MARK: u32 = 4;
    let same = |look: &Look| {
        let (x, y) = number(look.at(MARK, MARK));
        let (x, y) = (x - MARK, y - MARK);
        for v in MARK..look.size.1 - MARK {
            for u in MARK..look.size.0 - MARK {
                assert_eq!(number(look.at(u, v)), (x + u, y + v), "at {u}, {v}");
            }
        }
        (x, y)
    };
    shown.press("原始大小");
    shown.becomes("比例 100%");
    nap(100);
    let look = shown.look();
    let (sw, sh) = look.size;
    let (x, y) = same(&look);
    assert!(x.abs_diff((w - sw) / 2) <= 1 && y.abs_diff((h - sh) / 2) <= 1);

    // It is dragged with the mouse, and not over its edge.
    shown.mouse(WM_LBUTTONDOWN, 1, 200, 200);
    shown.mouse(WM_MOUSEMOVE, 1, 150, 170);
    shown.mouse(WM_LBUTTONUP, 0, 150, 170);
    nap(200);
    assert_eq!(same(&shown.look()), (x + 50, y + 30));
    // Let go of, it stays.
    shown.mouse(WM_MOUSEMOVE, 0, 90, 90);
    for (to, corner) in [(20_000, (0, 0)), (-20_000_i32, (w - sw, h - sh))] {
        shown.mouse(WM_LBUTTONDOWN, 1, 200, 200);
        let to = (200 + to).clamp(-32_000, 32_000) as i16 as u16 as u32;
        shown.mouse(WM_MOUSEMOVE, 1, to, to);
        shown.mouse(WM_LBUTTONUP, 0, 200, 200);
        nap(200);
        assert_eq!(same(&shown.look()), corner);
    }

    // What is under the mouse stays there.
    shown.press("原始大小");
    shown.mouse(WM_LBUTTONDOWN, 1, 200, 200);
    shown.mouse(WM_MOUSEMOVE, 1, 900, 700);
    shown.mouse(WM_LBUTTONUP, 0, 900, 700);
    nap(200);
    let before = number(shown.look().at(300, 200));
    shown.wheel(4, 300, 200);
    shown.becomes("比例 244%");
    nap(200);
    let after = number(shown.look().at(300, 200));
    assert!(after.0.abs_diff(before.0) <= 1 && after.1.abs_diff(before.1) <= 1);
    shown.keep("large");
    shown.wheel(-4, 300, 200);
    shown.becomes("比例 100%");
    nap(200);
    assert_eq!(number(shown.look().at(300, 200)), before);

    // The window may be of another size: what is in the middle stays.
    let look = shown.look();
    let middle = number(look.middle());
    shown.resize(900, 700);
    nap(300);
    let is = number(shown.look().middle());
    assert!(is.0.abs_diff(middle.0) <= 1 && is.1.abs_diff(middle.1) <= 1);
    shown.press("适应窗口");
    until("all of it", || !shown.says().contains("比例 100%"));
    nap(200);
    let fits = shown.says();
    shown.resize(700, 500);
    until("it is smaller", || shown.says() != fits);
    // Two clicks, there and back.
    let fits = shown.says();
    let look = shown.look();
    let there = number(look.at(look.size.0 / 2 + 60, look.size.1 / 2 - 40));
    shown.mouse(
        WM_LBUTTONDBLCLK,
        1,
        look.size.0 / 2 + 60,
        look.size.1 / 2 - 40,
    );
    shown.becomes("比例 100%");
    nap(200);
    let is = number(shown.look().middle());
    assert!(
        is.0.abs_diff(there.0) <= 9 && is.1.abs_diff(there.1) <= 9,
        "{is:?} {there:?}"
    );
    shown.mouse(WM_LBUTTONDBLCLK, 1, 100, 100);
    until("all of it", || shown.says() == fits);
}

#[test]
#[ignore = "takes the screen"]
fn a_large_one_is_clear_soon_after_it_stands_still() {
    let stage = Stage::new();
    // Lines one dot wide: what takes only some dots has some of them black.
    let dots = Dots::new((8_000, 6_500), |x, _| {
        if x % 2 == 0 {
            [0, 0, 0, 255]
        } else {
            [255; 4]
        }
    });
    let shown = stage.show(&stage.folder.file("a.png", make::png(&dots, Png::default())));
    let is_clear = |look: &Look| {
        let (w, h) = look.size;
        (0..w * 9 / 10).all(|x| look.at(w / 20 + x, h / 2)[0].abs_diff(127) < 60)
    };
    until("it is clear", || is_clear(&shown.look()));
    for n in 1..=3 {
        let since = Instant::now();
        shown.wheel(1, 300, 200);
        nap(20);
        until("it is clear", || {
            let look = shown.look();
            is_clear(&look) || n == 3
        });
        println!("clear after {:?}", since.elapsed());
        assert!(since.elapsed() < Duration::from_millis(600));
        nap(100);
    }
}

#[test]
#[ignore = "takes the screen"]
fn what_is_behind_is_seen_and_what_there_is_to_say_is_said() {
    let stage = Stage::new();
    let clear = Png {
        clear: true,
        ..Png::default()
    };
    let glass = Dots::new((600, 400), |x, y| match (x / 150, y < 200) {
        (0, _) => [0; 4],
        (1, true) => [0, 0, 0, 255],
        (1, false) => [255; 4],
        (2, _) => [255, 0, 0, 128],
        _ => [20, 160, 60, 255],
    });
    let shown = stage.show(&stage.folder.file("glass.png", make::png(&glass, clear)));
    nap(150);
    shown.keep("glass");
    let look = shown.look();
    let (w, h) = look.size;
    let (left, top) = ((w - 600) / 2, (h - 400) / 2);
    let behind: std::collections::BTreeSet<_> =
        (0..100).map(|n| look.at(left + n, top + 50)[0]).collect();
    assert_eq!(behind.into_iter().collect::<Vec<_>>(), BACK);
    assert_eq!(look.at(left + 200, top + 50), [0, 0, 0, 255]);
    assert_eq!(look.at(left + 200, top + 350), [255; 4]);

    // Small ones are not made larger, and two clicks do nothing to them.
    let small = stage.show(&stage.folder.file(
        "small.png",
        make::png(&Dots::corners((64, 64)), Png::default()),
    ));
    small.becomes("比例 100%");
    nap(100);
    small.keep("small");
    let look = small.look();
    let (left, top) = ((look.size.0 - 64) / 2, (look.size.1 - 64) / 2);
    for (x, y, is) in [(0, 0, RED), (63, 0, GREEN), (0, 63, BLUE), (63, 63, YELLOW)] {
        assert_eq!(look.at(left + x, top + y), seen(is));
    }
    small.mouse(WM_LBUTTONDBLCLK, 1, look.size.0 / 2, look.size.1 / 2);
    nap(200);
    assert!(small.says().contains("比例 100%"));
    small.press("放大");
    small.becomes("比例 125%");
    small.mouse(WM_LBUTTONDBLCLK, 1, look.size.0 / 2, look.size.1 / 2);
    small.becomes("比例 100%");

    let page = Dots::corners((300, 200));
    let pages = stage.show(&stage.folder.file(
        "pages.tif",
        make::tiff(&[page.clone(), page.clone()], Some(6)),
    ));
    pages.becomes("文件里共 2 张图片，这是第 1 张");
    pages.becomes("宽 200、高 300 像素");
    let moves = stage.show(&stage.folder.file("moves.gif", make::gif(&page, 3, false)));
    moves.becomes("没有播放动画，显示的是第一张");
    moves.keep("moves");
    let long = numbered((1_080, 30_000));
    let long = stage.show(
        &stage
            .folder
            .file("long.png", make::png(&long, Png::default())),
    );
    long.becomes("显示的是缩小版");
    long.becomes("宽 1080、高 30000 像素");
    long.press("原始大小");
    long.becomes("比例 100%");
    nap(200);
    long.keep("long");
    long.resize(100, 100);
    nap(200);
    long.keep("least");
}

/// Of this process and those it started, what each has for itself of what is in memory.
fn memory() -> u64 {
    let all = common::processes().into_iter().chain([std::process::id()]);
    let of = |process| {
        // SAFETY: the structure says how long it is, and what is opened is closed.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let mut how = PROCESS_MEMORY_COUNTERS_EX2::default();
            let size = size_of_val(&how) as u32;
            let asked = GetProcessMemoryInfo(process, (&raw mut how).cast(), size);
            let _ = CloseHandle(process);
            asked.ok().map(|()| how.PrivateWorkingSetSize as u64)
        }
    };
    all.filter_map(of).sum()
}

/// The largest there are of each kind, or the files of a folder that `PREVIEW_LOOK` names.
#[test]
#[ignore = "takes the screen, and a while"]
fn no_picture_takes_more_memory_than_there_is_for_it() {
    common::aside(false);
    let stage = Stage::new();
    let mut files = Vec::new();
    if let Some(folder) = std::env::var_os("PREVIEW_LOOK") {
        files.extend(
            std::fs::read_dir(folder)
                .unwrap()
                .map(|e| e.unwrap().path()),
        );
    } else {
        files.push(
            stage
                .folder
                .file("full.png", make::plain_png((8_000, 6_500), 90)),
        );
        files.push(
            stage
                .folder
                .file("less.png", make::plain_png((12_000, 9_000), 90)),
        );
    }
    let small = make::png(&Dots::corners((64, 64)), Png::default());
    let small = stage.folder.file("small.png", small);
    let most = Mutex::new(0);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _done = Done(&done);
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                let now = memory();
                let mut most = most.lock().unwrap();
                *most = now.max(*most);
                drop(most);
                nap(3);
            }
        });
        for path in files {
            stage.show(&small);
            until("the small one", || common::processes().is_empty());
            nap(300);
            let before = memory();
            *most.lock().unwrap() = 0;
            let shown = stage.show(&path);
            until("all of it", || common::processes().is_empty());
            nap(300);
            let showing = std::mem::take(&mut *most.lock().unwrap()).saturating_sub(before);
            shown.press("复制图片");
            nap(100);
            until("it is copied", || common::processes().is_empty());
            nap(100);
            shown.keep("copied");
            let copying = most.lock().unwrap().saturating_sub(before);
            let name = path.file_name().unwrap().to_string_lossy();
            println!(
                "{name}: {} MB, copying {} MB",
                showing / 1_000_000,
                copying / 1_000_000
            );
            let is_known = std::env::var_os("PREVIEW_LOOK").is_some();
            assert!(is_known || showing.max(copying) <= 300_000_000, "{name}");
        }
    });
}

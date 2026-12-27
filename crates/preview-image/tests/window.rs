//! Pictures in the windows that ship, as they are on the screen.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::make::{self, seen, Dots, Png, Step, BLUE, GREEN, RED, YELLOW};
use common::{memory, Folder, WORKER};
use preview_image::body::{make, BACK};
use preview_image::copy::Copier;
use preview_window::body::{Area, Body, Did, Hand, Motion, Own};
use preview_window::desk::{Subject, What};
use preview_window::{tick, Order, Painter, Remote, Setup, Windows};
use safe_read::{Config, Content};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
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
        Stage::with(&Arc::default())
    }

    /// `seen`: when each picture after a first one came.
    fn with(seen: &Arc<Mutex<Vec<Instant>>>) -> Stage {
        let seen = seen.clone();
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
                make: Box::new(move |new| {
                    Box::new(Counted {
                        body: picture(new.content),
                        seen: seen.clone(),
                    })
                }),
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
                says.starts_with(&name) && says.contains('%') && !says.contains("正在读")
            })
        });
        found.get().unwrap()
    }
}

/// The body that ships, and when it had another picture.
struct Counted {
    body: Box<dyn Body>,
    seen: Arc<Mutex<Vec<Instant>>>,
}

impl Body for Counted {
    fn natural(&self) -> Option<(u32, u32)> {
        self.body.natural()
    }

    fn draw(&self, to: &Painter, area: Area) {
        self.body.draw(to, area);
    }

    fn says(&self) -> String {
        self.body.says()
    }

    fn line(&self) -> String {
        self.body.line()
    }

    fn notes(&self) -> Vec<String> {
        self.body.notes()
    }

    fn more(&mut self, content: &Content) {
        self.body.more(content);
    }

    fn moved(&mut self, motion: Motion) -> Did {
        self.body.moved(motion)
    }

    fn hand(&mut self, hand: Hand) -> Did {
        self.body.hand(hand)
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        self.body.typed(key, ctrl)
    }

    fn buttons(&self) -> Vec<Own> {
        self.body.buttons()
    }

    fn press(&mut self, button: usize) -> Did {
        self.body.press(button)
    }

    fn due(&self) -> Option<Instant> {
        self.body.due()
    }

    fn tick(&mut self, now: Instant) -> Did {
        let did = self.body.tick(now);
        if did == Did::Frame {
            self.seen.lock().unwrap().push(Instant::now());
        }
        did
    }

    fn least(&mut self, is: bool) {
        self.body.least(is);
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
    // Once, as it says nothing of how often.
    moves.becomes("动图，播放结束");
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

/// How long this process and those it started had a processor, all in all.
fn worked() -> Duration {
    let all = common::processes().into_iter().chain([std::process::id()]);
    let of = |process| {
        let mut times = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut times;
        // SAFETY: no more is written than those, and what is opened is closed.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let asked = GetProcessTimes(process, made, ended, kernel, user);
            let _ = CloseHandle(process);
            asked.ok()?;
        }
        let time = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        Some(Duration::from_nanos((time(kernel) + time(user)) * 100))
    };
    all.filter_map(of).sum()
}

/// The same of all there are.
fn busy() -> Duration {
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: no more is written than those.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.unwrap();
    let time = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // What is idle is within what the kernel had.
    Duration::from_nanos((time(kernel) + time(user) - time(idle)) * 100)
}

fn film_of(count: u32, time: u16) -> Vec<Step> {
    let size = (640, 360);
    let of = |n: u32| Step {
        at: (0, 0),
        dots: Dots::new(size, |x, y| {
            let is = (x / 40 + y / 40 + n).is_multiple_of(3);
            [if is { 220 } else { 40 }, (y / 24 * 16) as u8, 90, 255]
        }),
        time,
        goes: 0,
        over: false,
    };
    (0..count).map(of).collect()
}

#[test]
#[ignore = "takes the screen"]
fn a_film_does_nothing_while_nobody_sees_it_and_goes_on_where_it_was() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let stage = Stage::with(&seen);
    let count = || seen.lock().unwrap().len();
    let steps = film_of(12, 40);
    let film = make::webp_film((640, 360), &steps, 0);
    let shown = stage.show(&stage.folder.file("film.webp", &film));
    shown.becomes("动图，正在播放");
    until("it goes on", || count() > 20);
    shown.keep("playing");
    // How it is seen does not stop it.
    shown.press("原始大小");
    shown.wheel(1, 100, 100);
    let before = count();
    until("it goes on", || count() > before + 10);

    // What it does by itself in that time. Two that are made ahead may still come.
    let rests = |what: &str| {
        nap(400);
        let (before, had) = (count(), worked());
        nap(3_000);
        let took = worked() - had;
        println!("{what}: {took:?} in 3 s");
        assert_eq!(count(), before, "{what}");
        assert!(took < Duration::from_millis(100), "{what}: {took:?}");
        assert_eq!(common::processes().len(), 1);
    };
    shown.press("暂停");
    shown.becomes("动图，已暂停");
    rests("paused");
    shown.keep("paused");
    // It stays so when its window was away.
    let show = |how| {
        // SAFETY: the window is this process's.
        let _ = unsafe { ShowWindow(shown.window, how) };
    };
    show(SW_SHOWMINNOACTIVE);
    nap(200);
    show(SW_SHOWNOACTIVATE);
    nap(200);
    rests("still paused");
    shown.press("播放");
    let before = count();
    until("it goes on", || count() > before + 10);
    show(SW_SHOWMINNOACTIVE);
    rests("away");
    show(SW_SHOWNOACTIVATE);
    let before = count();
    until("it goes on by itself", || count() > before + 10);

    // At the end it stops, and may be seen again.
    let once = make::webp_film((640, 360), &steps, 1);
    let once = stage.show(&stage.folder.file("once.webp", &once));
    once.becomes("动图，播放结束");
    rests("ended");
    seen.lock().unwrap().clear();
    once.press("播放");
    once.becomes("动图，正在播放");
    once.becomes("动图，播放结束");
    // Those that are late are passed over, so on a computer that is busy it may be fewer.
    assert!((1..=12).contains(&count()), "once: {}", count());

    // Another file, and a window that is closed: nothing is read any more, and at once.
    let shown = stage.show(&stage.folder.file("film.webp", &film));
    shown.becomes("动图，正在播放");
    let small = make::png(&Dots::corners((64, 64)), Png::default());
    stage.show(&stage.folder.file("small.png", small));
    until("the film is gone", || common::processes().is_empty());
    let shown = stage.show(&stage.folder.file("film.webp", &film));
    shown.becomes("动图，正在播放");
    // SAFETY: as when somebody closes it.
    unsafe { SendMessageW(shown.window, WM_CLOSE, None, None) };
    let since = Instant::now();
    until("it is closed", || common::processes().is_empty());
    assert!(since.elapsed() < Duration::from_secs(2));
}

/// One that is read as it goes on, for it is too large to be kept.
#[test]
#[ignore = "takes the screen"]
fn a_large_film_is_let_go_of_when_another_program_wants_it() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let stage = Stage::with(&seen);
    let mut film = make::webp_film((640, 360), &film_of(12, 40), 0);
    // Something that nobody knows, and that is passed over.
    let rest = 70_u32 << 20;
    film.extend(b"none");
    film.extend(rest.to_le_bytes());
    film.resize(film.len() + rest as usize, 0);
    let length = (film.len() - 8) as u32;
    film[4..8].copy_from_slice(&length.to_le_bytes());
    let path = stage.folder.file("film.webp", &film);
    for n in 0..3 {
        std::fs::write(&path, &film).unwrap();
        let shown = stage.show(&path);
        let before = seen.lock().unwrap().len();
        until("it goes on", || {
            seen.lock().unwrap().len() > before + 15 + n * 3
        });
        let since = Instant::now();
        std::fs::remove_file(&path).unwrap();
        let removed = since.elapsed();
        assert!(!path.exists());
        until("that is said", || {
            title(shown.content).contains("已") || !shown.says().contains("正在播放")
        });
        println!(
            "removed in {removed:?}, said after {:?}: {}",
            since.elapsed(),
            shown.says()
        );
        assert!(removed < Duration::from_millis(500));
        assert!(since.elapsed() < Duration::from_secs(2));
        shown.keep("removed");
    }
}

/// The films of the folder that `PREVIEW_FILMS` names, each of which ends by itself.
#[test]
#[ignore = "takes the screen, and as long as they take"]
fn a_film_takes_as_long_as_it_says() {
    let folder = std::env::var_os("PREVIEW_FILMS").expect("a folder in PREVIEW_FILMS");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let stage = Stage::with(&seen);
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    // As the process that shows them has it (`plugins/preview`).
    // SAFETY: this process's own.
    unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) }.unwrap();
    let mut bad = Vec::new();
    for path in files {
        // Asked for in the same way as it is read.
        let (count, plays, time) = make::webp_time(&path);
        seen.lock().unwrap().clear();
        let shown = stage.show(&path);
        let (since, had, all) = (Instant::now(), worked(), busy());
        let by = since + time * 2;
        let mut most = 0;
        while !shown.says().contains("播放结束") && Instant::now() < by {
            // SAFETY: only asks.
            let is = unsafe { IsWindow(Some(shown.window)) };
            assert!(is.as_bool(), "somebody closed the window");
            most = memory().max(most);
            nap(100);
        }
        // From the first picture on, which is there for a while before it is found here.
        let took = since.elapsed();
        let (had, all) = (worked().saturating_sub(had), busy() - all);
        let seen = seen.lock().unwrap();
        let gaps = seen.windows(2).map(|w| w[1] - w[0]);
        let mut gaps: Vec<_> = gaps.collect();
        gaps.sort();
        let error = (took.as_secs_f64() / time.as_secs_f64() - 1.0) * 100.0;
        println!(
            "{}: {took:.2?} of {time:.2?}, {error:+.2}%; {} of {} seen; gaps {:?}, {:?}, {:?}; {} MB; {:.1} processors, {:.1} for others",
            path.file_name().unwrap().to_string_lossy(),
            seen.len() + 1,
            count * plays,
            gaps[gaps.len() / 2],
            gaps[gaps.len() * 99 / 100],
            gaps[gaps.len() - 1],
            most / 1_000_000,
            had.as_secs_f64() / took.as_secs_f64(),
            all.saturating_sub(had).as_secs_f64() / took.as_secs_f64(),
        );
        if error.abs() > 5.0 || most > 300_000_000 {
            bad.push(path);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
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

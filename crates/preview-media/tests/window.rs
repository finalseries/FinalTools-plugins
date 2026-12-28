//! What plays in the windows that ship, as they are on the screen. They take that, so they run only when asked for:
//!
//! ```sh
//! cargo test -p preview-media --test window -- --ignored --test-threads 1 --nocapture
//! ```
//!
//! `PREVIEW_PICTURES` names a folder for what was seen, for somebody to look at.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::*;
use preview_media::body::{is_media, make};
use preview_window::desk::{Likings, Rules, Subject, What};
use preview_window::{tick, Order, Remote, Said, Setup, Windows};
use safe_read::Config;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::WindowsAndMessaging::*;

struct Stage {
    remote: Remote,
    said: Receiver<Said>,
    thread: Option<JoinHandle<()>>,
}

fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

impl Stage {
    /// Nobody hears it: whoever runs this may be listening to something.
    fn new() -> Stage {
        let (give, given) = channel();
        let (tell, said) = channel();
        let thread = std::thread::spawn(move || {
            let worker = env!("CARGO_BIN_EXE_preview-media-test-worker");
            let mut config = Config::new(worker);
            config.ahead = false;
            let setup = Setup {
                config,
                make: Box::new(|new| {
                    assert!(is_media(new.content));
                    make(new)
                }),
                opener: worker.into(),
                open: "--open",
                said: Box::new(move |said| {
                    let _ = tell.send(said);
                }),
            };
            let (windows, remote) = Windows::new(setup).unwrap();
            give.send(remote).unwrap();
            windows.run().unwrap();
        });
        let remote: Remote = given.recv().unwrap();
        let likings = Likings::from([("media.mute".into(), 1)]);
        remote.tell(Order::Rules(Rules {
            likings,
            ..Rules::default()
        }));
        Stage {
            remote,
            said,
            thread: Some(thread),
        }
    }

    /// As when Space is pressed on it.
    fn show(&self, path: &Path, words: &str) -> Shown {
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
        let found = || {
            let all = Shown::all().into_iter();
            all.map(|shown| (shown, title(shown.content)))
                .find(|(_, says)| says.contains(&name) && says.contains(words))
        };
        wait(words, || found().is_some());
        found().unwrap().0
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

fn title(window: HWND) -> String {
    let mut text = [0; 1_024];
    // SAFETY: no more is written than there is room for.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

#[derive(Clone, Copy)]
struct Shown {
    window: HWND,
    content: HWND,
}

fn inside(of: HWND, class: PCWSTR) -> Vec<HWND> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: only asks.
    while let Ok(one) =
        unsafe { FindWindowExW(Some(of), all.last().copied(), class, PCWSTR::null()) }
    {
        all.push(one);
    }
    all
}

impl Shown {
    fn all() -> Vec<Shown> {
        let mut all = Vec::new();
        let mut at = None;
        // SAFETY: only asks, and writes the one number.
        unsafe {
            while let Ok(window) = FindWindowExW(None, at, w!("FinalTools.Preview"), PCWSTR::null())
            {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                if process == std::process::id() {
                    let content = inside(window, w!("FinalTools.Preview.Content"));
                    all.extend(content.first().map(|c| Shown {
                        window,
                        content: *c,
                    }));
                }
                at = Some(window);
            }
        }
        all
    }

    fn button(&self, name: &str) -> Option<HWND> {
        let all = inside(self.window, w!("Button"));
        all.into_iter().find(|b| title(*b).starts_with(name))
    }

    /// Without the mouse, and without the focus.
    fn press(&self, name: &str) {
        let button = self.button(name).expect(name);
        let what = WPARAM((BN_CLICKED as usize) << 16);
        let id = LPARAM(button.0 as isize);
        // SAFETY: as Windows says that a button was pressed.
        unsafe { SendMessageW(self.window, WM_COMMAND, Some(what), Some(id)) };
    }

    /// Drags where it is to that part of its length, as the mouse would.
    fn drag(&self, part: f64) {
        let slider = inside(self.window, w!("FinalTools.Preview.Slide"))[0];
        let mut at = RECT::default();
        // SAFETY: as Windows says what the mouse does.
        unsafe {
            GetClientRect(slider, &mut at).unwrap();
            let to = |part: f64| Some(LPARAM((f64::from(at.right) * part) as isize));
            SendMessageW(slider, WM_LBUTTONDOWN, Some(WPARAM(1)), to(0.5));
            SendMessageW(slider, WM_MOUSEMOVE, Some(WPARAM(1)), to(part));
            SendMessageW(slider, WM_LBUTTONUP, None, to(part));
        }
    }

    fn resize(&self, w: i32, h: i32) {
        let how = SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER;
        // SAFETY: the window is this process's.
        unsafe { SetWindowPos(self.window, None, 0, 0, w, h, how) }.unwrap();
        nap(150);
    }

    fn close(&self) {
        // SAFETY: as Windows says that it is to close.
        unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        wait("it closes", || {
            Shown::all().iter().all(|s| s.window != self.window)
        });
    }
}

/// What is seen, blue first.
struct Look {
    size: (i32, i32),
    dots: Vec<[u8; 4]>,
}

impl Look {
    fn of(window: HWND) -> Look {
        // SAFETY: what is made is let go of, and no more is written than there is room for.
        unsafe {
            let mut at = RECT::default();
            GetClientRect(window, &mut at).unwrap();
            let (w, h) = (at.right, at.bottom);
            let mut dots = vec![[0; 4]; (w * h) as usize];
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
            Look { size: (w, h), dots }
        }
    }

    fn is_black(&self, x: i32, y: i32) -> bool {
        self.dots[(y * self.size.0 + x) as usize][..3] == [0, 0, 0]
    }

    /// The first and the last column or row that is not black, along the middle.
    fn edges(&self) -> [i32; 4] {
        let (w, h) = self.size;
        let across = |x: &i32| (0..h).any(|y| !self.is_black(*x, y));
        let down = |y: &i32| (0..w).any(|x| !self.is_black(x, *y));
        let first = |all: &mut dyn Iterator<Item = i32>| all.next().unwrap_or(-1);
        [
            first(&mut (0..w).filter(across)),
            first(&mut (0..w).rev().filter(across)),
            first(&mut (0..h).filter(down)),
            first(&mut (0..h).rev().filter(down)),
        ]
    }

    /// As a file that anything can show, if a folder for it is named.
    fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        let (w, h) = self.size;
        let mut file = b"BM".to_vec();
        file.extend((54 + self.dots.len() as u32 * 4).to_le_bytes());
        file.extend([0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
        file.extend([w, -h].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([1, 0, 32, 0]);
        file.extend([0; 24]);
        file.extend(self.dots.iter().flatten());
        std::fs::write(Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
    }
}

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: `count` outlives the call.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
    count
}

#[test]
#[ignore = "takes the screen"]
fn a_film_is_seen_whole_in_any_window() {
    let stage = Stage::new();
    // 160 × 90, and as high as wide the other way.
    for (name, words, shape) in [
        ("film.mp4", "宽 160、高 90", 160.0 / 90.0),
        ("turned.mp4", "宽 90、高 160", 90.0 / 160.0),
    ] {
        let shown = stage.show(&sample(name), words);
        shown.press("循环");
        for (w, h) in [(1_000, 500), (500, 700), (360, 260)] {
            shown.resize(w, h);
            let look = Look::of(shown.content);
            Look::of(shown.window).keep(&format!("{name}-{w}"));
            let [left, right, top, bottom] = look.edges();
            let (fw, fh) = (right - left + 1, bottom - top + 1);
            let is = f64::from(fw) / f64::from(fh);
            assert!(
                (is / shape - 1.0).abs() < 0.03,
                "{name}: {fw} × {fh} in {:?}",
                look.size
            );
            // It fills one of the two, and is in the middle of the other.
            let (dx, dy) = (look.size.0 - fw, look.size.1 - fh);
            assert!(dx.min(dy) <= 2, "{name}: {fw} × {fh} in {:?}", look.size);
            assert!((left * 2 - dx).abs() <= 3 && (top * 2 - dy).abs() <= 3);
        }
        assert!(shown.button("暂停").is_some(), "it plays all the while");
    }
}

#[test]
#[ignore = "takes the screen"]
fn a_song_has_a_picture_and_only_one_plays() {
    let stage = Stage::new();
    for name in ["song.mp3", "song.ogg"] {
        let shown = stage.show(&sample(name), "某人");
        nap(200);
        Look::of(shown.window).keep(name);
    }
    let first = stage.show(&sample("film.mp4"), "宽 160");
    first.press("循环");
    first.press("固定");
    wait("it plays", || first.button("暂停").is_some());
    let second = stage.show(&sample("ten.mp4"), "音频");
    assert_ne!(first.window, second.window);
    wait("the first one pauses", || first.button("播放（").is_some());
    assert!(second.button("暂停").is_some());
    second.close();
    nap(300);
    assert!(
        first.button("播放（").is_some(),
        "it does not go on by itself"
    );
    first.press("播放（");
    wait("it does when it is told to", || {
        first.button("暂停").is_some()
    });
    // Nobody is there any more, and later they are.
    let locks = |message, whys: [u32; 2]| {
        for (why, is) in whys.into_iter().zip(["it pauses", "and stays so"]) {
            // SAFETY: to a window of this process, which only takes numbers with these.
            unsafe {
                let hub = FindWindowW(w!("FinalTools.Preview.Hub"), None).unwrap();
                SendMessageW(hub, message, Some(WPARAM(why as usize)), None);
            }
            // It was told before Windows had its answer.
            wait(is, || first.button("播放（").is_some());
            nap(300);
            assert!(first.button("播放（").is_some(), "{is}");
        }
        first.press("播放（");
        wait("it goes on when it is told to", || {
            first.button("暂停").is_some()
        });
    };
    locks(WM_WTSSESSION_CHANGE, [WTS_SESSION_LOCK, WTS_SESSION_UNLOCK]);
    let sleeps = [PBT_APMSUSPEND, PBT_APMRESUMEAUTOMATIC];
    locks(WM_POWERBROADCAST, sleeps);
    let liked: Vec<Said> = stage.said.try_iter().collect();
    assert!(
        liked.contains(&Said::Like("media.loop".into(), 1)),
        "{liked:?}"
    );
}

#[test]
#[ignore = "takes the screen"]
fn all_is_let_go_of_with_the_file() {
    let stage = Stage::new();
    let mut counts = Vec::new();
    for _ in 0..12 {
        // One after another in the same window, and then that is closed.
        stage.show(&sample("film.mp4"), "宽 160");
        nap(150);
        let shown = stage.show(&sample("turned.mp4"), "宽 90");
        nap(150);
        shown.close();
        wait("the process is gone", || children().is_empty());
        counts.push(handles());
    }
    println!("{counts:?}");
    let (first, last) = (counts[4], counts[11]);
    assert!(last <= first + 4, "{counts:?}");
}

/// `PREVIEW_MEDIA_FILE`: 4K, 60 pictures a second. This process stands for the one with the windows.
#[test]
#[ignore = "takes the screen, and a large file that is not here"]
fn both_processes_together_stay_below_300_mb() {
    let path = std::env::var_os("PREVIEW_MEDIA_FILE").expect("PREVIEW_MEDIA_FILE=<file>");
    let own = std::process::id();
    let before = memory(own);
    let stage = Stage::new();
    let shown = stage.show(Path::new(&path), "宽 3840、高 2160");
    let worker = children()[0];
    let (mut most, mut all) = ((0, 0), Vec::new());
    let since = Instant::now();
    for n in 0..1_800_u64 {
        if n >= 200 && n % 40 == 0 {
            shown.drag((n * 7 % 90) as f64 / 100.0);
        }
        if n % 400 == 300 {
            shown.resize(1_000 + (n % 700) as i32, 800);
        }
        nap(10);
        let now = (memory(own).saturating_sub(before), memory(worker));
        if now.0 + now.1 > most.0 + most.1 {
            most = now;
        }
        if n % 60 == 0 {
            all.push((now.0 + now.1) >> 20);
        }
    }
    Look::of(shown.window).keep("uhd");
    println!(
        "most: {} KB here, {} KB there in {:?}; {all:?}",
        most.0 >> 10,
        most.1 >> 10,
        since.elapsed()
    );
    shown.close();
    wait("the process is gone", || children().is_empty());
    nap(500);
    println!(
        "after: {} KB here",
        memory(own).saturating_sub(before) >> 10
    );
    assert!(most.0 + most.1 <= 300 << 20);
}

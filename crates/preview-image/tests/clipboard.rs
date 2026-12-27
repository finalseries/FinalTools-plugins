//! What is on the clipboard once a picture was copied and the process that did it is gone. All of it on a clipboard of the
//! test's own: that of whoever runs it stays as it is.
//! <https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations>
#![cfg(windows)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::make::{self, Dots, Png, BLUE, GREEN, RED, YELLOW};
use common::{see, Folder, WORKER};
use preview_image::copy::{finish, Came, Copier, MOST};
use preview_image::held::Held;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_DIBV5};
use windows::Win32::UI::WindowsAndMessaging::*;

/// One test at a time.
fn aside() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    common::aside(true);
    one
}

/// Open until it goes.
struct Open(Option<HWND>);

impl Open {
    fn new() -> Open {
        Open::of(None)
    }

    /// To put something there: that takes a window whose it is then.
    fn own() -> Open {
        let (class, name) = (w!("Static"), PCWSTR::null());
        let (style, extended) = (WINDOW_STYLE(0), WINDOW_EX_STYLE(0));
        let parent = Some(HWND_MESSAGE);
        // SAFETY: one that nobody sees, which goes with this.
        let window = unsafe {
            CreateWindowExW(
                extended, class, name, style, 0, 0, 0, 0, parent, None, None, None,
            )
        };
        Open::of(Some(window.unwrap()))
    }

    fn of(window: Option<HWND>) -> Open {
        let by = Instant::now() + Duration::from_secs(2);
        // SAFETY: closed below.
        while unsafe { OpenClipboard(window) }.is_err() {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(5));
        }
        Open(window)
    }

    fn formats(&self) -> Vec<u32> {
        let mut all = vec![];
        loop {
            // SAFETY: only asks.
            match unsafe { EnumClipboardFormats(all.last().copied().unwrap_or(0)) } {
                0 => return all,
                next => all.push(next),
            }
        }
    }

    fn get(&self, format: u32) -> Vec<u8> {
        // SAFETY: it is there until the clipboard is closed, and as long as Windows says.
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).unwrap().0);
            let from = GlobalLock(memory).cast::<u8>();
            assert!(!from.is_null());
            let bytes = std::slice::from_raw_parts(from, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            bytes
        }
    }

    fn put(&self, format: u32, bytes: &[u8]) {
        // SAFETY: as long as what is written to it, and Windows' from then on.
        unsafe {
            EmptyClipboard().unwrap();
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            let to = GlobalLock(memory).cast::<u8>();
            to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(format, Some(HANDLE(memory.0))).unwrap();
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it is open, and the window is this thread's.
        unsafe {
            let _ = CloseClipboard();
            if let Some(window) = self.0 {
                let _ = DestroyWindow(window);
            }
        }
    }
}

fn png_format() -> u32 {
    // SAFETY: only asks.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn copy(held: &Held) -> Came {
    let mut copying = Copier::new(WORKER.into(), "--copy").copy(held.clone());
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(came) = copying.came(Instant::now()) {
            return came;
        }
        assert!(Instant::now() < by);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How wide and high a plain one is, and its dots from the upper left corner on: blue, green and red.
fn plain(bytes: &[u8]) -> (u32, u32, Vec<[u8; 3]>) {
    let number = |n: usize| u32::from_le_bytes(*bytes[n * 4..].first_chunk().unwrap());
    let (w, h) = (number(1), number(2));
    assert_eq!((number(0), number(3), number(4)), (40, 1 | 24 << 16, 0));
    let row = (w as usize * 3).next_multiple_of(4);
    let rows = bytes[40..][..row * h as usize].chunks(row).rev();
    let dots = rows.flat_map(|row| row[..w as usize * 3].as_chunks::<3>().0.to_vec());
    (w, h, dots.collect())
}

/// The user's own words: it can be pasted when the process that copied it is gone, with what can be seen through.
#[test]
fn it_is_all_there_when_the_process_that_copied_it_is_gone() {
    let _one = aside();
    let folder = Folder::new();
    let dots = Dots::new((61, 40), |x, y| match (x / 20, y < 20) {
        (0, _) => [0; 4],
        (1, true) => [200, 100, 50, 128],
        (1, false) => [255; 4],
        _ => [x as u8, y as u8, 7, 255],
    });
    // Also turned, and with notes that are nobody else's business.
    for turn in [1, 6] {
        let notes = make::notes(turn);
        let how = Png {
            clear: true,
            notes: Some(&notes),
            ..Png::default()
        };
        let seen = see(folder.file("a.png", make::png(&dots.stored(turn.into()), how)));
        assert_eq!(copy(seen.held()), Came::Whole);

        // Nobody is left who could still have to make it.
        let by = Instant::now() + Duration::from_secs(2);
        while !common::processes().is_empty() {
            assert!(Instant::now() < by, "somebody is there");
            std::thread::sleep(Duration::from_millis(5));
        }
        let open = Open::new();
        // SAFETY: only asks.
        assert!(
            unsafe { GetClipboardOwner() }.is_err(),
            "its window is gone"
        );
        let formats = open.formats();
        // Whoever takes the first that they know has what can be seen through.
        assert_eq!(formats[..2], [png_format(), CF_DIB.0.into()]);
        // And Windows has these for whoever knows no other.
        assert!(formats.contains(&CF_BITMAP.0.into()) && formats.contains(&CF_DIBV5.0.into()));

        let png = open.get(png_format());
        let copied = make::unpng(&png);
        assert_eq!(copied.size, dots.size);
        for (is, was) in copied.dots.iter().zip(&dots.dots) {
            assert!(is == was || is[3] == 0 && was[3] == 0, "{is:?} {was:?}");
        }
        let mut kinds = vec![];
        let mut rest = &png[8..];
        while let Some((length, more)) = rest.split_first_chunk::<4>() {
            let kind = String::from_utf8_lossy(&more[..4]).into_owned();
            rest = more
                .get(u32::from_be_bytes(*length) as usize + 8..)
                .unwrap_or_default();
            if kinds.last() != Some(&kind) {
                kinds.push(kind);
            }
            if kinds.last().is_some_and(|k| k == "IEND") {
                break;
            }
        }
        assert_eq!(kinds, ["IHDR", "sRGB", "IDAT", "IEND"]);

        let (w, h, plain) = plain(&open.get(CF_DIB.0.into()));
        assert_eq!((w, h), dots.size);
        for (is, was) in plain.iter().zip(&dots.dots) {
            let on_white = |c: u8| {
                let sum = u32::from(c) * u32::from(was[3]) + 255 * (255 - u32::from(was[3]));
                ((sum + 127) / 255) as u8
            };
            assert_eq!(*is, [on_white(was[2]), on_white(was[1]), on_white(was[0])]);
        }
        assert!(open.get(CF_DIBV5.0.into()).len() > 40);
    }
}

#[test]
fn what_nothing_is_seen_through_is_there_once_and_the_right_way_up() {
    let _one = aside();
    let folder = Folder::new();
    let dots = Dots::corners((48, 32));
    for turn in 1..=8 {
        let jpeg = make::jpeg(&dots.stored(turn), Some(&make::notes(turn as u16)));
        let seen = see(folder.file("a.jpg", jpeg));
        assert_eq!(copy(seen.held()), Came::Whole);
        let open = Open::new();
        assert!(!open.formats().contains(&png_format()));
        let (w, h, plain) = plain(&open.get(CF_DIB.0.into()));
        assert_eq!((w, h), (48, 32), "{turn}");
        for (x, y, [r, g, b, _]) in [(3, 3, RED), (44, 3, GREEN), (3, 28, BLUE), (44, 28, YELLOW)] {
            let is = plain[y * 48 + x];
            let same = is.iter().zip([b, g, r]).all(|(a, b)| a.abs_diff(b) <= 4);
            assert!(same, "{turn}: {is:?} at {x}, {y}");
        }
    }
}

#[test]
fn a_large_one_is_made_smaller_and_that_is_said() {
    let _one = aside();
    let folder = Folder::new();
    for (size, is) in [
        ((6_000, 4_000), Came::Whole),
        ((4_000, 6_001), Came::Smaller(3_999, 6_000)),
        ((8_000, 6_500), Came::Smaller(5_434, 4_415)),
        // Not more than can be shown, though what is seen has fewer dots.
        ((400, 30_000), Came::Whole),
    ] {
        let seen = see(folder.file("a.png", make::plain_png(size, 90)));
        assert_eq!(copy(seen.held()), is, "{size:?}");
        let (w, h) = match is {
            Came::Smaller(w, h) => (w, h),
            _ => size,
        };
        assert!(u64::from(w) * u64::from(h) <= MOST);
        let open = Open::new();
        let bytes = open.get(CF_DIB.0.into());
        let (pw, ph, plain) = plain(&bytes);
        assert_eq!((pw, ph), (w, h));
        assert!(plain.iter().all(|d| *d == [90; 3]));
    }
}

#[test]
fn if_it_cannot_be_copied_what_was_there_is_there() {
    let _one = aside();
    let folder = Folder::new();
    let words = b"w\0o\0r\0d\0s\0\0\0";
    const TEXT: u32 = 13;
    let same = || Open::new().get(TEXT)[..words.len()] == *words;
    let seen = see(folder.file("a.png", make::png(&Dots::corners((40, 40)), Png::default())));

    // Another program has it open for longer than anybody waits.
    let open = Open::own();
    open.put(TEXT, words);
    assert_eq!(copy(seen.held()), Came::Busy);
    drop(open);
    assert!(same());

    // Whoever sends it ends halfway.
    let mut process = Command::new(WORKER)
        .arg("--copy")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = process.stdin.take().unwrap();
    for n in [40_u32, 40, 0] {
        to.write_all(&n.to_le_bytes()).unwrap();
    }
    to.write_all(&[7; 40 * 4 * 20]).unwrap();
    drop(to);
    assert_eq!(process.wait().unwrap().code(), Some(1));
    assert!(same());

    // No program to do it.
    let mut none = Copier::new("nothing.exe".into(), "--copy").copy(seen.held().clone());
    finish(Duration::from_secs(5));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(none.came(Instant::now()), Some(Came::Failed));
    assert!(same());

    // Who does not wait for it has it all the same, if the process waits a moment.
    drop(Copier::new(WORKER.into(), "--copy").copy(seen.held().clone()));
    finish(Duration::from_secs(5));
    assert_eq!(plain(&Open::new().get(CF_DIB.0.into())).0, 40);
}

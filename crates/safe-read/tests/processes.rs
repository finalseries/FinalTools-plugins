//! A file that breaks what reads it, and one that never ends: neither reaches anybody else.
#![cfg(windows)]

mod common;

use std::ffi::c_void;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};

use common::*;
use safe_read::{Action, Reason, Selected, State};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::IO::{DeviceIoControl, OVERLAPPED};

#[test]
fn a_file_that_breaks_its_worker_is_a_card_and_the_next_one_shows() {
    let folder = Folder::new("breaks");
    let preview = Preview::new();
    let good = folder.file("good.png", png(100, 1));
    for how in ["abort", "panic", "wild", "deep", "exit", "huge", "reserve"] {
        let path = folder.file(&format!("a.{how}"), how);
        let began = Instant::now();
        let view = preview.show(&path);
        let took = began.elapsed();
        if how == "reserve" {
            assert_eq!(content(&view), b"1048576 KB", "reserved, and not used");
        } else {
            assert_eq!(failed(&view), Reason::Unreadable, "{how}");
            assert_eq!(view.action().map(|a| a.0), Some(Action::Reload));
        }
        assert!(took < Duration::from_secs(3), "{how}: {took:?}");
        assert_eq!(content(&preview.show(&good)), png(100, 1), "after {how}");
    }
    let view = preview.show(folder.file("a.leave", "leave"));
    assert_eq!(content(&view), b"some");
    let State::Content(c) = view.state else {
        panic!()
    };
    let partial = c.partial.unwrap();
    assert_eq!((partial.shown, partial.total), (4, Some(9)));
    assert_eq!(partial.why, Some(Reason::Unreadable));
    // It started nothing, and what it printed did no harm.
    assert_eq!(
        content(&preview.show(folder.file("a.start", "start"))),
        b"no"
    );
    let view = preview.show(folder.file("a.babble", "babble"));
    assert_eq!(content(&view), b"");
}

#[test]
fn a_file_that_takes_all_the_memory_is_too_large() {
    let folder = Folder::new("grows");
    let preview = Preview::new();
    let view = preview.show(folder.file("a.grow", "grow"));
    let Reason::TooLarge { size: 4, .. } = failed(&view) else {
        panic!("{:?}", brief(&view))
    };
    assert!(view.notes()[0].contains("256 MB"), "{:?}", view.notes());
}

#[test]
fn a_file_that_never_ends_is_ended_after_ten_seconds() {
    let folder = Folder::new("hangs");
    let (hang, tease) = (Preview::new(), Preview::new());
    let began = Instant::now();
    hang.select(folder.file("a.hang", "hang"));
    tease.select(folder.file("a.tease", "tease"));
    let limit = Duration::from_secs(12);
    let view = hang.until(limit, settled);
    let took = began.elapsed();
    assert_eq!(failed(&view), Reason::Unreadable);
    assert!((9..12).contains(&took.as_secs()), "{took:?}");
    // One that showed something and goes on for ever keeps what is shown.
    let view = tease.until(limit, settled);
    assert_eq!(content(&view), b"some");
    let good = folder.file("good.png", png(100, 1));
    assert_eq!(content(&hang.show(good)), png(100, 1));
}

/// Another program that was told that somebody wants the file, and does not answer: opening it takes until this is dropped,
/// as it does with a disk or a share that does not answer.
struct Stuck {
    _file: fs::File,
}

impl Stuck {
    fn on(path: &std::path::Path) -> Stuck {
        const OVERLAPPED_FLAG: u32 = 0x4000_0000;
        let file = fs::File::options()
            .read(true)
            .share_mode(7)
            .custom_flags(OVERLAPPED_FLAG)
            .open(path)
            .unwrap();
        // Windows writes to both when it is over.
        let state = Box::leak(Box::new(OVERLAPPED::default()));
        let answer = Box::leak(Box::new(REQUEST_OPLOCK_OUTPUT_BUFFER::default()));
        let wanted = REQUEST_OPLOCK_INPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16,
            RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ
                | OPLOCK_LEVEL_CACHE_HANDLE
                | OPLOCK_LEVEL_CACHE_WRITE,
            Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST,
        };
        let asked = unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
                FSCTL_REQUEST_OPLOCK,
                Some(std::ptr::from_ref(&wanted).cast::<c_void>()),
                size_of_val(&wanted) as u32,
                Some(std::ptr::from_mut(answer).cast()),
                size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u32,
                None,
                Some(state),
            )
        };
        assert_eq!(asked.unwrap_err().code().0 as u32 & 0xFFFF, 997);
        Stuck { _file: file }
    }
}

#[test]
fn a_disk_that_does_not_answer_holds_up_nobody() {
    let folder = Folder::new("stuck");
    let preview = Preview::new();
    let path = folder.file("a.png", png(100, 1));
    let good = folder.file("good.png", png(100, 2));
    let stuck = Stuck::on(&path);
    let began = Instant::now();
    let view = preview.show(&path);
    let took = began.elapsed();
    assert_eq!(failed(&view), Reason::TimedOut);
    assert!((7_900..9_500).contains(&took.as_millis()), "{took:?}");
    // Left while it waits: at once, for another file or none.
    preview.again();
    std::thread::sleep(Duration::from_millis(300));
    let began = Instant::now();
    assert_eq!(content(&preview.show(&good)), png(100, 2));
    let took = began.elapsed();
    println!("another file shows after {took:?}");
    assert!(took < Duration::from_millis(500), "{took:?}");
    preview.select(&path);
    std::thread::sleep(Duration::from_millis(300));
    let began = Instant::now();
    preview.previewer.close();
    drop(preview);
    let took = began.elapsed();
    assert!(took < Duration::from_millis(200), "{took:?}");
    drop(stuck);
}

#[test]
fn only_the_last_of_many_files_shows() {
    let folder = Folder::new("many");
    let files: Vec<_> = (0..30_u8)
        .map(|n| {
            let size = if n % 2 == 0 { 20 << 20 } else { 200 };
            folder.file(&format!("{n:02}.png"), png(size, n))
        })
        .collect();
    for ahead in [true, false] {
        let mut config = config();
        config.ahead = ahead;
        let preview = Preview::with(config);
        let mut first_part = Vec::new();
        let mut loading = Vec::new();
        for (n, path) in files.iter().enumerate() {
            let began = Instant::now();
            preview.select(path);
            let next = began + Duration::from_millis(100);
            for (at, view) in preview.during(next - Instant::now()) {
                // Once this one is seen no other is, and that is soon: before it there is what was on its way just then.
                let own = view.name == format!("{n:02}.png");
                let late = loading.len() > n || at - began >= Duration::from_millis(200);
                assert!(own || !late, "{} in place of {n:02}.png", view.name);
                match &view.state {
                    State::Loading if own => loading.push(at - began),
                    State::Content(c) if own => {
                        assert_eq!(c.parts[0][8], n as u8);
                        if c.parts.len() == 1 && c.coming {
                            first_part.push(at - began);
                        }
                    }
                    _ => assert!(!own, "{:?}", brief(&view)),
                }
            }
        }
        for (_, view) in preview.during(Duration::from_secs(1)) {
            assert_eq!(view.name, "29.png");
        }
        assert_eq!(loading.len(), 30);
        for times in [&mut loading, &mut first_part] {
            times.sort();
        }
        let of = |t: &[Duration]| (t[t.len() / 2], t[t.len() - 1]);
        println!(
            "a worker ahead: {ahead}; seen as chosen after {:?}, first content of {} after {:?} (median, longest)",
            of(&loading),
            first_part.len(),
            of(&first_part)
        );
        assert!(of(&loading).1 < Duration::from_millis(200));
    }
}

#[test]
fn nothing_private_is_left_behind() {
    let folder = Folder::new("private");
    let problems = folder.path("problems");
    let mut config = config();
    config.problems = Some(problems.clone());
    let preview = Preview::with(config);
    let word = "SECRET-7f3a";
    let name = |n: usize, e: &str| format!("{word}-{n}.{e}");
    for (n, extension) in ["png", "panic", "abort", "leave", "gif", word]
        .into_iter()
        .enumerate()
    {
        let path = folder.file(&name(n, extension), format!("{extension} {word}"));
        let view = preview.show(path);
        // They break as they are meant to: a panic says the word, and the others end with it in their memory.
        match (extension, &view.state) {
            ("panic" | "abort", _) => assert_eq!(failed(&view), Reason::Unreadable),
            ("leave", State::Content(content)) => {
                let why = content.partial.and_then(|p| p.why);
                assert_eq!(why, Some(Reason::Unreadable));
            }
            ("leave", _) => panic!("{:?}", brief(&view)),
            _ => {}
        }
    }
    for n in 0..50 {
        preview.show(folder.path(&name(n, "missing")));
    }
    preview.previewer.close();
    drop(preview);
    let mut lines = 0;
    for entry in fs::read_dir(&problems).unwrap() {
        let entry = entry.unwrap();
        let text = fs::read_to_string(entry.path()).unwrap();
        assert!(!text.contains(word) && !text.contains('\\'), "{text}");
        lines += text.lines().count();
    }
    assert!(lines >= 50, "{lines}");
}

/// What it is told is longer than a pipe holds, and it does not take it.
#[test]
fn a_worker_that_does_not_listen_keeps_nobody_waiting() {
    // To wait for it would take the eight seconds nothing may come for. How soon a file shows is measured elsewhere.
    const HELD_UP: Duration = Duration::from_secs(2);
    for ahead in [true, false] {
        let mut config = config();
        (config.arguments, config.ahead) = (vec!["deaf".into()], ahead);
        let preview = Preview::with(config);
        let long = format!(r"\\?\C:\{}a.png", r"none\".repeat(6_000));
        let file = |path: &str| Selected::File(path.into());
        for path in [&long, &long, r"C:\none\last.png"] {
            let began = Instant::now();
            let choice = preview.previewer.select(file(path));
            preview.until(SOON, |v| v.choice == choice);
            assert!(began.elapsed() < HELD_UP);
            // By then it was told to a worker, and from the second one on to a spare one, if there is one.
            std::thread::sleep(Duration::from_millis(500));
        }
        let began = Instant::now();
        drop(preview);
        assert!(began.elapsed() < HELD_UP);
    }
}

#[test]
fn a_worker_that_always_ends_is_not_started_over_and_over() {
    let folder = Folder::new("frail");
    let log = folder.path("log");
    let mut config = config();
    config.arguments = vec!["frail".into(), log.to_str().unwrap().into()];
    let preview = Preview::with(config);
    let good = folder.file("good.png", png(100, 1));
    for _ in 0..3 {
        assert_eq!(failed(&preview.show(&good)), Reason::Unreadable);
        std::thread::sleep(Duration::from_millis(500));
    }
    let started = fs::metadata(&log).unwrap().len();
    // For each file the one that reads it, one more to wait, and one in place of a spare that had ended.
    assert!((3..=9).contains(&started), "{started}");
}

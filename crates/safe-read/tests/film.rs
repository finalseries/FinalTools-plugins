//! Files that move, by the process that reads them for as long as they are seen.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{Folder, Preview, SOON};
use safe_read::{Film, State};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

/// Without a spare worker, so that each has one process.
fn preview() -> Preview {
    let mut config = common::config();
    config.ahead = false;
    Preview::with(config)
}

/// One process starts after another: what comes while [`film`] waits is its own.
static ONE: Mutex<()> = Mutex::new(());

/// What moves, and the process it is made by.
fn film(preview: &Preview, path: &Path) -> (Film, u32) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = processes();
    preview.select(path);
    let view = preview.until(
        SOON,
        |v| matches!(&v.state, State::Content(c) if c.film.is_some()),
    );
    let State::Content(content) = view.state else {
        unreachable!();
    };
    assert!(!content.coming && content.partial.is_none());
    let mut new = processes();
    new.retain(|id| !before.contains(id));
    assert_eq!(new.len(), 1);
    (content.film.unwrap(), new[0])
}

/// The next picture: which one it is, and the byte it has of the file.
#[track_caller]
fn next(film: &Film) -> (u32, u8) {
    let by = Instant::now() + SOON;
    film.want(1);
    loop {
        if let Some(frame) = film.next() {
            let part = u64::from_le_bytes(frame.parts[0][..].try_into().unwrap());
            return (part as u32, (part >> 32) as u8);
        }
        assert!(Instant::now() < by, "{film:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let by = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < by, "not in {limit:?}: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Those that this one started and that are there still.
fn processes() -> Vec<u32> {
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
            if entry.th32ParentProcessID == std::process::id() {
                all.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// How long that one has worked so far.
fn worked(id: u32) -> Duration {
    let mut t = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut t;
    // SAFETY: the structures outlive the calls, and what is opened is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).unwrap();
        GetProcessTimes(process, made, ended, kernel, user).unwrap();
        let _ = CloseHandle(process);
    }
    let of = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((of(kernel) + of(user)) * 100)
}

#[test]
fn it_goes_on_after_any_pause_and_does_nothing_meanwhile() {
    let folder = Folder::new("film");
    let preview = preview();
    let (film, id) = film(&preview, &folder.file("a.film", "film"));
    for n in 1..=100 {
        assert_eq!(next(&film).0, n);
    }
    film.want(2);
    until("two are there", SOON, || {
        format!("{film:?}") == "Film(2 there, 0 asked)"
    });
    std::thread::sleep(Duration::from_millis(200));
    let before = worked(id);
    // Longer than a decoder may take for one of them.
    std::thread::sleep(Duration::from_secs(11));
    let after = worked(id);
    // Two steps of the clock that Windows counts by.
    assert!(
        after - before <= Duration::from_millis(32),
        "{:?}",
        after - before
    );
    for n in 101..=200 {
        assert_eq!(next(&film).0, n);
    }
}

#[test]
fn one_that_goes_wrong_on_the_way_ends_and_what_was_seen_stays() {
    let folder = Folder::new("film");
    std::thread::scope(|scope| {
        let folder = &folder;
        for (how, limit) in [("exit", 3), ("damaged", 3), ("hang", 12)] {
            scope.spawn(move || goes_wrong(folder, how, Duration::from_secs(limit)));
        }
    });
}

fn goes_wrong(folder: &Folder, how: &str, limit: Duration) {
    {
        let preview = preview();
        let (film, id) = film(
            &preview,
            &folder.file(&format!("{how}.film"), format!("film {how} 3")),
        );
        next(&film);
        next(&film);
        film.want(1);
        until(how, limit, || film.is_over());
        until("its process is gone", SOON, || !processes().contains(&id));
        let views = preview.during(Duration::from_millis(100));
        assert!(views.is_empty(), "{how}: {views:?}");
    }
}

#[test]
fn it_ends_with_its_preview() {
    let folder = Folder::new("film");
    let (one, other) = (folder.file("a.film", "film"), folder.file("b.txt", "b"));
    let preview = preview();
    for how in 0..2 {
        let (film, id) = film(&preview, &one);
        next(&film);
        film.want(2);
        if how == 0 {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            preview.select(&other);
            preview.until(
                SOON,
                |v| matches!(&v.state, State::Content(c) if c.film.is_none() && !c.coming),
            );
        } else {
            preview.previewer.close();
        }
        until("the film is over", Duration::from_millis(500), || {
            film.next();
            film.is_over()
        });
        until("its process is gone", Duration::from_secs(2), || {
            !processes().contains(&id)
        });
    }
}

#[test]
fn one_that_is_too_long_to_keep_does_not_go_on_if_it_changed_while_the_first_was_made() {
    let folder = Folder::new("film");
    let mut bytes = b"film slow ".to_vec();
    bytes.resize(70 << 20, 7);
    let path = folder.file("a.film", &bytes);
    let preview = preview();
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    preview.select(&path);
    // The first is seen, and there is no more of it before the file is another one.
    preview.until(SOON, |v| matches!(&v.state, State::Content(c) if c.coming));
    bytes.fill(9);
    std::fs::write(&path, &bytes).unwrap();
    let view = preview.until(SOON, |v| matches!(&v.state, State::Content(c) if !c.coming));
    let State::Content(content) = &view.state else {
        unreachable!();
    };
    assert!(view.changed && content.film.is_none(), "{view:?}");
}

/// One that is kept in memory and one that is too long for that, both while it is played and while it rests.
#[test]
fn whoever_wants_the_file_gets_it_while_it_is_played() {
    let folder = Folder::new("film");
    for (size, is_kept) in [(8_usize << 20, true), (70 << 20, false)] {
        for how in ["rename", "delete", "write", "replace"] {
            for is_playing in [true, false] {
                let what = format!("{size} {how} {is_playing}");
                let mut bytes = b"film ".to_vec();
                bytes.resize(size, 7);
                let path = folder.file("a.film", &bytes);
                let preview = preview();
                let (film, _) = film(&preview, &path);
                assert_eq!(next(&film).1, 7);
                let (stop, stopped) = std::sync::mpsc::channel::<()>();
                let plays = film.clone();
                let player = std::thread::spawn(move || {
                    while is_playing && stopped.try_recv().is_err() && !plays.is_over() {
                        plays.want(2);
                        plays.next();
                        std::thread::yield_now();
                    }
                });
                std::thread::sleep(Duration::from_millis(50));
                let to = folder.path("b.film");
                match how {
                    "rename" => std::fs::rename(&path, &to).expect(&what),
                    "delete" => std::fs::remove_file(&path).expect(&what),
                    "write" => std::fs::write(&path, vec![9; size / 2]).expect(&what),
                    _ => {
                        std::fs::write(&to, vec![9; size]).unwrap();
                        std::fs::rename(&to, &path).expect(&what);
                    }
                }
                if how == "delete" || how == "rename" {
                    // There is room for a new one by its name.
                    std::fs::File::create_new(&path).expect(&what);
                    std::fs::remove_file(&path).expect(&what);
                }
                let view = preview.until(Duration::from_secs(2), |v| v.gone || v.changed);
                assert!(matches!(view.state, State::Content(_)), "{what}");
                if is_kept {
                    let _ = stop.send(());
                    player.join().unwrap();
                    while film.next().is_some() {}
                    assert!(!film.is_over(), "{what}");
                } else if how != "rename" {
                    // Nothing of the new one is mixed into it.
                    until(&what, SOON, || {
                        film.want(1);
                        assert!(film.next().is_none_or(|f| f.parts[0][4] == 7), "{what}");
                        film.is_over()
                    });
                    let _ = stop.send(());
                    player.join().unwrap();
                } else {
                    let _ = stop.send(());
                    player.join().unwrap();
                }
                drop(preview);
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_file(&to);
            }
        }
    }
}

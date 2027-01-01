//! Real files: what each kind comes to, and that neither the file nor anybody who uses it is disturbed.
#![cfg(windows)]

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, TryRecvError};
use std::time::{Duration, Instant};

use common::*;
use safe_read::facts::{About, Fact, Tree};
use safe_read::kind::Format;
use safe_read::source::{Fault, Source};
use safe_read::survey::{survey, Stop, Surveyed};
use safe_read::{Action, Closed, Reason, State, View, Why};
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    LockFile, MoveFileExW, ReplaceFileW, MOVEFILE_REPLACE_EXISTING, REPLACE_FILE_FLAGS,
};

/// As most programs do it, and not as Rust does, which asks Windows for more than they do.
fn move_over(from: &Path, to: &Path) -> windows::core::Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    unsafe { MoveFileExW(&from, &to, MOVEFILE_REPLACE_EXISTING) }
}

fn replace(target: &Path, by: &Path) -> windows::core::Result<()> {
    let (target, by) = (HSTRING::from(target), HSTRING::from(by));
    unsafe { ReplaceFileW(&target, &by, None, REPLACE_FILE_FLAGS(0), None, None) }
}

fn long(path: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.display()))
}

fn with_format(view: &View) -> (Vec<u8>, Option<Format>) {
    (content(view), view.actual)
}

/// Every format by a file that begins like it.
fn samples() -> Vec<(Format, Vec<u8>)> {
    let ftyp = |brand: &[u8]| [b"\0\0\0\x18ftypmif1\0\0\0\0miaf", brand].concat();
    vec![
        (Format::Png, png(2_000, 1)),
        (Format::Jpeg, b"\xFF\xD8\xFF\xE0 and so on".to_vec()),
        (Format::Gif, b"GIF89a\x01\0\x01\0 and so on".to_vec()),
        (Format::WebP, b"RIFF\x10\0\0\0WEBPVP8 and so on".to_vec()),
        (Format::Pdf, b"%PDF-1.7\n\0 and so on".to_vec()),
        (Format::Bmp, b"BM\0\0 and so on".to_vec()),
        (Format::Tiff, b"II\x2A\0 and so on".to_vec()),
        (Format::Zip, b"PK\x03\x04\0 and so on".to_vec()),
        (
            Format::SevenZ,
            b"7z\xBC\xAF\x27\x1C\0\x04 and so on".to_vec(),
        ),
        (Format::Heic, ftyp(b"heic")),
        (Format::Avif, ftyp(b"avif")),
    ]
}

#[test]
fn a_file_is_what_it_begins_like() {
    let folder = Folder::new("kinds");
    let preview = Preview::new();
    for (format, bytes) in samples() {
        for (name, other) in [("own", false), ("txt", true), ("", false)] {
            let extension = match name {
                "own" => format!(".{}", format.extensions()[0].to_uppercase()),
                "" => String::new(),
                other => format!(".{other}"),
            };
            let view = preview.show(folder.file(&format!("a{extension}"), &bytes));
            let short = matches!(format, Format::Bmp | Format::Tiff | Format::Zip);
            let actual = other.then_some(format);
            match format {
                // Its beginning is too short to tell against the extension, and there are zeros in it or not.
                _ if short && other => assert_eq!(view.actual, None),
                Format::Zip | Format::SevenZ => {
                    assert_eq!(why(&view), Why::Unsupported(Some(format)));
                }
                Format::Avif => {
                    assert_eq!(why(&view), Why::NoSupport(format));
                    assert_eq!(view.action(), None);
                    assert_eq!(view.actual, actual);
                }
                _ => assert_eq!(with_format(&view), (bytes.clone(), actual), "{format:?}"),
            }
        }
    }
}

#[test]
fn a_file_that_begins_like_nothing_goes_by_its_extension_or_as_text() {
    let folder = Folder::new("extensions");
    let preview = Preview::new();
    let noise: Vec<u8> = (0..9_000_u32).map(|n| (n * 7 % 251) as u8).collect();
    let view = preview.show(folder.file("photo.png", &noise));
    assert_eq!(failed(&view), Reason::Damaged);
    assert_eq!(view.action().map(|a| a.0), Some(Action::Reload));
    for (name, bytes) in [
        ("unknown.bin", &noise[..]),
        ("none", &noise),
        ("three.xyz", b"\0\x01\x02"),
        ("report.docx", b"PK\x03\x04\0\0"),
    ] {
        let view = preview.show(folder.file(name, bytes));
        assert_eq!(why(&view), Why::Unsupported(None), "{name}");
        assert_eq!(view.action(), None);
    }
    for (name, text) in [
        ("short.png2", "hi"),
        ("readme", "words"),
        ("bmp.txt", "BM is how a bitmap begins"),
        ("gif.txt", "GIF89a is a plaintext beginning"),
        ("gif", "GIF89a is a plaintext beginning"),
    ] {
        let view = preview.show(folder.file(name, text));
        assert_eq!(with_format(&view), (text.into(), None), "{name}");
    }
    // Called like a part of an archive: a text is one still, and of any other it is said what it may be.
    for name in ["a.001", "a.zip.002", "a.Z01", "a.r00"] {
        let view = preview.show(folder.file(name, &noise));
        assert_eq!(why(&view), Why::Closed(Closed::Part), "{name}");
        assert_eq!((view.action(), view.notes().len()), (None, 1));
        let view = preview.show(folder.file(name, "words"));
        assert_eq!(with_format(&view), ("words".into(), None), "{name}");
    }
    let first = b"7z\xBC\xAF\x27\x1C\0\x04 and so on";
    let view = preview.show(folder.file("a.7z.001", first));
    assert_eq!(why(&view), Why::Closed(Closed::Part));
    // What it begins with says more than that.
    let view = preview.show(folder.file("b.001", png(2_000, 1)));
    assert_eq!(with_format(&view), (png(2_000, 1), Some(Format::Png)));
    // One that is damaged, and no text by its name.
    let view = preview.show(folder.file("a.gif", "GIF89a is a plaintext beginning"));
    assert_eq!(failed(&view), Reason::Damaged);
}

#[test]
fn what_is_too_large_is_cut_or_refused_and_says_so() {
    let folder = Folder::new("sizes");
    let preview = Preview::new();
    let limit = 32 << 20;
    let view = preview.show(folder.file("at.png", png(limit, 1)));
    let State::Content(whole) = &view.state else {
        panic!()
    };
    assert_eq!(whole.partial, None);
    let view = preview.show(folder.file("over.png", png(limit + 1, 1)));
    let State::Content(part) = &view.state else {
        panic!()
    };
    let partial = part.partial.unwrap();
    assert_eq!(partial.shown, limit as u64);
    assert_eq!((partial.total, partial.why), (Some(limit as u64 + 1), None));
    let mut pdf = b"%PDF-1.7".to_vec();
    pdf.resize(1 << 20, 0);
    content(&preview.show(folder.file("at.pdf", &pdf)));
    pdf.push(0);
    let view = preview.show(folder.file("over.pdf", &pdf));
    let text = failed(&view).text();
    assert!(text.contains("1 MB") && text.contains("上限"), "{text}");
    // 20 GB of nothing, of which the beginning is read.
    let path = folder.path("huge.unknown");
    let file = fs::File::create(&path).unwrap();
    let sparse = std::process::Command::new("fsutil")
        .args(["sparse", "setflag"])
        .arg(&path)
        .output();
    if sparse.is_ok_and(|said| said.status.success()) {
        file.set_len(20 << 30).unwrap();
        assert_eq!(why(&preview.show(&path)), Why::Unsupported(None));
    } else {
        cannot("this disk would keep 20 GB of nothing");
    }
    drop(file);
    // Windows lacks what it takes to show this format, but it is none of its files: that is what is said.
    let view = preview.show(folder.file("noise.avif", b"\0\x01\x02 nothing"));
    assert_eq!(failed(&view), Reason::Damaged);
    let view = preview.show(folder.file("empty.png", b""));
    assert_eq!(why(&view), Why::Empty);
}

/// Everything about a file but when it was last read.
fn everything(path: &Path) -> (Vec<u8>, u64, u64, u64, u32, Option<Vec<u8>>) {
    let about = fs::metadata(path).unwrap();
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    (
        fs::read(path).unwrap(),
        about.file_size(),
        about.creation_time(),
        about.last_write_time(),
        about.file_attributes(),
        fs::read(zone).ok(),
    )
}

#[test]
fn a_file_is_afterwards_as_it_was_before() {
    let folder = Folder::new("same");
    let preview = Preview::new();
    let probe = format!("{}:Zone.Identifier", folder.file("probe", b"").display());
    let marks = fs::write(probe, b"").is_ok();
    if !marks {
        cannot("a file on this disk has no mark of the web");
    }
    for (format, bytes) in samples() {
        let mut shown = Vec::new();
        for marked in [false, true].into_iter().filter(|marked| marks || !marked) {
            let name = format!("{marked}.{}", format.extensions()[0]);
            let path = folder.file(&name, &bytes);
            if marked {
                let zone = format!("{}:Zone.Identifier", path.display());
                fs::write(zone, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
            }
            let mut only_read = fs::metadata(&path).unwrap().permissions();
            only_read.set_readonly(true);
            fs::set_permissions(&path, only_read).unwrap();
            let before = everything(&path);
            assert_eq!(before.5.is_some(), marked);
            let mut view = preview.show(&path);
            preview.previewer.close();
            assert!(before == everything(&path), "{name}");
            let mut writable = fs::metadata(&path).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            writable.set_readonly(false);
            fs::set_permissions(&path, writable).unwrap();
            (view.name, view.choice) = (String::new(), 0);
            if let State::Card(card) = &mut view.state {
                card.modified = Fact::Unknown;
            }
            shown.push(view);
        }
        assert_eq!(
            shown.first(),
            shown.last(),
            "the mark of the web changes nothing"
        );
    }
}

#[test]
fn a_shown_file_belongs_to_everybody_and_is_watched() {
    let folder = Folder::new("shown");
    let preview = Preview::new();
    type Do = fn(&Path, &Path) -> windows::core::Result<()>;
    let doings: [(&str, bool, Do); 8] = [
        ("delete", true, |p, _| Ok(fs::remove_file(p)?)),
        ("rename", true, |p, _| {
            Ok(fs::rename(p, p.with_extension("moved"))?)
        }),
        ("rename the folder", true, |p, _| {
            let folder = p.parent().unwrap();
            Ok(fs::rename(folder, folder.with_extension("moved"))?)
        }),
        ("rewrite", false, |p, _| Ok(fs::write(p, png(500, 9))?)),
        ("cut", false, |p, _| {
            Ok(fs::File::options().write(true).open(p)?.set_len(10)?)
        }),
        ("move over", false, |p, new| move_over(new, p)),
        ("replace", false, |p, new| replace(p, new)),
        ("delete and make anew", false, |p, _| {
            fs::remove_file(p)?;
            fs::File::create_new(p)?;
            Ok(())
        }),
    ];
    for (name, gone, act) in doings {
        let place = folder.path(name);
        fs::create_dir(&place).unwrap();
        let path = place.join("a.png");
        fs::write(&path, png(50_000, 1)).unwrap();
        let new = place.join("new");
        fs::write(&new, png(400, 2)).unwrap();
        let shown = content(&preview.show(&path));
        act(&path, &new).unwrap_or_else(|e| panic!("{name}: {e}"));
        let since = Instant::now();
        // Between being deleted and made anew it may be seen to be gone.
        let view = preview.until(SOON, |v| if gone { v.gone } else { v.changed });
        let told = since.elapsed();
        assert!(told < Duration::from_secs(2), "{name}: {told:?}");
        assert_eq!((view.gone, view.changed), (gone, !gone), "{name}");
        assert!(content(&view) == shown, "it is not shown anew by itself");
        if gone {
            fs::create_dir_all(&place).unwrap();
            fs::File::create_new(&path).unwrap();
        } else if name != "delete and make anew" && name != "cut" {
            let now = fs::read(&path).unwrap();
            assert!(content(&preview.reload()) == now, "{name}");
        }
    }
}

/// While one file after another is read, everybody does with it what they like, and nothing fails for that. Now and then
/// something does for another reason: programs that look at every new file (an index, a virus scanner) are in the way of
/// two in a hundred replacements where nobody reads at all. They are done with it by the next try.
#[test]
fn a_file_that_is_read_belongs_to_everybody() {
    let folder = Folder::new("read");
    let preview = Preview::new();
    let place = folder.path("in");
    let path = place.join("a.png");
    let new = folder.path("new");
    let old = png(24 << 20, 1);
    fs::create_dir(&place).unwrap();
    let mut slowest = Duration::ZERO;
    let (mut shown_changed, mut refused) = (0, 0);
    for turn in 0..60 {
        fs::write(&path, &old).unwrap();
        preview.select(&path);
        // Its first part is there, and there are more to come.
        preview.until(SOON, |v| matches!(v.state, State::Content(_)));
        std::thread::sleep(Duration::from_micros(turn * 137 % 4_000));
        fs::write(&new, png(300, 2)).unwrap();
        let moved = folder.path("moved");
        let began = Instant::now();
        let mut again = |act: &dyn Fn() -> std::io::Result<()>| {
            while let Err(e) = act() {
                println!("turn {turn}: {e}");
                refused += 1;
                assert!(refused <= 6, "too often for others to be the reason");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        match turn % 6 {
            0 => again(&|| Ok(move_over(&new, &path)?)),
            1 => again(&|| Ok(replace(&path, &new)?)),
            2 => {
                fs::remove_file(&path).unwrap();
                fs::File::create_new(&path).unwrap();
            }
            3 => {
                again(&|| fs::rename(&place, &moved));
                again(&|| fs::rename(&moved, &place));
            }
            4 => fs::write(&path, png(300, 3)).unwrap(),
            _ => {
                // For itself alone.
                let mut alone = fs::File::options();
                alone.read(true).share_mode(0);
                again(&|| alone.open(&path).map(drop));
            }
        }
        slowest = slowest.max(began.elapsed());
        let view = preview.until(SOON, |v| settled(v) || v.changed || v.gone);
        // Two versions are never shown as one that is whole.
        if let State::Content(c) = &view.state {
            let bytes = c.parts.concat();
            let whole = !c.coming && c.partial.is_none() && !view.changed && !view.gone;
            if whole {
                assert!(bytes == old || bytes.len() <= 300, "turn {turn}");
            } else {
                shown_changed += 1;
            }
        }
    }
    println!("slowest to be let through: {slowest:?}; told of a change: {shown_changed}; refused: {refused}");
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
}

fn surveyed(path: &Path) -> Surveyed {
    survey(path.as_os_str(), false).unwrap()
}

#[test]
fn a_change_between_two_pieces_is_noticed() {
    let folder = Folder::new("pieces");
    let mut into = vec![0; 1 << 20];
    let start = |name: &str| {
        let path = folder.file(name, png(3 << 20, 1));
        let mut source = Source::new(surveyed(&path), false).unwrap();
        assert_eq!(source.read(0, &mut vec![0; 1 << 20]), Ok(1 << 20));
        assert!(!source.changed());
        // The clock that files are stamped by goes in steps: written again within one, a file looks the same.
        std::thread::sleep(Duration::from_millis(40));
        (path, source)
    };
    // Written in place, with the file left open as a log's is.
    let (path, mut source) = start("write");
    let mut writer = fs::File::options().write(true).open(&path).unwrap();
    std::io::Write::write_all(&mut writer, b"other").unwrap();
    assert_eq!(source.read(1 << 20, &mut into), Ok(1 << 20));
    assert!(source.changed());
    // Cut: it ends sooner.
    let (path, mut source) = start("cut");
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(100)
        .unwrap();
    assert_eq!(source.read(1 << 20, &mut into), Ok(0));
    assert!(source.changed());
    // Longer: only what there was is read.
    let (path, mut source) = start("append");
    let mut writer = fs::File::options().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut writer, &[7; 5_000]).unwrap();
    let mut all = 1 << 20;
    while let n @ 1.. = source.read(all, &mut into).unwrap() {
        all += n as u64;
    }
    assert_eq!(all, 3 << 20);
    assert!(source.changed());
    // Another file by its name, of the same size and time.
    let (path, mut source) = start("replace");
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let new = folder.file("new", png(3 << 20, 2));
    let file = fs::File::options().write(true).open(&new).unwrap();
    file.set_modified(time).unwrap();
    drop(file);
    move_over(&new, &path).unwrap();
    assert_eq!(source.read(1 << 20, &mut into), Err(Fault::Replaced));
    let (path, mut source) = start("delete");
    fs::remove_file(path).unwrap();
    let gone = Err(Fault::Failed(Reason::NotFound));
    assert_eq!(source.read(1 << 20, &mut into), gone);
    // Missing for a moment, as when a program saves: it is the same file again. It is waited for half a second; on a computer
    // too busy to bring it back within that, nothing is learnt, and it is done again.
    let learnt = (0..10).any(|n| {
        let (path, mut source) = start(&format!("save{n}"));
        let away = path.with_extension("away");
        let left = Instant::now();
        fs::rename(&path, &away).unwrap();
        let back = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            fs::rename(away, path).unwrap();
            left.elapsed()
        });
        let read = source.read(1 << 20, &mut into);
        let took = back.join().unwrap();
        if took > Duration::from_millis(400) {
            println!("too busy: back after {took:?}, {read:?}");
            return false;
        }
        assert_eq!(read, Ok(1 << 20), "back after {took:?}");
        true
    });
    assert!(learnt);
}

#[test]
fn a_log_that_grows_shows_what_there_was() {
    let folder = Folder::new("log");
    let preview = Preview::new();
    let path = folder.file("a.log", "line\n".repeat(1_000));
    let mut log = fs::File::options().append(true).open(&path).unwrap();
    // Until the test is done with it, however long that takes.
    let (done, is_done) = channel::<()>();
    let writer = std::thread::spawn(move || {
        while is_done.try_recv() == Err(TryRecvError::Empty) {
            std::io::Write::write_all(&mut log, b"more\n").unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let shown = content(&preview.show(&path));
    let changed = preview.until(Duration::from_secs(2), |v| v.changed);
    assert!(content(&changed) == shown);
    for (_, view) in preview.during(Duration::from_secs(2)) {
        assert!(content(&view) == shown);
    }
    done.send(()).unwrap();
    writer.join().unwrap();
}

#[test]
fn a_locked_file_waits_for_the_person_to_try_again() {
    let folder = Folder::new("locked");
    let preview = Preview::new();
    let path = folder.file("a.png", png(100, 1));
    let alone = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let view = preview.show(&path);
    assert_eq!(failed(&view), Reason::InUse);
    assert_eq!(view.action(), Some((Action::Reload, "重试")));
    drop(alone);
    assert!(preview.during(Duration::from_secs(1)).is_empty());
    assert_eq!(content(&preview.reload()), png(100, 1));

    // Only the middle: what comes before is shown.
    let path = folder.file("b.png", png(6 << 20, 1));
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let handle = HANDLE(file.as_raw_handle());
    unsafe { LockFile(handle, 3 << 20, 0, 1, 0) }.unwrap();
    let view = preview.show(&path);
    assert_eq!(content(&view).len(), 3 << 20);
    let State::Content(c) = &view.state else {
        panic!()
    };
    let partial = c.partial.unwrap();
    assert_eq!(partial.why, Some(Reason::InUse));
    assert_eq!((partial.shown, partial.total), (3 << 20, Some(6 << 20)));
    drop(file);
    assert_eq!(content(&preview.reload()).len(), 6 << 20);
}

#[test]
fn a_file_the_person_may_not_read_or_that_is_not_there_says_so() {
    let folder = Folder::new("denied");
    let preview = Preview::new();
    let path = folder.file("a.png", png(100, 1));
    let user = std::env::var("USERNAME").unwrap();
    let icacls = |rights: &[&str]| {
        let done = std::process::Command::new("icacls")
            .arg(&path)
            .args(rights)
            .output();
        done.unwrap().status.success()
    };
    if icacls(&["/deny", &format!("{user}:(RD)")]) {
        let view = preview.show(&path);
        assert!(icacls(&["/remove:d", &user]));
        assert_eq!(failed(&view), Reason::NoPermission);
        assert_eq!(content(&preview.reload()), png(100, 1));
    } else {
        cannot("rights cannot be taken away here");
    }
    for missing in ["none.png", r"none\a.png"] {
        assert_eq!(
            failed(&preview.show(folder.path(missing))),
            Reason::NotFound
        );
    }
    let gone = ('D'..='Z')
        .rev()
        .find(|d| !Path::new(&format!("{d}:\\")).exists());
    let view = preview.show(format!(r"{}:\a.png", gone.unwrap()));
    assert_eq!(failed(&view), Reason::Disconnected);
}

#[test]
fn paths_of_any_length_and_names_of_any_kind_are_read() {
    let folder = Folder::new("names");
    let preview = Preview::new();
    let base = folder.0.as_os_str().encode_wide().count();
    for length in [259_usize, 260, 261, 1_000, 5_000] {
        let mut path = long(&folder.0);
        // `\\f.png` at least.
        let Some(mut left) = length.checked_sub(base).filter(|left| *left >= 6) else {
            cannot(&format!(
                "this folder's path is too long for one of {length}"
            ));
            continue;
        };
        while left > 200 {
            path.push("d".repeat(99));
            left -= 100;
        }
        fs::create_dir_all(&path).unwrap();
        path.push(format!("{}.png", "f".repeat(left - 5)));
        fs::write(&path, png(100, length as u8)).unwrap();
        // As File Explorer says it, without the beginning.
        let plain = path.to_str().unwrap().trim_start_matches(r"\\?\");
        assert_eq!(plain.encode_utf16().count(), length);
        let view = preview.show(plain);
        assert_eq!(content(&view), png(100, length as u8), "{length}");
    }
    // Beside each is one that Windows would take in its place.
    for (name, near) in [("a.png ", "a.png"), ("b.png.", "b.png"), ("c. .", "c")] {
        fs::write(long(&folder.path(near)), png(100, 1)).unwrap();
        fs::write(long(&folder.path(name)), png(100, 2)).unwrap();
        let view = preview.show(folder.path(name));
        assert_eq!(content(&view), png(100, 2), "{name}");
        fs::remove_file(long(&folder.path(name))).unwrap();
        let view = preview.show(folder.path(name));
        assert_eq!(failed(&view), Reason::NotFound, "{name}");
    }
    for device in ["CON", "NUL", "COM1", "aux.png"] {
        assert_eq!(failed(&preview.show(folder.path(device))), Reason::NotFound);
        fs::write(long(&folder.path(device)), png(100, 3)).unwrap();
        let view = preview.show(folder.path(device));
        assert_eq!(content(&view), png(100, 3), "{device}");
    }
    let view = preview.show(folder.file("photo\u{202E}gnp.exe", b"MZ\0\0"));
    assert_eq!(view.name, "photo[U+202E]gnp.exe");
    assert_eq!(why(&view), Why::Unsupported(None));
    // Half of a pair: no Unicode text, and a name all the same.
    let mut name: Vec<u16> = "x".encode_utf16().collect();
    name.extend([0xD800, b'.'.into(), b'g'.into(), b'i'.into(), b'f'.into()]);
    let path = folder.0.join(OsString::from_wide(&name));
    fs::write(&path, b"GIF89a\0").unwrap();
    assert_eq!(content(&preview.show(&path)), b"GIF89a\0");
    for device in [
        r"\\.\PhysicalDrive0",
        r"\\.\pipe\x",
        r"C:\a.png:hidden",
        "a.png",
    ] {
        assert_eq!(
            failed(&preview.show(device)),
            Reason::Unreadable,
            "{device}"
        );
    }
}

/// This computer as another one, if it lets us.
fn share_of(path: &Path) -> Option<PathBuf> {
    let path = path.to_str().unwrap();
    let share = PathBuf::from(format!(r"\\localhost\{}$\{}", &path[..1], &path[3..]));
    share.exists().then_some(share)
}

#[test]
fn a_share_is_read_in_small_pieces_and_let_go_after_each() {
    let folder = Folder::new("share");
    let Some(share) = share_of(&folder.0) else {
        return cannot("this computer does not share its disk with itself");
    };
    let bytes = png(3 << 20, 5);
    folder.file("a.png", &bytes);
    let path = share.join("a.png");
    let found = surveyed(&path);
    assert!(found.network);
    let mut source = Source::new(found, false).unwrap();
    let mut into = vec![0; 1 << 20];
    assert_eq!(source.read(0, &mut into), Ok(32 << 10));
    // Not held between two pieces, though there is no oplock to tell of it.
    let new = folder.file("new", png(300, 1));
    move_over(&new, &folder.path("a.png")).unwrap();
    assert_eq!(source.read(32 << 10, &mut into), Err(Fault::Replaced));

    folder.file("a.png", &bytes);
    let preview = Preview::new();
    assert!(content(&preview.show(&path)) == bytes);
    fs::remove_file(folder.path("a.png")).unwrap();
    let view = preview.until(Duration::from_secs(10), |v| v.gone);
    assert!(content(&view) == bytes);
    let view = preview.show(r"\\localhost\no such share\a.png");
    assert_eq!(failed(&view), Reason::Disconnected);
}

#[test]
fn folders_that_are_links_are_gone_through() {
    let folder = Folder::new("junctions");
    let preview = Preview::new();
    let real = folder.path("real");
    fs::create_dir(&real).unwrap();
    fs::write(real.join("a.png"), png(100, 1)).unwrap();
    let link = folder.path("link");
    junction(&link, &real);
    let view = preview.show(link.join("a.png"));
    assert_eq!(content(&view), png(100, 1));
}

#[test]
fn a_folder_of_another_computer_is_not_counted() {
    let folder = Folder::new("far");
    let Some(share) = share_of(&folder.0) else {
        return cannot("this computer does not share its disk with itself");
    };
    let view = Preview::new().show(share);
    assert_eq!(card(&view).about, About::Folder(Tree::Far));
    assert!(matches!(card(&view).modified, Fact::Is(_)));
}

#[test]
fn links_lead_to_files_here_and_to_no_other_computer() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let folder = Folder::new("links");
    let preview = Preview::new();
    let target = folder.file("a.png", png(100, 1));
    let link = |name: &str, to: &str| {
        let link = folder.path(name);
        symlink_file(to, &link).map(|()| link)
    };
    let Ok(here) = link("here", target.to_str().unwrap()) else {
        return cannot("this person may not make links");
    };
    assert_eq!(content(&preview.show(here)), png(100, 1));
    let beside = link("beside.txt", "a.png").unwrap();
    let view = preview.show(beside);
    assert_eq!(
        with_format(&view),
        (png(100, 1), None),
        "as the file itself"
    );
    for (name, to) in [("none", "no.png"), ("one", "two"), ("two", "one")] {
        let view = preview.show(link(name, to).unwrap());
        assert_eq!(failed(&view), Reason::NotFound, "{name}");
    }
    // A name nobody has: it is not even looked for, which would take seconds.
    let far = link("far", r"\\no-such-computer.invalid\share\a.png").unwrap();
    let began = Instant::now();
    let view = preview.show(far);
    let target = r"\\no-such-computer.invalid\share\a.png";
    assert_eq!(why(&view), Why::Elsewhere(target.into()));
    assert!(began.elapsed() < Duration::from_secs(1));

    // The folder is a link to another computer, and the person is in it already: a share's file like any other.
    let Some(share) = share_of(&folder.0) else {
        return cannot("this computer does not share its disk with itself");
    };
    let away = folder.path("away");
    symlink_dir(&share, &away).unwrap();
    let path = away.join("a.png");
    match survey(path.as_os_str(), false) {
        Ok(found) => assert!(found.network),
        Err(stop) => panic!("{stop:?}"),
    }
    assert_eq!(content(&preview.show(&path)), png(100, 1));
    // And a link chosen that leads through it stops there.
    let through = link("through", path.to_str().unwrap()).unwrap();
    assert!(matches!(
        survey(through.as_os_str(), false),
        Err(Stop::Elsewhere(_))
    ));
}

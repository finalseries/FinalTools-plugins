//! Archives read by the process that reads, and seen as the window has them.
#![cfg(windows)]

#[path = "../../safe-read/tests/common/mod.rs"]
mod common;
#[path = "common/make.rs"]
mod make;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{brief, content, failed, settled, why, Folder, Preview, SOON};
use make::*;
use preview_archive::list::{Mark, Record, Records};
use preview_archive::ITEMS;
use safe_read::kind::Format;
use safe_read::reason::Limit;
use safe_read::{Closed, Config, Reason, State, View, Why};

fn preview() -> Preview {
    Preview::with(Config::new(env!(
        "CARGO_BIN_EXE_preview-archive-test-worker"
    )))
}

fn names(view: &View) -> Vec<String> {
    let State::Content(content) = &view.state else {
        panic!("{:?}", brief(view));
    };
    let records = content.parts.iter().flat_map(|part| Records::of(part));
    let name = |record| match record {
        Record::Item(item) => Some(String::from_utf8_lossy(item.name.bytes).into_owned()),
        _ => None,
    };
    records.filter_map(name).collect()
}

fn format(view: &View) -> Option<Format> {
    match &view.state {
        State::Content(content) => content.format,
        _ => None,
    }
}

/// One file, and one so large that it takes a while to be gone over, and behind it another. It is not large on the disk.
fn slow(first: &str) -> Vec<u8> {
    const PIECE: usize = 16 << 20;
    let piece = gz(&vec![0; PIECE], None, 0);
    let pieces = 250;
    let head = [
        tarred(first, b'0', ""),
        header(b"large", b'0', &binary((PIECE * pieces) as i64), b"").to_vec(),
    ];
    let mut all = gz(&head.concat(), None, 0);
    (0..pieces).for_each(|_| all.extend(&piece));
    all.extend(gz(&tar(&[tarred("last", b'0', "")]), None, 0));
    all
}

/// The first of what is in it is there.
fn has_begun(view: &View) -> bool {
    matches!(view.state, State::Content(_)) && !names(view).is_empty()
}

#[test]
fn what_is_in_it_is_shown_and_what_cannot_be_is_said() {
    let folder = Folder::new("archives");
    let preview = preview();
    let some = [zipped("a/", ""), zipped("a/b.txt", "hello")];
    let tarred = tar(&[tarred("a/", b'5', ""), tarred("a/b.txt", b'0', "hello")]);
    let sevens = [seven("a/", None), seven("a/b.txt", Some(5))];
    for (name, bytes, is) in [
        ("a.zip", zip(&some), Format::Zip),
        ("a.ZIP", large_zip(&some, None), Format::Zip),
        // By what it begins with.
        ("none", zip(&some), Format::Zip),
        ("a.tar", tarred.clone(), Format::Tar),
        ("a.tgz", gz(&tarred, None, 0), Format::Gzip),
        ("a.tar.gz", gz(&tarred, None, 0), Format::Gzip),
        ("a.gz", gz(&tarred, None, 0), Format::Gzip),
        ("a.7z", seven_of(&seven_index(&sevens)), Format::SevenZ),
        ("other", seven_of(&seven_index(&sevens)), Format::SevenZ),
    ] {
        let view = preview.show(folder.file(name, bytes));
        assert_eq!(names(&view), ["a/", "a/b.txt"], "{name}");
        assert_eq!((format(&view), view.actual), (Some(is), None), "{name}");
        assert_eq!(view.notes(), [""; 0]);
    }
    let view = preview.show(folder.file("empty.zip", zip(&[])));
    assert_eq!((names(&view).len(), view.notes().len()), (0, 0));
    let view = preview.show(folder.file("notes.txt.gz", gz(b"words", None, 0)));
    assert_eq!(names(&view), ["notes.txt"]);

    let locked = large_zip(&some, Some(0x6610));
    let view = preview.show(folder.file("locked.zip", locked));
    assert_eq!(why(&view), Why::Closed(Closed::Locked));
    assert_eq!((view.notes().len(), view.action()), (1, None));
    let index = seven_index(&sevens);
    let of = |coder| packed_index(coder, &index, index.len() as u64, crc32fast::hash(&index));
    let view = preview.show(folder.file("locked.7z", of(LOCKED)));
    assert_eq!(why(&view), Why::Closed(Closed::Locked));
    let view = preview.show(folder.file("deflate.7z", of(DEFLATE)));
    assert_eq!(why(&view), Why::Unsupported(Some(Format::SevenZ)));
    // The first part of one that was cut has no index, and one that was given another name does not say so.
    let first = &of(STORED)[..60];
    let view = preview.show(folder.file("a.7z.001", first));
    assert_eq!(why(&view), Why::Closed(Closed::Part));
    let view = preview.show(folder.file("first.7z", first));
    assert_eq!(failed(&view), Reason::Damaged);
    let whole = zip(&some);
    let view = preview.show(folder.file("cut.zip", &whole[..whole.len() - 30]));
    assert_eq!(failed(&view), Reason::Damaged);
    let view = preview.show(folder.file("empty.tar", b""));
    assert_eq!(why(&view), Why::Empty);
    let view = preview.show(folder.file("noise.tar", b"no header at all".repeat(100)));
    assert_eq!(failed(&view), Reason::Damaged);
    // What was found before the damage stays.
    let view = preview.show(folder.file("cut.tar", &tarred[..1_026]));
    assert_eq!(names(&view), ["a/", "a/b.txt"]);
    assert_eq!(view.notes().len(), 1, "{:?}", view.notes());
}

/// With all there is about it but when it was last read.
fn about(folder: &Path) -> Vec<(String, u64, u64, u64, u32)> {
    use std::os::windows::fs::MetadataExt;
    let files = fs::read_dir(folder).unwrap().map(|entry| {
        let entry = entry.unwrap();
        let about = fs::metadata(entry.path()).unwrap();
        let times = (about.creation_time(), about.last_write_time());
        let name = entry.file_name().into_string().unwrap();
        (
            name,
            about.file_size(),
            times.0,
            times.1,
            about.file_attributes(),
        )
    });
    files.collect()
}

#[test]
fn it_stays_as_it_is_and_nothing_is_beside_it() {
    let folder = Folder::new("same");
    let preview = preview();
    let bad = [
        "../../out.txt",
        "C:\\out.txt",
        "\\\\no-such-computer.invalid\\a\\b",
        "a:b",
        "CON",
    ];
    let zipped = zip(&bad.map(|name| zipped(name, "out")));
    let tarred = tar(&bad.map(|name| tarred(name, b'0', "out")));
    let packed = gz(&tarred, None, 0);
    let sevens = seven_of(&seven_index(&bad.map(|name| seven(name, Some(3)))));
    for (name, bytes) in [
        ("a.zip", zipped),
        ("a.tar", tarred),
        ("a.tgz", packed),
        ("a.7z", sevens),
    ] {
        let path = folder.file(name, &bytes);
        // As it comes from the web.
        let mark = format!("{}:Zone.Identifier", path.display());
        let marked = fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").is_ok();
        let mut only_read = fs::metadata(&path).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&path, only_read).unwrap();
        let before = about(&folder.0);
        assert_eq!(names(&preview.show(&path)), bad);
        assert_eq!(about(&folder.0), before);
        assert_eq!(fs::read(&mark).is_ok(), marked);
        assert!(fs::read(&path).unwrap() == bytes);
        // It is shown still, and belongs to whoever wants to have it away.
        let mut writable = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        fs::set_permissions(&path, writable).unwrap();
        let away = path.with_extension("away");
        fs::rename(&path, &away).unwrap();
        fs::remove_file(&away).unwrap();
    }
}

#[test]
fn one_that_takes_long_is_there_at_once_and_holds_up_no_other() {
    let folder = Folder::new("slow");
    let preview = preview();
    let slow = folder.file("slow.tgz", slow("first"));
    let quick = folder.file("quick.zip", zip(&[zipped("quick", "")]));
    preview.select(&slow);
    let view = preview.until(SOON, has_begun);
    assert_eq!(names(&view)[..2], ["first", "large"]);
    // In the middle of it another one is chosen.
    let began = Instant::now();
    let view = preview.show(&quick);
    assert_eq!(names(&view), ["quick"]);
    let took = began.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    preview.select(&slow);
    let began = Instant::now();
    let view = preview.until(Duration::from_secs(70), settled);
    println!("4 GB were gone over in {:?}", began.elapsed());
    assert_eq!(names(&view), ["first", "large", "last"]);
    assert_eq!(view.notes(), [""; 0]);
}

#[test]
fn nothing_of_another_one_is_among_it() {
    let folder = Folder::new("other");
    let preview = preview();
    let bytes = slow("first");
    let other = slow("other");
    // Another file by its name, and the same one written anew.
    for is_new in [true, false] {
        // On a computer that is busy with something else it may be done before the change: then nothing is learnt.
        let learnt = (0..10).any(|_| {
            let path = folder.file("a.tgz", &bytes);
            let new = folder.file("new", &other);
            // The clock that files are stamped by goes in steps: written again within one, a file looks the same.
            std::thread::sleep(Duration::from_millis(40));
            preview.select(&path);
            preview.until(SOON, has_begun);
            if is_new {
                fs::rename(new, &path).unwrap();
            } else {
                fs::write(&path, &other).unwrap();
            }
            let view = preview.until(Duration::from_secs(20), settled);
            fs::remove_file(path).unwrap();
            if names(&view) == ["first", "large", "last"] {
                return false;
            }
            assert_eq!(names(&view), ["first", "large"], "{is_new}");
            assert!(view.changed, "{:?}", view.notes());
            true
        });
        assert!(learnt, "{is_new}");
    }
}

#[test]
fn a_hundred_thousand_are_listed_within_the_memory_there_is() {
    let folder = Folder::new("many");
    let preview = preview();
    // Nearly as much as may be read of an index.
    let many: Vec<_> = (0..=ITEMS)
        .map(|n| zipped(format!("{:0>560}/{n}", ""), ""))
        .collect();
    for (name, count) in [("all.zip", ITEMS), ("more.zip", ITEMS + 1)] {
        let path = folder.file(name, zip(&many[..count as usize]));
        let began = Instant::now();
        let view = preview.show(path);
        println!("{count}: {:?}", began.elapsed());
        let names = names(&view);
        assert_eq!(names.len() as u64, ITEMS);
        assert!(names.last().unwrap().ends_with("/99999"));
        let State::Content(content) = &view.state else {
            unreachable!()
        };
        let is_cut = count > ITEMS;
        let records = content.parts.iter().flat_map(|part| Records::of(part));
        let marks: Vec<_> = records.filter(|r| matches!(r, Record::Mark(_))).collect();
        let expected: &[Record] = if is_cut {
            &[Record::Mark(Mark::Items)]
        } else {
            &[]
        };
        assert_eq!(marks, expected);
        assert_eq!(
            view.notes().len(),
            usize::from(is_cut),
            "{:?}",
            view.notes()
        );
    }
    // One name after the other, and nothing else, of more than there is room for.
    let long = "n".repeat(60_000);
    let many = vec![tarred("a", b'L', &long); 1_200];
    let path = folder.file("long.tar", tar(&many));
    let Reason::TooLarge { limit, .. } = failed(&preview.show(path)) else {
        panic!();
    };
    assert_eq!(limit, Limit::Memory(preview_archive::INDEX));
}

/// The largest index there may be, claimed to need all the memory there is to unpack it.
#[test]
fn an_index_of_a_7z_is_unpacked_within_the_memory_there_is() {
    let folder = Folder::new("index");
    let preview = preview();
    let many: Vec<_> = (0..ITEMS)
        .map(|n| seven(&format!("{:文>300}/{n}", ""), Some(1)))
        .collect();
    let mut index = seven_index(&many);
    // The rest of it is of no use, up to the last byte that is read.
    let end = index.split_off(index.len() - 2);
    let rest = preview_archive::INDEX as usize - index.len() - end.len() - 6;
    let filling = [&[0x19][..], &binary_number(rest), &vec![0; rest]].concat();
    index.extend(filling);
    index.extend(end);
    assert_eq!(index.len() as u64, preview_archive::INDEX);
    for more in [0, 1] {
        index.resize(index.len() + more, 0);
        let (coder, packed) = lzma(&index, u32::MAX);
        let sum = crc32fast::hash(&index);
        let bytes = packed_index(&coder, &packed, index.len() as u64, sum);
        let path = folder.file("large.7z", &bytes);
        let began = Instant::now();
        let view = preview.show(path);
        println!("{} bytes: {:?}", bytes.len(), began.elapsed());
        let names = names(&view);
        assert_eq!(names.len() as u64, ITEMS);
        assert!(names.last().unwrap().ends_with("文/99999"));
        assert_eq!(view.notes().len(), more, "{:?}", view.notes());
    }
    // Hardly anything, that would be 4 GB.
    let (coder, packed) = lzma(&vec![0; 100 << 20], u32::MAX);
    let bytes = packed_index(&coder, &packed, 4 << 30, 0);
    let began = Instant::now();
    let view = preview.show(folder.file("bomb.7z", &bytes));
    println!("a bomb of {} bytes: {:?}", bytes.len(), began.elapsed());
    assert_eq!(failed(&view), Reason::Damaged);
}

/// In five bytes, however small it is.
fn binary_number(n: usize) -> Vec<u8> {
    let mut number = vec![0xF0];
    number.extend((n as u32).to_le_bytes());
    number
}

#[test]
fn whatever_is_in_them_the_reader_goes_on() {
    let folder = Folder::new("damaged");
    let preview = preview();
    let whole = zip(&[zipped("a", "1"), zipped("b", "2")]);
    let sevens = seven_of(&seven_index(&[seven("a", Some(1)), seven("b", Some(2))]));
    let mut state = 1;
    for n in 0..200 {
        let is_zip = n % 2 == 0;
        let mut bytes = if is_zip { &whole } else { &sevens }.clone();
        for _ in 0..4 {
            let at = common::random(&mut state) % bytes.len();
            bytes[at] = common::random(&mut state) as u8;
        }
        let view =
            preview.show(folder.file(&format!("{n}.{}", if is_zip { "zip" } else { "7z" }), bytes));
        let is_fine = match &view.state {
            State::Content(_) => true,
            State::Card(_) => !matches!(why(&view), Why::Failed(Reason::Unreadable)),
            _ => false,
        };
        assert!(is_fine, "{:?}", brief(&view));
    }
    let view = preview.show(folder.file("a.zip", &whole));
    assert!(!content(&view).is_empty() && names(&view) == ["a", "b"]);
}

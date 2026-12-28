//! Archives that are as they should be, and those that are not, without a process.

use std::time::{Duration, Instant};

use safe_read::source::Fault;
use safe_read::worker::{Extent, Problem};
use safe_read::{Closed, Reason};

use crate::decoder::list;
use crate::list::{Format, Kind, Mark, Name, Packed, Record, Records, LAST, LONG};
use crate::tell::{Limits, LIMITS};
use crate::time::{Clock, Time};

#[path = "../tests/common/make.rs"]
mod make;
use make::*;

/// One that is listed, for as long as somebody looks at it.
#[derive(Clone, Debug, PartialEq)]
struct One {
    name: String,
    end: Option<String>,
    sure: bool,
    kind: Kind,
    size: Option<u64>,
    rough: bool,
    packed: Packed,
    time: Option<Time>,
    locked: bool,
    target: Option<String>,
}

#[derive(Debug)]
struct Seen {
    format: Option<Format>,
    all: Vec<One>,
    marks: Vec<Mark>,
    parts: usize,
    total: Option<u64>,
    came: Result<Extent, Problem>,
}

impl Seen {
    fn names(&self) -> Vec<&str> {
        self.all.iter().map(|one| one.name.as_str()).collect()
    }

    fn kinds(&self) -> Vec<Kind> {
        self.all.iter().map(|one| one.kind).collect()
    }

    fn sizes(&self) -> Vec<Option<u64>> {
        self.all.iter().map(|one| one.size).collect()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn see_so(name: &str, bytes: &[u8], limits: Limits) -> Seen {
    let mut parts: Vec<(Vec<u8>, u64, Option<u64>)> = Vec::new();
    let mut file = bytes;
    let mut to = |part: &[u8], shown, total| parts.push((part.to_vec(), shown, total));
    let came = list(&mut file, name, limits, &mut to);
    let mut seen = Seen {
        format: None,
        all: Vec::new(),
        marks: Vec::new(),
        parts: parts.len(),
        total: parts.last().and_then(|part| part.2),
        came,
    };
    for (part, shown, _) in &parts {
        for record in Records::of(part) {
            match record {
                Record::Head(head) => {
                    assert!(seen.format.is_none() && seen.all.is_empty());
                    assert_eq!(head.size, bytes.len() as u64);
                    seen.format = Some(head.format);
                }
                Record::Item(item) => seen.all.push(One {
                    name: text(item.name.bytes),
                    end: item.name.end.map(text),
                    sure: item.name.sure,
                    kind: item.kind,
                    size: item.size,
                    rough: item.rough,
                    packed: item.packed,
                    time: item.time,
                    locked: item.locked,
                    target: item.target.map(|name: Name| text(name.bytes)),
                }),
                Record::Reached(_) => {}
                Record::Mark(mark) => seen.marks.push(mark),
            }
        }
        assert_eq!(*shown, seen.all.len() as u64);
    }
    // What failed with nothing found is a card, and what did not says at least what it is.
    assert_eq!(seen.format.is_none(), parts.is_empty());
    assert!(!parts.is_empty() || seen.came.is_err());
    seen
}

fn see(name: &str, bytes: &[u8]) -> Seen {
    see_so(name, bytes, LIMITS)
}

fn failed(problem: Problem, seen: &Seen) {
    assert_eq!(seen.came, Err(problem));
    assert_eq!(seen.parts, 0);
}

const NOON: Clock = Clock {
    year: 2024,
    month: 5,
    day: 6,
    hour: 7,
    minute: 8,
    second: 10,
};
/// The same of the world's time.
const MOMENT: u64 = (1_714_979_290 + 11_644_473_600) * 10_000_000;

#[test]
fn a_zip_says_what_is_in_it() {
    let link = Zipped {
        how: (3, 0o120777 << 16),
        ..zipped("link", "../a")
    };
    let pipe = Zipped {
        how: (3, 0o010644 << 16),
        ..zipped("pipe", "")
    };
    let folder = Zipped {
        how: (0, 0x10),
        ..zipped("by its bit", "")
    };
    let locked = Zipped {
        flags: 1,
        ..zipped("secret.txt", "????????????")
    };
    let zip = zip(&[
        zipped("a/", ""),
        zipped("a/b.txt", "hello"),
        zipped("empty", ""),
        link,
        pipe,
        folder,
        locked,
    ]);
    let seen = see("a.zip", &zip);
    assert_eq!(seen.came, Ok(Extent::Whole));
    assert_eq!((seen.format, seen.total), (Some(Format::Zip), Some(7)));
    assert_eq!(seen.marks, []);
    let names = [
        "a/",
        "a/b.txt",
        "empty",
        "link",
        "pipe",
        "by its bit",
        "secret.txt",
    ];
    assert_eq!(seen.names(), names);
    use Kind::*;
    assert_eq!(
        seen.kinds(),
        [Folder, File, File, Link, Special, Folder, File]
    );
    let sizes = [None, Some(5), Some(0), None, None, None, Some(12)];
    assert_eq!(seen.sizes(), sizes);
    let one = &seen.all[1];
    assert_eq!(one.packed, Packed::Is(5));
    assert_eq!(one.time, Some(Time::Local(NOON)));
    assert!(!one.sure && !one.locked);
    let locked: Vec<_> = seen.all.iter().filter(|one| one.locked).collect();
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].name, "secret.txt");
    // Where it leads is a content, and that is not read.
    assert_eq!(seen.all[3].target, None);
}

#[test]
fn an_empty_one_is_no_damage() {
    for (name, bytes) in [
        ("a.zip", zip(&[])),
        ("a", zip(&[])),
        ("a.zip", large_zip(&[], None)),
        ("a.tar", tar(&[])),
        ("a.tar.gz", gz(&tar(&[]), None, 0)),
        ("a.tgz", gz(&tar(&[]), None, 0)),
    ] {
        let seen = see(name, &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole), "{name}");
        assert!(seen.all.is_empty() && seen.marks.is_empty(), "{seen:?}");
    }
}

#[test]
fn a_name_is_in_unicode_if_the_zip_says_so() {
    let raw = b"\xA4\xA4.txt";
    let marked = Zipped {
        flags: 0x800,
        ..zipped("中.txt", "")
    };
    let zip = zip(&[
        marked,
        zipped(raw, "").unicode(raw, "中.txt"),
        // Of another name, of none, and no Unicode.
        zipped(raw, "").unicode(b"other.txt", "錯.txt"),
        zipped(raw, "").extra(0x7075, &[1, 2, 3]),
        zipped(raw, "").extra(
            0x7075,
            &[&[1][..], &crc32fast::hash(raw).to_le_bytes(), raw].concat(),
        ),
        zipped(raw, ""),
    ]);
    let seen = see("a.zip", &zip);
    assert_eq!(seen.came, Ok(Extent::Whole));
    let sure: Vec<_> = seen.all.iter().map(|one| one.sure).collect();
    assert_eq!(sure, [true, true, false, false, false, false]);
    assert_eq!(seen.names()[..2], ["中.txt", "中.txt"]);
    assert_eq!(seen.names()[2..], vec![text(raw); 4]);
}

#[test]
fn the_best_time_a_zip_has_is_taken() {
    let unix = [&[1][..], &1_714_979_290_u32.to_le_bytes()].concat();
    let mut windows = vec![0, 0, 0, 0, 1, 0, 24, 0];
    windows.extend(MOMENT.to_le_bytes());
    windows.extend([0; 16]);
    let nobody = Zipped {
        time: (0, 0),
        ..zipped("a", "")
    };
    let nonsense = Zipped {
        time: (13 << 5, 0),
        ..zipped("a", "")
    };
    let mut none = windows.clone();
    none[8..16].fill(0);
    let zip = zip(&[
        zipped("a", "").extra(0x5455, &unix),
        zipped("a", "").extra(0x000A, &windows),
        zipped("a", "").extra(0x5855, &[[0; 4], unix[1..].try_into().unwrap()].concat()),
        zipped("a", "").extra(0x000A, &none),
        nobody,
        nonsense,
    ]);
    let world = Some(Time::World(MOMENT));
    let times: Vec<_> = see("a.zip", &zip).all.iter().map(|one| one.time).collect();
    let local = Some(Time::Local(NOON));
    assert_eq!(times, [world, world, world, local, None, None]);
}

#[test]
fn large_numbers_are_beside_the_entry() {
    const NO: u32 = u32::MAX;
    let large = |sizes: (u32, u32), all: &[u64]| {
        let bytes: Vec<u8> = all.iter().flat_map(|n| n.to_le_bytes()).collect();
        Zipped {
            sizes: Some(sizes),
            ..zipped("a", "").extra(1, &bytes)
        }
    };
    let entries = [
        large((NO, NO), &[5 << 32, 4 << 32]),
        large((NO, 7), &[4 << 32]),
        large((3, NO), &[5 << 32]),
        // Not there, and one that would be less than 0.
        large((NO, NO), &[]),
        large((3, NO), &[u64::MAX]),
    ];
    for bytes in [zip(&entries), large_zip(&entries, None)] {
        let seen = see("a.zip", &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!(
            seen.sizes(),
            [Some(5 << 32), Some(7), Some(5 << 32), None, None]
        );
        let packed: Vec<_> = seen.all.iter().map(|one| one.packed).collect();
        let is = Packed::Is;
        assert_eq!(
            packed,
            [is(4 << 32), is(4 << 32), is(3), Packed::Unknown, is(3)]
        );
        assert!(seen.marks.is_empty());
    }
}

#[test]
fn a_count_that_is_wrong_is_doubted() {
    let entries = vec![zipped("a", ""); 3];
    let (body, from, size) = body(&entries);
    let with = |count, note: &[u8], more: &[u8]| {
        let mut end = end(count, size, from, (0, 0));
        end[20..22].copy_from_slice(&two(note.len()));
        [&body, &end, more].concat()
    };
    for (count, note, more, marks) in [
        (3, &b""[..], &b""[..], &[][..]),
        (3, b"PK\x05\x06 in a note", b"PK\x05\x06 in a note", &[]),
        (2, b"", b"", &[Mark::Doubtful]),
        (9, b"", b"", &[Mark::Doubtful]),
        // Something behind it, and a note that is cut.
        (3, b"", b"more", &[]),
        (3, b"a note", b"a no", &[Mark::Doubtful]),
    ] {
        let seen = see("a.zip", &with(count, note, more));
        assert_eq!(seen.came, Ok(Extent::Whole), "{count}");
        assert_eq!((seen.all.len(), &*seen.marks), (3, marks), "{count}");
    }
    // The note may be the end of another one, with nothing in it or cut from somewhere.
    for note in [end(0, 0, 0, (0, 0)), end(1, 60, 5, (0, 0))] {
        for front in [&b""[..], b"MZ and so on"] {
            if !front.is_empty() && note[12] != 0 {
                continue;
            }
            let seen = see("a.zip", &[front, &with(3, &note, &note)].concat());
            assert_eq!(seen.came, Ok(Extent::Whole));
            assert_eq!((seen.all.len(), seen.marks.len()), (3, 0));
        }
    }
    // What is in front of one with nothing in it may look like an end that goes on to the last byte, and so may a note that
    // says that it is of another part.
    let front = [b"MZ".to_vec(), vec![7; 44], end(1, 46, 0, (0, 0))].concat();
    let mut front = [front, zip(&[])].concat();
    front[46 + 20] = 22;
    let seen = see("a.zip", &front);
    assert_eq!(seen.came, Ok(Extent::Whole));
    assert_eq!((seen.all.len(), seen.marks.len()), (0, 0));
    // The same with an index too short to be one, and with one that is right in its place.
    let front = [&b"MZPK\x01\x02"[..], &end(1, 4, 2, (0, 0))].concat();
    let mut short = [&front[..], &end(0, 0, 28, (0, 0))].concat();
    short[6 + 20] = 22;
    let mut noted = [end(0, 0, 0, (0, 0)), end(0, 0, 0, (1, 0))].concat();
    noted[20] = 22;
    for bytes in [short, noted] {
        let seen = see("a.zip", &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!((seen.all.len(), seen.marks.len()), (0, 0));
    }
    // The last one says rightly where it is, and has nothing in it.
    let there = with(3, b"", b"").len();
    for note in [
        end(1, 60, 5, (3, 2)),
        end(9, 9_999, 9_999, (0, 0)),
        end(0, 0, there, (0, 0)),
    ] {
        let seen = see("a.zip", &with(3, &note, &note));
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!((seen.all.len(), seen.marks.len()), (3, 0));
    }
    // More than two bytes can count, as some write without ZIP64.
    let many = vec![zipped("a", ""); 65_536 + 5];
    let seen = see("a.zip", &zip(&many));
    assert_eq!(seen.came, Ok(Extent::Whole));
    assert_eq!((seen.all.len(), seen.marks.len()), (many.len(), 0));
}

#[test]
fn a_zip_in_parts() {
    let (body, from, size) = body(&[zipped("a", "first"), zipped("b", "second")]);
    let whole = zip(&[zipped("a", "first"), zipped("b", "second")]);
    // The last one, with all of the index: numbered, or only cut in pieces.
    let numbered = [&body[from..], &end(2, size, 0, (3, 3))].concat();
    for last in [numbered, whole[from - 3..].to_vec()] {
        let seen = see("a.zip", &last);
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!(
            (seen.names(), &*seen.marks),
            (vec!["a", "b"], &[Mark::Scattered][..])
        );
    }
    let parts = Problem::Closed(Closed::Parts);
    // The index begins in the one before.
    failed(
        parts,
        &see(
            "a.zip",
            &[&body[from + 9..], &end(2, size, from, (3, 2))].concat(),
        ),
    );
    failed(parts, &see("a.zip", &whole[from + 9..]));
    // The first one, by what is in front of it.
    failed(
        parts,
        &see("a.zip", &[b"PK\x07\x08", &body[..from]].concat()),
    );
    // Nobody can tell that this is one.
    failed(Problem::Damaged, &see("a.zip", &body[..from]));
}

#[test]
fn a_locked_index_is_no_damage() {
    let mut zip = large_zip(&[zipped("a", "first")], Some(0x6610));
    let at = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    zip[at..at + 40].fill(0xA5);
    failed(Problem::Closed(Closed::Locked), &see("a.zip", &zip));
}

#[test]
fn what_another_archive_says_is_not_said_of_this_one() {
    let inner = zip(&[zipped("inner", "")]);
    let outer = zip(&[zipped("outer.zip", &inner), zipped("more", "more")]);
    assert_eq!(see("a.zip", &outer).names(), ["outer.zip", "more"]);
    // The end is missing, of which the one within has its own.
    let at = outer.windows(inner.len()).position(|w| w == inner).unwrap();
    for end in [at + inner.len(), at + inner.len() + 10] {
        failed(Problem::Damaged, &see("a.zip", &outer[..end]));
    }
    // With a program in front it is the same as without.
    let program = [b"MZ and so on", &*outer].concat();
    let seen = see("a.zip", &program);
    assert_eq!(
        (seen.names(), seen.marks.len()),
        (vec!["outer.zip", "more"], 0)
    );
}

#[test]
fn a_tar_says_what_is_in_it() {
    let link = |kind, target: &[u8]| header(b"link", kind, &octal(0), target).to_vec();
    let entries = [
        tarred("a/", b'5', ""),
        tarred("a/b.txt", b'0', "hello"),
        tarred("old", 0, "x".repeat(512)),
        tarred("old folder/", 0, ""),
        link(b'2', b"/etc/passwd"),
        link(b'1', b"a/b.txt"),
        tarred("pipe", b'6', ""),
        tarred("nobody knows", b'Z', "abc"),
        tarred("volume", b'V', ""),
    ];
    use Kind::*;
    let kinds = [Folder, File, File, Folder, Link, Link, Special, File];
    let sizes = [None, Some(5), Some(512), None, None, None, None, Some(3)];
    for (name, format, bytes) in [
        ("a.tar", Format::Tar, tar(&entries)),
        ("a.TAR.GZ", Format::TarGz, gz(&tar(&entries), None, 0)),
        ("a.tgz", Format::TarGz, gz(&tar(&entries), None, 0)),
        ("a.gz", Format::TarGz, gz(&tar(&entries), Some(b"a.tar"), 0)),
    ] {
        let seen = see(name, &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole), "{name}");
        assert_eq!((seen.format, seen.marks.len()), (Some(format), 0));
        assert_eq!(seen.kinds(), kinds);
        assert_eq!(seen.sizes(), sizes);
        assert_eq!(seen.all[1].time, Some(Time::World(MOMENT)));
        assert!(seen
            .all
            .iter()
            .all(|one| one.packed == Packed::Never && !one.sure));
        let targets: Vec<_> = seen
            .all
            .iter()
            .filter_map(|one| one.target.as_deref())
            .collect();
        assert_eq!(targets, ["/etc/passwd", "a/b.txt"]);
    }
}

#[test]
fn a_tar_says_more_before_a_header() {
    let long = "長".repeat(100) + ".txt";
    let records = |all: &[(&str, &[u8])]| -> Vec<u8> {
        all.iter()
            .flat_map(|(word, value)| record(word, value))
            .collect()
    };
    let more = |kind, all: &[(&str, &[u8])]| tarred("more", kind, records(all));
    let mut holes = header(b"holes", b'S', &octal(512), b"");
    holes[482] = 1;
    holes[483..495].copy_from_slice(&octal(9_999));
    let mut next = [0; 512];
    next[504] = 1;
    let holes = [&sum(holes)[..], &next, &[0; 512], &[7; 512]].concat();
    let split = {
        let mut block = header(b"end.txt", b'0', &octal(0), b"");
        block[345..350].copy_from_slice(b"a/b/c");
        sum(block).to_vec()
    };
    let linked = [&header(b"hard", b'1', &octal(5_000), b"a")[..]].concat();
    let bytes = tar(&[
        more(b'g', &[("mtime", b"0"), ("comment", b"x")]),
        more(
            b'x',
            &[
                ("path", long.as_bytes()),
                ("size", b"5"),
                ("mtime", b"-1.5"),
            ],
        ),
        tarred("short", b'0', "hello"),
        more(b'x', &[("path", b"\xA4\xA4"), ("hdrcharset", b"BINARY")]),
        tarred("short", b'0', ""),
        // In no encoding, though it should be in one.
        more(b'x', &[("path", b"\xA4\xA4")]),
        tarred("short", b'0', ""),
        more(
            b'x',
            &[
                ("GNU.sparse.name", b"real"),
                ("path", b"GNUSparseFile.0/real"),
                ("GNU.sparse.realsize", b"123456"),
            ],
        ),
        tarred("short", b'0', "abc"),
        tarred("././@LongLink", b'L', [long.as_bytes(), b"\0"].concat()),
        tarred("././@LongLink", b'K', b"far away\0"),
        header(b"link", b'2', &octal(0), b"far").to_vec(),
        holes,
        split,
        // It says how large the other one is, and nothing of it is there.
        linked,
        tarred("last", b'0', "x"),
    ]);
    let seen = see("a.tar", &bytes);
    assert_eq!(seen.came, Ok(Extent::Whole), "{seen:?}");
    assert_eq!(seen.marks, []);
    let bad = text(b"\xA4\xA4");
    let names = [
        &*long,
        &bad,
        &bad,
        "real",
        &long,
        "holes",
        "a/b/c/end.txt",
        "hard",
        "last",
    ];
    assert_eq!(seen.names(), names);
    let sure: Vec<_> = seen.all.iter().map(|one| one.sure).collect();
    assert_eq!(
        sure,
        [true, false, false, true, false, false, false, false, false]
    );
    let at = |n: usize| seen.all[n].clone();
    assert_eq!((at(0).size, at(3).size), (Some(5), Some(123_456)));
    assert_eq!((at(5).size, at(7).size), (Some(9_999), None));
    assert_eq!(at(4).target.as_deref(), Some("far away"));
    // A second and a half before 1970, and what is said of all.
    let zero = 11_644_473_600 * 10_000_000;
    assert_eq!(at(0).time, Some(Time::World(zero - 20_000_000)));
    assert_eq!(at(8).time, Some(Time::World(zero)));
}

#[test]
fn what_is_said_of_all_is_no_name_and_no_size() {
    let all = [
        record("path", "same"),
        record("linkpath", "there"),
        record("size", "9999"),
        record("GNU.sparse.name", "holes"),
        record("GNU.sparse.realsize", "77"),
        record("mtime", "0"),
    ];
    let bytes = tar(&[
        tarred("all", b'g', all.concat()),
        tarred("a", b'0', "x"),
        tarred("b", b'0', ""),
        header(b"link", b'2', &octal(0), b"to").to_vec(),
    ]);
    let seen = see("a.tar", &bytes);
    assert_eq!(seen.came, Ok(Extent::Whole));
    assert_eq!(seen.names(), ["a", "b", "link"]);
    assert_eq!(seen.sizes(), [Some(1), Some(0), None]);
    assert_eq!(seen.all[2].target.as_deref(), Some("to"));
    let zero = Some(Time::World(11_644_473_600 * 10_000_000));
    assert!(seen.all.iter().all(|one| one.time == zero));
}

#[test]
fn a_link_may_have_a_content_if_it_says_so() {
    // Its content looks like the end.
    let content = [0; 1_500];
    let bytes = tar(&[
        tarred("more", b'x', record("size", "1500")),
        tarred("link", b'1', content),
        tarred("last", b'0', ""),
    ]);
    let seen = see("a.tar", &bytes);
    assert_eq!((seen.came, seen.marks.len()), (Ok(Extent::Whole), 0));
    assert_eq!(seen.names(), ["link", "last"]);
}

#[test]
fn numbers_that_are_none_harm_no_other() {
    let of = |size: &[u8; 12]| header(b"a", b'0', size, b"").to_vec();
    let bytes = tar(&[
        of(&binary(-5)),
        of(b"what is it?\0"),
        of(&[0; 12]),
        of(b"  0000000000"),
        tarred("last", b'0', "x"),
    ]);
    let seen = see("a.tar", &bytes);
    assert_eq!(seen.came, Ok(Extent::Whole));
    assert_eq!(seen.sizes(), [None, None, None, Some(0), Some(1)]);
    // The rest of this one is not there, however much that is.
    for size in [binary(i64::MAX), binary(1 << 40), octal(2_000)] {
        let bytes = [of(&size), vec![0; 1_024]].concat();
        for (name, bytes) in [("a.tar", bytes.clone()), ("a.tgz", gz(&bytes, None, 0))] {
            let seen = see(name, &bytes);
            assert_eq!(seen.came, Err(Problem::Damaged));
            assert_eq!(seen.names(), ["a"]);
            assert!(seen.sizes()[0].is_some());
        }
    }
}

#[test]
fn a_tar_without_an_end_is_doubted() {
    let one = tarred("a", b'0', "x");
    let seen = see("a.tar", &one);
    assert_eq!(
        (seen.came, &*seen.marks),
        (Ok(Extent::Whole), &[Mark::Doubtful][..])
    );
    // One empty block is enough, and not enough to end it.
    let block = vec![0; 512];
    let seen = see("a.tar", &[&*one, &block].concat());
    assert_eq!((seen.came, seen.marks.len()), (Ok(Extent::Whole), 0));
    let seen = see(
        "a.tar",
        &[&*one, &block, &tar(std::slice::from_ref(&one))].concat(),
    );
    assert_eq!((seen.all.len(), seen.marks.len()), (2, 0));
    // What fills the last block is missing, and the last bytes of it.
    let seen = see("a.tar", &one[..513]);
    assert_eq!(
        (seen.came, &*seen.marks),
        (Ok(Extent::Whole), &[Mark::Doubtful][..])
    );
    assert_eq!(see("a.tar", &one[..512]).came, Err(Problem::Damaged));
    // The rest of a file from another part.
    let seen = see("a.tar", &tar(&[tarred("a", b'M', "x")]));
    assert_eq!(seen.marks, [Mark::Scattered]);
}

#[test]
fn one_file_alone_is_known_by_its_first_bytes() {
    let content = b"nothing in here is a header".repeat(9_000);
    for (name, bytes, inner, time) in [
        ("notes.txt.gz", gz(&content, None, 0), "notes.txt", None),
        (
            "b.gz",
            gz(&content, Some(b"\xA4\xA4.log"), 1_714_979_290),
            "\u{FFFD}\u{FFFD}.log",
            Some(MOMENT),
        ),
        ("b.gz", gz(b"", None, 0), "b", None),
        ("b.gz", gz(&[0; 4_096], None, 0), "b", None),
    ] {
        let seen = see(name, &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!((seen.format, seen.all.len()), (Some(Format::Gz), 1));
        let one = &seen.all[0];
        assert_eq!(one.name, inner);
        assert_eq!(one.sure, inner != "\u{FFFD}\u{FFFD}.log");
        assert_eq!(one.packed, Packed::Is(bytes.len() as u64));
        assert_eq!(one.time, time.map(Time::World));
    }
    let seen = see("a.gz", &gz(&content, None, 0));
    assert_eq!(seen.sizes(), [Some(content.len() as u64)]);
    // Several, one behind the other, are one file. All of it is known, or that nobody knows.
    let two = |one: &[u8], other: &[u8]| [gz(one, None, 0), gz(other, None, 0)].concat();
    let begin = 64 << 10;
    for (bytes, size, rough) in [
        (two(b"abc", b"de"), Some(5), false),
        (
            gz(&content[..begin - 1], None, 0),
            Some(begin as u64 - 1),
            false,
        ),
        (gz(&content[..begin], None, 0), Some(begin as u64), true),
        (two(&content, b"de"), None, true),
        (gz(&content, None, 0), Some(content.len() as u64), true),
    ] {
        let seen = see("a.gz", &bytes);
        assert_eq!(seen.came, Ok(Extent::Whole));
        assert_eq!((seen.sizes()[0], seen.all[0].rough), (size, rough));
    }
    // There is nothing in it, and no end of a TAR either.
    for name in ["a.tgz", "a.tar.gz"] {
        failed(Problem::Damaged, &see(name, &gz(b"", None, 0)));
        failed(Problem::Damaged, &see(name, &gz(&[0; 511], None, 0)));
        assert_eq!(see(name, &gz(&[0; 512], None, 0)).came, Ok(Extent::Whole));
    }
    // It says that there is a TAR in it.
    failed(Problem::Damaged, &see("a.tar.gz", &gz(&content, None, 0)));
    failed(Problem::Damaged, &see("a.gz", b"no gzip"));
    failed(
        Problem::Damaged,
        &see("a.gz", b"\x1F\x8B\x08\xE0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"),
    );
    // What is packed is broken, and the file is one still.
    let mut broken = gz(&content, Some(b"a.txt"), 0);
    broken[16..60].fill(0xFF);
    let seen = see("a.gz", &broken);
    assert_eq!(
        (seen.came, seen.names()),
        (Err(Problem::Damaged), vec!["a.txt"])
    );
}

#[test]
fn there_is_an_end_to_how_many_there_are() {
    let limits = Limits {
        items: 100,
        ..LIMITS
    };
    for count in [100, 101] {
        let names: Vec<_> = (0..count).map(|n| format!("{n}")).collect();
        let zip = zip(&names.iter().map(|n| zipped(n, "")).collect::<Vec<_>>());
        let tar = tar(&names
            .iter()
            .map(|n| tarred(n, b'0', ""))
            .collect::<Vec<_>>());
        let gz = gz(&tar, None, 0);
        for (name, bytes) in [("a.zip", zip), ("a.tar", tar), ("a.tgz", gz)] {
            let seen = see_so(name, &bytes, limits);
            assert_eq!(seen.all.len(), 100);
            let (came, marks) = if count == 100 {
                (Extent::Whole, vec![])
            } else {
                (Extent::Part, vec![Mark::Items])
            };
            assert_eq!((seen.came, seen.marks), (Ok(came), marks), "{name} {count}");
        }
    }
}

#[test]
fn there_is_an_end_to_an_index() {
    // Of a ZIP all of it: 46 bytes for each, and its name.
    let zip = zip(&vec![zipped("abcd", "content"); 10]);
    for (index, listed) in [(500, 10), (499, 9), (50, 1)] {
        let seen = see_so("a.zip", &zip, Limits { index, ..LIMITS });
        assert_eq!(seen.all.len(), listed);
        assert_eq!(seen.came == Ok(Extent::Whole), listed == 10);
        assert_eq!(seen.marks.contains(&Mark::Index), listed != 10);
    }
    let seen = see_so(
        "a.zip",
        &zip,
        Limits {
            index: 49,
            ..LIMITS
        },
    );
    failed(Problem::TooMuchMemory(crate::INDEX), &seen);
    // Of a TAR only what is written of names, and not the headers.
    let tar = tar(&vec![tarred("abcd", b'0', "content"); 10]);
    for (index, listed) in [(40, 10), (39, 9)] {
        let seen = see_so("a.tar", &tar, Limits { index, ..LIMITS });
        assert_eq!(seen.all.len(), listed);
    }
}

#[test]
fn what_is_said_before_a_header_is_read_no_further_than_there_is_room() {
    let limits = Limits {
        index: 1 << 20,
        ..LIMITS
    };
    let claims = |kind, size: i64| header(b"more", kind, &binary(size), b"").to_vec();
    for kind in *b"xgLK" {
        for size in [1 << 40, i64::MAX] {
            // It is not there: nothing is held for it.
            let began = Instant::now();
            let bytes = [tarred("a", b'0', ""), claims(kind, size), vec![b'1'; 4_096]].concat();
            let seen = see_so("a.tar", &bytes, limits);
            assert_eq!(
                (seen.came, seen.names()),
                (Err(Problem::Damaged), vec!["a"])
            );
            // It is there, more than may be read.
            let bytes = [
                tarred("a", b'0', ""),
                claims(kind, size),
                vec![b'1'; 2 << 20],
            ]
            .concat();
            for (name, bytes) in [("a.tar", bytes.clone()), ("a.tgz", gz(&bytes, None, 0))] {
                let seen = see_so(name, &bytes, limits);
                assert_eq!(seen.came, Ok(Extent::Part), "{}", char::from(kind));
                assert_eq!(seen.marks.last(), Some(&Mark::Index));
                // With nothing before it there is nothing to show.
                let bytes = &[claims(kind, size), vec![b'1'; 2 << 20]].concat();
                if name == "a.tar" {
                    let seen = see_so(name, bytes, limits);
                    failed(Problem::TooMuchMemory(crate::INDEX), &seen);
                }
            }
            assert!(began.elapsed() < Duration::from_secs(2));
        }
    }
    // Records that are none are left out, and the file is there with the name it has.
    for records in [
        &b"what"[..],
        b"0 path=x\n",
        b"3 path=x\n",
        b"99 path=x\n",
        b"99999999999999999999 path=x\n",
        b"9 path",
        b"5 abc",
    ] {
        let bytes = tar(&[tarred("more", b'x', records), tarred("a", b'0', "")]);
        let seen = see("a.tar", &bytes);
        assert_eq!(
            (seen.came, seen.names()),
            (Ok(Extent::Whole), vec!["a"]),
            "{}",
            text(records)
        );
    }
}

#[test]
fn a_long_name_is_cut_and_its_end_is_there() {
    let long = "a/".repeat(LONG) + "real.exe";
    let bytes = tar(&[
        tarred("more", b'x', record("path", &long)),
        tarred("a", b'0', ""),
        tarred("more", b'L', [long.as_bytes(), &[0; 700]].concat()),
        tarred("a", b'0', ""),
    ]);
    let mut seen = see("a.tar", &bytes).all;
    seen.extend(see("a.zip", &zip(&[zipped(&long, "")])).all);
    assert_eq!(seen.len(), 3);
    for one in seen {
        assert_eq!(one.name, long[..LONG]);
        assert_eq!(one.end.unwrap(), long[long.len() - LAST..]);
    }
    // By one letter only, or by so many that they come in several pieces.
    for more in [0, 1, LAST - 1, LAST, LAST + 1, 5_000, 9_000] {
        let long: String = ('a'..='z').cycle().take(LONG + more).collect();
        let bytes = tar(&[tarred("more", b'L', &long), tarred("a", b'0', "")]);
        let one = &see("a.tar", &bytes).all[0];
        assert_eq!(one.name, long[..LONG]);
        let end = (more > 0).then(|| long[long.len() - LAST..].to_owned());
        assert_eq!(one.end, end, "{more}");
    }
}

#[test]
fn there_is_an_end_to_what_is_unpacked() {
    let content = vec![0; 100_000];
    let bytes = tar(&[
        tarred("a", b'0', "x"),
        tarred("b", b'0', &content),
        tarred("c", b'0', ""),
    ]);
    let packed = gz(&bytes, None, 0);
    let whole = bytes.len() as u64;
    for (unpacked, came, names) in [
        (whole, Extent::Whole, &["a", "b", "c"][..]),
        (50_000, Extent::Part, &["a", "b"]),
        (1_024, Extent::Part, &["a"]),
        (512, Extent::Part, &["a"]),
    ] {
        let seen = see_so("a.tgz", &packed, Limits { unpacked, ..LIMITS });
        assert_eq!(
            (seen.came, seen.names()),
            (Ok(came), names.to_vec()),
            "{unpacked}"
        );
        let marks = if came == Extent::Whole {
            vec![]
        } else {
            vec![Mark::Unpacked]
        };
        assert_eq!(seen.marks, marks);
    }
    // It is not the memory there is that was too little.
    let unreadable = Problem::Reading(Fault::Failed(Reason::Unreadable));
    let late = Duration::ZERO;
    let seen = see_so("a.tgz", &packed, Limits { late, ..LIMITS });
    failed(unreadable, &seen);
    let label = header(b"label", b'V', &octal(1 << 20), b"").to_vec();
    let packed = gz(&[label, vec![0; 1 << 20]].concat(), None, 0);
    let limits = Limits {
        unpacked: 50_000,
        ..LIMITS
    };
    failed(unreadable, &see_so("a.tgz", &packed, limits));
}

/// The same numbers every time.
/// <https://en.wikipedia.org/wiki/Xorshift>
fn dice(state: &mut u32, below: usize) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state as usize % below
}

/// One of each, with something of everything in it.
fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let entries: Vec<_> = (0..12)
        .map(|n| {
            let name = format!("folder/{n}.txt");
            let entry = zipped(&name, "content".repeat(n));
            entry
                .unicode(name.as_bytes(), &name)
                .extra(0x5455, &[1, 1, 2, 3, 4])
        })
        .collect();
    let tar = tar(&[
        tarred(
            "more",
            b'x',
            [record("path", "long"), record("size", "7")].concat(),
        ),
        tarred("a", b'0', "content"),
        tarred("more", b'L', "long\0"),
        tarred("a", b'0', "x".repeat(600)),
        header(b"link", b'2', &octal(0), b"to").to_vec(),
        tarred("last", b'0', ""),
    ]);
    vec![
        ("a.zip", zip(&entries)),
        ("a.zip", large_zip(&entries, None)),
        ("a.tgz", gz(&tar, None, 0)),
        ("a.gz", gz(b"one file", Some(b"name"), 1)),
        ("a.tar", tar),
    ]
}

#[test]
fn cut_anywhere_it_comes_to_something() {
    for (name, bytes) in samples() {
        let whole = see(name, &bytes);
        assert_eq!(
            (whole.came, whole.marks.len()),
            (Ok(Extent::Whole), 0),
            "{name}"
        );
        for end in 0..bytes.len() {
            let seen = see(name, &bytes[..end]);
            assert!(whole.names().starts_with(&seen.names()), "{name} {end}");
            // What is missing is said, unless it is only what comes behind the last one.
            let is_said = seen.came != Ok(Extent::Whole) || !seen.marks.is_empty();
            assert!(is_said || seen.all.len() == whole.all.len(), "{name} {end}");
            if name.ends_with(".zip") {
                failed(Problem::Damaged, &seen);
            }
        }
    }
}

#[test]
fn broken_anywhere_it_comes_to_something() {
    let mut state = 0x9E37_79B9;
    let limits = Limits {
        unpacked: 8 << 20,
        ..LIMITS
    };
    for (name, bytes) in samples() {
        for _ in 0..20_000 {
            let mut broken = bytes.clone();
            for _ in 0..=dice(&mut state, 4) {
                let at = dice(&mut state, broken.len());
                broken[at] =
                    [0, 1, 0x7F, 0x80, 0xFF, dice(&mut state, 256) as u8][dice(&mut state, 6)];
            }
            see_so(name, &broken, limits);
        }
        for _ in 0..2_000 {
            let noise: Vec<u8> = (0..700).map(|_| dice(&mut state, 256) as u8).collect();
            failed(Problem::Damaged, &see(name, &noise));
        }
    }
}

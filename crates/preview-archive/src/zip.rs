//! The index of a ZIP, which is at its end. Nothing else of the file is read.
//! <https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT>

use safe_read::worker::Problem;
use safe_read::Closed;

use crate::feed::{Feed, File, Part};
use crate::list::{Item, Kind, Mark, Name, Packed};
use crate::tell::{Stop, Tell, DAMAGED};
use crate::time::Time;

const ENTRY: &[u8] = b"PK\x01\x02";
const FILE: &[u8] = b"PK\x03\x04";
const END: &[u8] = b"PK\x05\x06";
const LARGE: &[u8] = b"PK\x06\x06";
const TO_LARGE: &[u8] = b"PK\x06\x07";
/// Before the first file of one in several parts.
const SPANS: &[u8] = b"PK\x07\x08";

/// How long these are without what may be of any length.
const LONG_ENTRY: usize = 46;
const LONG_END: usize = 22;
const LONG_LARGE: usize = 56;
const LONG_TO_LARGE: usize = 20;

fn two(bytes: &[u8], at: usize) -> u16 {
    let of = bytes.get(at..).and_then(<[u8]>::first_chunk);
    of.map_or(0, |b| u16::from_le_bytes(*b))
}

fn four(bytes: &[u8], at: usize) -> u32 {
    let of = bytes.get(at..).and_then(<[u8]>::first_chunk);
    of.map_or(0, |b| u32::from_le_bytes(*b))
}

fn eight(bytes: &[u8], at: usize) -> u64 {
    let of = bytes.get(at..).and_then(<[u8]>::first_chunk);
    of.map_or(0, |b| u64::from_le_bytes(*b))
}

/// Where the index is, as the end of the file says.
#[derive(Clone, Copy, Debug, Default)]
struct End {
    /// Where the index ends.
    at: u64,
    /// The number of this part, and of the one the index begins in.
    part: u32,
    begins_in: u32,
    count: u64,
    size: u64,
    /// Where it begins, counted from where the archive does.
    from: u64,
    /// The count is not cut to two bytes.
    large: bool,
    locked: bool,
    /// The file ends too early, though behind the index.
    cut: bool,
}

pub(crate) fn list(file: &mut impl File, tell: &mut Tell) -> Result<(), Stop> {
    let size = file.size();
    let Some(end) = find_end(file, size)? else {
        let mut first = [0; 4];
        let read = file.read_at(0, &mut first)?;
        let spans = &first[..read] == SPANS;
        return Err(if spans { Closed::Parts.into() } else { DAMAGED });
    };
    if end.begins_in != end.part {
        return Err(Closed::Parts.into());
    }
    if end.locked {
        return Err(Closed::Locked.into());
    }
    let Some(begin) = end.at.checked_sub(end.size) else {
        // It would begin before this file does.
        let elsewhere = end.from.checked_add(end.size) > Some(end.at);
        return Err(if elsewhere {
            Closed::Parts.into()
        } else {
            DAMAGED
        });
    };
    // Something before it is missing: the parts it was cut in were given no numbers.
    if begin < end.from || end.part > 0 {
        tell.mark(Mark::Scattered);
    }
    if end.cut {
        tell.mark(Mark::Doubtful);
    }
    tell.total = Some(end.count).filter(|n| n.saturating_mul(LONG_ENTRY as u64) <= end.size);
    let part = Part {
        file,
        at: begin,
        end: end.at,
    };
    let found = entries(&mut Feed::new(part), end.size, tell);
    if found.is_ok() {
        let is_same = if end.large {
            tell.count == end.count
        } else {
            tell.count & 0xFFFF == end.count
        };
        if !is_same {
            tell.mark(Mark::Doubtful);
        }
    }
    found
}

fn entries<F: File>(feed: &mut Feed<Part<F>>, size: u64, tell: &mut Tell) -> Result<(), Stop> {
    let mut left = size;
    while left > 0 {
        let head = feed.peek(LONG_ENTRY, tell)?;
        // Behind the last one there may be a signature.
        if tell.count > 0 && head.starts_with(b"PK\x05\x05") {
            return Ok(());
        }
        if head.len() < LONG_ENTRY || !head.starts_with(ENTRY) {
            return Err(DAMAGED);
        }
        let long = [28, 30, 32].map(|at| usize::from(two(head, at)));
        let whole = LONG_ENTRY + long.iter().sum::<usize>();
        if whole as u64 > left {
            return Err(DAMAGED);
        }
        tell.charge(whole)?;
        let entry = feed.peek(whole, tell)?;
        if entry.len() < whole {
            return Err(DAMAGED);
        }
        let (name, rest) = entry[LONG_ENTRY..].split_at(long[0]);
        let item = item(&entry[..LONG_ENTRY], name, &rest[..long[1]]);
        tell.item(&item)?;
        feed.skip(whole as u64, tell)?;
        left -= whole as u64;
    }
    Ok(())
}

fn item<'a>(entry: &[u8], raw: &'a [u8], extra: &'a [u8]) -> Item<'a> {
    let flags = two(entry, 8);
    let more = Extra::of(entry, raw, extra);
    let name = Name::new(raw, flags & 0x800 != 0);
    let kind = kind(entry, raw);
    // What is as large as can be written there is said to be written elsewhere, or not known.
    let size = |short: u32, long: Option<u64>| {
        let size = if short == u32::MAX {
            long
        } else {
            Some(short.into())
        };
        // As a number that may be less than 0 it would be.
        size.filter(|size| i64::try_from(*size).is_ok())
    };
    let packed = size(four(entry, 20), more.packed);
    Item {
        name: more.name.filter(|_| !name.sure).unwrap_or(name),
        kind,
        size: size(four(entry, 24), more.size).filter(|_| kind == Kind::File),
        rough: false,
        packed: packed.map_or(Packed::Unknown, Packed::Is),
        time: more
            .windows
            .or(more.unix)
            .or_else(|| Time::of_dos(two(entry, 14), two(entry, 12))),
        locked: flags & 1 != 0,
        target: None,
    }
}

fn kind(entry: &[u8], name: &[u8]) -> Kind {
    let (by, how) = (entry[5], four(entry, 38));
    // Of a system that has these numbers, Unix and macOS.
    let unix = if matches!(by, 3 | 19) { how >> 28 } else { 0 };
    // <https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/sys_stat.h.html>
    match unix {
        0o12 => Kind::Link,
        0o04 => Kind::Folder,
        0o01 | 0o02 | 0o06 | 0o14 => Kind::Special,
        _ if name.ends_with(b"/") => Kind::Folder,
        // FAT, NTFS and VFAT have a bit for it.
        _ if matches!(by, 0 | 10 | 14) && how & 0x10 != 0 => Kind::Folder,
        _ => Kind::File,
    }
}

/// What is written of a file besides, as far as it can be relied on.
#[derive(Default)]
struct Extra<'a> {
    size: Option<u64>,
    packed: Option<u64>,
    name: Option<Name<'a>>,
    windows: Option<Time>,
    unix: Option<Time>,
}

impl<'a> Extra<'a> {
    fn of(entry: &[u8], raw: &[u8], mut left: &'a [u8]) -> Extra<'a> {
        let mut all = Extra::default();
        while let Some((head, rest)) = left.split_first_chunk::<4>() {
            // One that is longer than there is room for says nothing.
            let Some((of, rest)) = rest.split_at_checked(two(head, 2).into()) else {
                break;
            };
            left = rest;
            match two(head, 0) {
                // Only what has no room in the entry is there, in this order.
                0x0001 => {
                    let mut numbers = of.as_chunks::<8>().0.iter().map(|n| u64::from_le_bytes(*n));
                    if four(entry, 24) == u32::MAX {
                        all.size = numbers.next();
                    }
                    if four(entry, 20) == u32::MAX {
                        all.packed = numbers.next();
                    }
                }
                // The name in Unicode, if it is of this name: whoever gave the file another one may not have known of it.
                0x7075 if of.len() > 5 && of[0] == 1 && four(of, 1) == crc32fast::hash(raw) => {
                    all.name = std::str::from_utf8(&of[5..])
                        .ok()
                        .map(|name| Name::new(name.as_bytes(), true));
                }
                0x5455 if of.len() >= 5 && of[0] & 1 != 0 => {
                    all.unix = Time::of_unix((four(of, 1) as i32).into());
                }
                0x5855 if of.len() >= 8 && all.unix.is_none() => {
                    all.unix = Time::of_unix((four(of, 4) as i32).into());
                }
                0x000A if of.len() >= 32 && two(of, 4) == 1 && two(of, 6) >= 24 => {
                    all.windows = Time::of_windows(eight(of, 8));
                }
                _ => {}
            }
        }
        all
    }
}

impl End {
    /// Something is in front of the archive. An archive itself is no such thing: then this is the end of one within that, be
    /// it in a file or in the note at its end.
    fn is_behind(&self) -> bool {
        let begin = self.at.checked_sub(self.size);
        begin.is_some_and(|begin| begin > self.from)
    }

    fn is_in_place(&self) -> bool {
        self.from.checked_add(self.size) == Some(self.at)
    }

    /// The first entry is where it should be. There is none if the index is empty, encrypted or in another part.
    fn has_index(&self, file: &mut impl File) -> Result<bool, Problem> {
        let mut first = [0; 4];
        match self.at.checked_sub(self.size) {
            Some(begin) if self.size >= LONG_ENTRY as u64 => file.read_at(begin, &mut first)?,
            _ => return Ok(false),
        };
        Ok(first == *ENTRY)
    }
}

/// None if there is no end, so that nobody knows where the index is.
fn find_end(file: &mut impl File, size: u64) -> Result<Option<End>, Problem> {
    let mut first = [0; 4];
    file.read_at(0, &mut first)?;
    let is_archive = first == *FILE;
    let long = size.min((LONG_END + usize::from(u16::MAX)) as u64);
    let from = size - long;
    let mut last = vec![0; long as usize];
    let read = file.read_at(from, &mut last)?;
    last.truncate(read);
    let (mut empty, mut moved, mut whole, mut other) = (None, None, None, None);
    for at in (0..(last.len() + 1).saturating_sub(LONG_END)).rev() {
        let end = &last[at..];
        if !end.starts_with(END) {
            continue;
        }
        let note = usize::from(two(end, 20));
        let left = end.len() - LONG_END;
        if note != left && other.is_some() {
            continue;
        }
        let mut end = read_end(file, end, from + at as u64)?;
        if is_archive && end.is_behind() {
            continue;
        }
        if note == left {
            // Any other may only look like one, in the note of the one that is looked for or in what is in front of it. So the
            // one with an index where it says is the first choice, then one that says right where there is none to be seen, and
            // then one with an index that is elsewhere.
            let has_index = end.has_index(file)?;
            let is_empty = end.size == 0 && end.count == 0;
            let is_right = end.is_in_place() && end.begins_in == end.part;
            let kept = match (is_right, has_index) {
                (true, true) => return Ok(Some(end)),
                (true, false) if is_empty || end.locked => &mut empty,
                (false, true) => &mut moved,
                _ => &mut whole,
            };
            kept.get_or_insert(end);
        } else if end.is_in_place() {
            // Not the last thing in the file. It may be that of an archive within this one, whose own end is missing.
            end.cut = note > left;
            other = Some(end);
        }
    }
    Ok(empty.or(moved).or(whole).or(other))
}

fn read_end(file: &mut impl File, end: &[u8], at: u64) -> Result<End, Problem> {
    let short = End {
        at,
        part: two(end, 4).into(),
        begins_in: two(end, 6).into(),
        count: two(end, 10).into(),
        size: four(end, 12).into(),
        from: four(end, 16).into(),
        ..End::default()
    };
    let mut to_large = [0; LONG_TO_LARGE];
    let Some(before) = at.checked_sub(LONG_TO_LARGE as u64) else {
        return Ok(short);
    };
    file.read_at(before, &mut to_large)?;
    if !to_large.starts_with(TO_LARGE) {
        return Ok(short);
    }
    // Where it says, or right before this if something else is in front of the archive.
    let places = [
        Some(eight(&to_large, 8)),
        before.checked_sub(LONG_LARGE as u64),
    ];
    for place in places.into_iter().flatten().filter(|at| *at < before) {
        let mut large = [0; LONG_LARGE + 28];
        let read = file.read_at(place, &mut large)?;
        if read < LONG_LARGE || !large.starts_with(LARGE) {
            continue;
        }
        // The second version says more, among that how the index is encrypted.
        let is_second = eight(&large, 4) >= (LONG_LARGE + 28 - 12) as u64 && two(&large, 14) >= 62;
        let number = |short: u64, most: u64, large: u64| if short == most { large } else { short };
        let part = number(short.part.into(), 0xFFFF, four(&large, 16).into());
        let begins_in = number(short.begins_in.into(), 0xFFFF, four(&large, 20).into());
        return Ok(End {
            at: place,
            part: part as u32,
            begins_in: begins_in as u32,
            count: number(short.count, 0xFFFF, eight(&large, 32)),
            size: number(short.size, 0xFFFF_FFFF, eight(&large, 40)),
            from: number(short.from, 0xFFFF_FFFF, eight(&large, 48)),
            large: short.count == 0xFFFF,
            locked: is_second && two(&large, LONG_LARGE + 18) != 0,
            cut: false,
        });
    }
    Ok(short)
}

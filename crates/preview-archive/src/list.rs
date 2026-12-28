//! What the process that reads an archive says of it: a few records in each part of the content. Whoever reads them does
//! not rely on that: a file that broke that process may have it say anything.

use crate::time::{Clock, Time};
pub use crate::whole::Found;
use crate::whole::Walk;

/// A name has no character of more than four bytes in any encoding, so one of more bytes than this has over 4,096 of them.
pub const LONG: usize = 4 * 4_096;
/// So many of the last bytes of a longer one are there as well: 32 characters, and some to find where one begins.
pub const LAST: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// They are made one at a time from what was sent, and none is kept.
#[allow(clippy::large_enum_variant)]
pub enum Record<'a> {
    /// The first of all, once.
    Head(Head),
    Item(Item<'a>),
    /// It goes on, though there was nothing new: so far it came in what is unpacked, or in the file.
    Reached(u64),
    Mark(Mark),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub format: Format,
    /// Of the archive itself.
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
    /// One file alone, packed.
    Gz,
    SevenZ,
}

/// What is to be said of the list as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The archive says something else of how many there are, or has no end.
    Doubtful,
    /// What is in the files is in other parts of the archive, at least some of it.
    Scattered,
    /// There are more than [`crate::ITEMS`].
    Items,
    /// The index is longer than [`crate::INDEX`].
    Index,
    /// Over [`crate::UNPACKED`] would have to be unpacked to find the rest.
    Unpacked,
    /// It took longer than [`crate::LATE`].
    Late,
}

/// One that is written down in the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item<'a> {
    pub name: Name<'a>,
    /// One that is no folder here is one still if its name, once it is read, ends with `\`: in some encodings a letter does
    /// as well, so that nobody can tell by the bytes.
    pub kind: Kind,
    /// As it is claimed. None if that is unknown, or no size at all.
    pub size: Option<u64>,
    /// The size may be another one: what a gzip says of it is less than all there is if that is much, or in several pieces.
    pub rough: bool,
    pub packed: Packed,
    pub time: Option<Time>,
    pub locked: bool,
    /// Where a link leads, if the index says so. Some formats have that among the contents, which nobody reads.
    pub target: Option<Name<'a>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    File,
    Folder,
    Link,
    /// A device, a pipe, or a note that a file is to be removed.
    Special,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Packed {
    #[default]
    Unknown,
    /// The format has no such thing for one file alone.
    Never,
    Is(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name<'a> {
    /// All of it, or the first [`LONG`].
    pub bytes: &'a [u8],
    /// If it is longer.
    pub end: Option<End<'a>>,
    /// It is UTF-8, as the archive says itself. Of others nobody knows what they are in.
    pub sure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End<'a> {
    /// The last [`LAST`]. They may begin within a character.
    pub bytes: &'a [u8],
    /// What can be said only by all of it.
    pub found: Found,
}

impl<'a> Name<'a> {
    pub fn new(bytes: &'a [u8], sure: bool) -> Name<'a> {
        let end = (bytes.len() > LONG).then(|| {
            let mut walk = Walk::new();
            walk.add(bytes);
            End {
                bytes: &bytes[bytes.len() - LAST..],
                found: walk.found(),
            }
        });
        Name {
            bytes: &bytes[..bytes.len().min(LONG)],
            end,
            sure,
        }
    }
}

const HEAD: u8 = 0;
const ITEM: u8 = 1;
const REACHED: u8 = 2;
const MARK: u8 = 3;

const FORMATS: [Format; 5] = [
    Format::Zip,
    Format::Tar,
    Format::TarGz,
    Format::Gz,
    Format::SevenZ,
];
const MARKS: [Mark; 6] = [
    Mark::Doubtful,
    Mark::Scattered,
    Mark::Items,
    Mark::Index,
    Mark::Unpacked,
    Mark::Late,
];
const KINDS: [Kind; 4] = [Kind::File, Kind::Folder, Kind::Link, Kind::Special];

/// The number of one of a few.
fn of<T: PartialEq>(all: &[T], one: &T) -> u8 {
    all.iter().position(|a| a == one).unwrap_or(0) as u8
}

pub(crate) fn write(record: &Record, to: &mut Vec<u8>) {
    match record {
        Record::Head(head) => {
            to.extend([HEAD, of(&FORMATS, &head.format)]);
            to.extend(head.size.to_le_bytes());
        }
        Record::Item(item) => {
            let flags = [
                item.size.is_some(),
                item.rough,
                item.locked,
                item.target.is_some(),
            ];
            let flags = flags.iter().rev().fold(0, |all, f| all << 1 | u8::from(*f));
            to.extend([ITEM, of(&KINDS, &item.kind), flags]);
            to.extend(item.size.unwrap_or(0).to_le_bytes());
            let (how, packed) = match item.packed {
                Packed::Unknown => (0, 0),
                Packed::Never => (1, 0),
                Packed::Is(size) => (2, size),
            };
            to.push(how);
            to.extend(packed.to_le_bytes());
            match item.time {
                None => to.push(0),
                Some(Time::World(units)) => {
                    to.push(1);
                    to.extend(units.to_le_bytes());
                }
                Some(Time::Local(c)) => {
                    to.push(2);
                    to.extend(c.year.to_le_bytes());
                    to.extend([c.month, c.day, c.hour, c.minute, c.second]);
                }
            }
            write_name(&item.name, to);
            item.target.iter().for_each(|target| write_name(target, to));
        }
        Record::Reached(at) => {
            to.push(REACHED);
            to.extend(at.to_le_bytes());
        }
        Record::Mark(mark) => to.extend([MARK, of(&MARKS, mark)]),
    }
}

fn write_name(name: &Name, to: &mut Vec<u8>) {
    to.push(u8::from(name.sure) | u8::from(name.end.is_some()) << 1);
    let mut write = |bytes: &[u8]| {
        to.extend((bytes.len() as u32).to_le_bytes());
        to.extend(bytes);
    };
    write(name.bytes);
    if let Some(End { bytes, found }) = name.end {
        write(bytes);
        to.extend([found.odd, found.folder, found.half]);
        to.push(found.is_ascii.into());
        let hashes = found.hash.iter().chain([&found.exact]);
        hashes.for_each(|hash| to.extend(hash.to_le_bytes()));
    }
}

/// The records of one part, in order. What is none ends them.
pub struct Records<'a>(&'a [u8]);

impl<'a> Records<'a> {
    pub fn of(part: &'a [u8]) -> Records<'a> {
        Records(part)
    }

    /// How many bytes there are of the ones that are not read yet.
    pub(crate) fn left(&self) -> usize {
        self.0.len()
    }

    fn take(&mut self, long: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(long)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn number(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(*self.take(8)?.first_chunk()?))
    }

    fn one<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(usize::from(self.byte()?)).copied()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let long = u32::from_le_bytes(*self.take(4)?.first_chunk()?);
        self.take(usize::try_from(long).ok()?)
    }

    fn name(&mut self) -> Option<Name<'a>> {
        let flags = self.byte()?;
        let bytes = self.bytes()?;
        let end = if flags & 2 != 0 {
            let bytes = self.bytes()?;
            let mut found = Found {
                odd: self.byte()?,
                folder: self.byte()?,
                half: self.byte()?,
                is_ascii: self.byte()? != 0,
                ..Found::default()
            };
            for hash in found.hash.iter_mut().chain([&mut found.exact]) {
                *hash = self.number()?;
            }
            Some(End { bytes, found })
        } else {
            None
        };
        Some(Name {
            bytes,
            end,
            sure: flags & 1 != 0,
        })
    }

    fn time(&mut self) -> Option<Option<Time>> {
        Some(match self.byte()? {
            0 => None,
            1 => Time::of_windows(self.number()?),
            _ => {
                let c = self.take(7)?;
                let clock = Clock {
                    year: u16::from_le_bytes([c[0], c[1]]),
                    month: c[2],
                    day: c[3],
                    hour: c[4],
                    minute: c[5],
                    second: c[6],
                };
                clock.check().map(Time::Local)
            }
        })
    }

    fn item(&mut self) -> Option<Item<'a>> {
        let kind = self.one(&KINDS)?;
        let flags = self.byte()?;
        let is = |bit: u8| flags >> bit & 1 != 0;
        let size = self.number()?;
        let (how, packed) = (self.byte()?, self.number()?);
        Some(Item {
            kind,
            size: is(0).then_some(size),
            rough: is(1),
            locked: is(2),
            packed: match how {
                0 => Packed::Unknown,
                1 => Packed::Never,
                _ => Packed::Is(packed),
            },
            time: self.time()?,
            name: self.name()?,
            target: if is(3) { Some(self.name()?) } else { None },
        })
    }

    fn record(&mut self) -> Option<Record<'a>> {
        Some(match self.byte()? {
            HEAD => Record::Head(Head {
                format: self.one(&FORMATS)?,
                size: self.number()?,
            }),
            ITEM => Record::Item(self.item()?),
            REACHED => Record::Reached(self.number()?),
            MARK => Record::Mark(self.one(&MARKS)?),
            _ => return None,
        })
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        let record = self.record();
        if record.is_none() {
            self.0 = &[];
        }
        record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_is_what_is_heard() {
        let long = vec![b'a'; LONG + 1];
        let item = Item {
            name: Name::new(b"\xA4\xA4", false),
            kind: Kind::File,
            size: Some(u64::MAX),
            rough: false,
            packed: Packed::Is(7),
            time: Some(Time::World(1)),
            locked: true,
            target: None,
        };
        let mut all = Vec::new();
        for format in FORMATS {
            all.push(Record::Head(Head { format, size: 3 }));
        }
        all.extend([
            Record::Item(item),
            Record::Item(Item {
                name: Name::new(b"", true),
                kind: Kind::Link,
                size: None,
                rough: true,
                packed: Packed::Never,
                time: Some(Time::Local(Clock {
                    year: 1980,
                    month: 1,
                    day: 2,
                    hour: 3,
                    minute: 4,
                    second: 5,
                })),
                locked: false,
                target: Some(Name::new(&long, true)),
            }),
            Record::Item(Item {
                kind: Kind::Special,
                packed: Packed::Unknown,
                time: None,
                ..item
            }),
            Record::Reached(1 << 40),
        ]);
        all.extend(MARKS.map(Record::Mark));
        let mut part = Vec::new();
        all.iter().for_each(|record| write(record, &mut part));
        assert_eq!(Records::of(&part).collect::<Vec<_>>(), all);
        // Cut anywhere, and with any byte another one, it comes to an end.
        for n in 0..part.len().min(400) {
            let some = Records::of(&part[..n]).count();
            assert!(some <= all.len());
            let was = part[n];
            for other in [0, 1, 0x7F, 0xFF] {
                part[n] = other;
                Records::of(&part).for_each(drop);
            }
            part[n] = was;
        }
    }

    #[test]
    fn a_long_name_has_its_beginning_and_its_end() {
        let mut bytes = vec![b'a'; LONG];
        assert_eq!(Name::new(&bytes, true).end, None);
        bytes.extend(b".exe");
        let name = Name::new(&bytes, true);
        assert_eq!(name.bytes.len(), LONG);
        let end = name.end.unwrap().bytes;
        assert_eq!(end.len(), LAST);
        assert!(end.ends_with(b"a.exe"));
    }
}

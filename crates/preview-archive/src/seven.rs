//! The index of a 7z, which is at its end: what is packed and how, and then one column for each thing that is known of the
//! files. Mostly it is packed itself, and then it is the one thing of the archive that is unpacked.
//! <https://www.loc.gov/preservation/digital/formats/fdd/fdd000539.shtml>
//!
//! Whatever it says there is of anything, no more is held than its own bytes: the columns are gone through side by side.

use std::io::{ErrorKind, Read};

use lzma_rust2::{Lzma2Reader, LzmaReader};
use safe_read::worker::Problem;
use safe_read::Closed;

use crate::feed::{File, Long};
use crate::list::{Item, Kind, Mark, Packed};
use crate::tell::{Stop, Tell, DAMAGED};
use crate::time::Time;

pub(crate) const BEGIN: &[u8] = b"7z\xBC\xAF\x27\x1C";
/// All of what comes before the packed files.
const FRONT: usize = 32;
/// An index that is packed may be so once more. Nobody does it, and it is to come to an end.
const DEPTH: usize = 4;
/// So much is unpacked at once.
const PIECE: usize = 64 << 10;
/// The most coders one behind the other, and what goes in and comes out of them.
const CODERS: u64 = 32;

const UNSUPPORTED: Stop = Stop::Problem(Problem::Unsupported);

/// What is next in the index.
mod is {
    pub const END: u8 = 0x00;
    pub const INDEX: u8 = 0x01;
    pub const NOTES: u8 = 0x02;
    pub const MORE_STREAMS: u8 = 0x03;
    pub const STREAMS: u8 = 0x04;
    pub const FILES: u8 = 0x05;
    pub const PACKS: u8 = 0x06;
    pub const GROUPS: u8 = 0x07;
    pub const PARTS: u8 = 0x08;
    pub const SIZES: u8 = 0x09;
    pub const SUMS: u8 = 0x0A;
    pub const GROUP: u8 = 0x0B;
    pub const GROUP_SIZES: u8 = 0x0C;
    pub const COUNTS: u8 = 0x0D;
    pub const EMPTY: u8 = 0x0E;
    pub const EMPTY_FILES: u8 = 0x0F;
    pub const REMOVED: u8 = 0x10;
    pub const NAMES: u8 = 0x11;
    pub const TIMES: u8 = 0x14;
    pub const ATTRIBUTES: u8 = 0x15;
    pub const PACKED_INDEX: u8 = 0x17;
}

pub(crate) fn list(file: &mut impl File, tell: &mut Tell) -> Result<(), Stop> {
    let mut front = [0; FRONT];
    let read = file.read_at(0, &mut front)?;
    let four =
        |at: usize| u32::from_le_bytes([front[at], front[at + 1], front[at + 2], front[at + 3]]);
    let eight = |at: usize| u64::from(four(at)) | u64::from(four(at + 4)) << 32;
    if read < FRONT || !front.starts_with(BEGIN) || crc32fast::hash(&front[12..]) != four(8) {
        return Err(DAMAGED);
    }
    if front[6] != 0 {
        return Err(UNSUPPORTED);
    }
    if eight(20) == 0 {
        // There is nothing in it, and so nothing to be said.
        return Ok(());
    }
    let from = Place {
        packing: Packing::Stored,
        at: eight(12),
        packed: eight(20),
        packed_sum: None,
        size: eight(20),
        sum: Some(four(28)),
    };
    let mut index = Index::read(file, &from, tell.limits.index)?;
    for _ in 0..DEPTH {
        match index.bytes.first() {
            Some(&is::INDEX) => return files(&index, tell),
            Some(&is::PACKED_INDEX) => {
                // Of what is wrong somewhere, all that is unpacked may be wrong.
                index.wrong.map_or(Ok(()), Err)?;
                let from = within(&index.bytes[1..])?;
                // Two of them are not held at once.
                drop(index);
                index = Index::read(file, &from, tell.limits.index)?;
                if index.wrong == Some(DAMAGED) {
                    return Err(DAMAGED);
                }
            }
            _ => return Err(DAMAGED),
        }
    }
    Err(DAMAGED)
}

/// How the index is packed. It may be packed in any way that files are, but these are what is written.
#[derive(Clone, Copy, Debug)]
enum Packing {
    Stored,
    Lzma { how: u8, back: u32 },
    Lzma2 { back: u32 },
}

/// Where the index is, how long, and what the sum of it is once it is unpacked.
struct Place {
    packing: Packing,
    /// Behind the front.
    at: u64,
    packed: u64,
    packed_sum: Option<u32>,
    size: u64,
    sum: Option<u32>,
}

impl Packing {
    fn new(id: &[u8], how: &[u8]) -> Result<Packing, Stop> {
        match (id, how) {
            ([0], _) => Ok(Packing::Stored),
            ([3, 1, 1], [how, back @ ..]) => {
                let back = back.try_into().map_err(|_| DAMAGED)?;
                let back = u32::from_le_bytes(back);
                Ok(Packing::Lzma { how: *how, back })
            }
            ([0x21], [how @ 0..=39]) => {
                let back = (2 | u32::from(how & 1)) << (how / 2 + 11);
                Ok(Packing::Lzma2 { back })
            }
            ([0x21], [40]) => Ok(Packing::Lzma2 { back: u32::MAX }),
            ([3, 1, 1] | [0x21], _) => Err(DAMAGED),
            _ => Err(UNSUPPORTED),
        }
    }
}

/// Where the index is that this one, which is only about that, says how to unpack.
fn within(index: &[u8]) -> Result<Place, Stop> {
    let mut streams = Streams::read(&mut Bytes(index))?;
    if streams.groups == 0 {
        return Err(DAMAGED);
    }
    let group = Group::read(&mut streams.folders)?;
    if group.locked {
        return Err(Closed::Locked.into());
    }
    let (Some((id, how)), 1) = (group.only, streams.groups) else {
        return Err(UNSUPPORTED);
    };
    Ok(Place {
        packing: Packing::new(id, how)?,
        at: streams.at,
        packed: streams.packs.number()?,
        packed_sum: streams.packed_sum,
        size: streams.sizes.number()?,
        sum: streams.sum,
    })
}

/// The index as it is, or as much of it as may be read.
struct Index {
    bytes: Vec<u8>,
    /// There is more of it, or something in it is not as it was.
    wrong: Option<Stop>,
}

impl Index {
    /// `most`: it ends there, whatever is still to come.
    fn read(file: &mut impl File, place: &Place, most: u64) -> Result<Index, Stop> {
        let at = place.at.checked_add(FRONT as u64).ok_or(DAMAGED)?;
        let end = at.checked_add(place.packed).ok_or(DAMAGED)?;
        if end > file.size() {
            return Err(DAMAGED);
        }
        let mut raw = Raw {
            file,
            at,
            end,
            sum: crc32fast::Hasher::new(),
            stop: None,
        };
        let long = place.size.min(most);
        // Nothing is further back than the beginning, whatever is claimed.
        let back = |claimed: u32| claimed.min(u32::try_from(long).unwrap_or(u32::MAX));
        let bytes = match place.packing {
            Packing::Stored => unpack(&mut raw, long),
            Packing::Lzma { how, back: b } => {
                LzmaReader::new_with_props(&mut raw, place.size, how, back(b), None)
                    .ok()
                    .and_then(|mut from| unpack(&mut from, long))
            }
            Packing::Lzma2 { back: b } => {
                unpack(&mut Lzma2Reader::new(&mut raw, back(b), None), long)
            }
        };
        let Some(bytes) = bytes else {
            return Err(raw.stop.unwrap_or(DAMAGED));
        };
        let wrong = if place.size > most {
            Some(Stop::Limit(Mark::Index))
        } else {
            let is_other = place.sum.is_some_and(|sum| sum != crc32fast::hash(&bytes))
                || match place.packed_sum {
                    Some(sum) => raw.whole(most)? != Some(sum),
                    None => false,
                };
            is_other.then_some(DAMAGED)
        };
        Ok(Index { bytes, wrong })
    }
}

/// The next `long` bytes, or none if there are fewer. There is room for as many as came, and for so many again.
fn unpack(from: &mut impl Read, long: u64) -> Option<Vec<u8>> {
    let long = usize::try_from(long).ok()?;
    let mut all = Vec::new();
    while all.len() < long {
        let have = all.len();
        let left = long - have;
        let step = left.min(PIECE);
        if all.capacity() - have < step {
            all.reserve_exact(left.min(have.max(PIECE)));
        }
        all.resize(have + step, 0);
        let read = from.read(&mut all[have..]).ok().filter(|read| *read > 0)?;
        all.truncate(have + read);
    }
    Some(all)
}

/// A part of the file, for who unpacks it.
struct Raw<'a, F> {
    file: &'a mut F,
    at: u64,
    end: u64,
    /// Of what was read.
    sum: crc32fast::Hasher,
    /// Why it said that there was an error.
    stop: Option<Stop>,
}

impl<F: File> Raw<'_, F> {
    /// The sum of all of it, for which what nobody asked for is read as well. None if that would be more than `most`: so much
    /// is never left of what comes to an index.
    fn whole(mut self, most: u64) -> Result<Option<u32>, Stop> {
        if self.end - self.at > most {
            return Ok(None);
        }
        let mut piece = vec![0; PIECE];
        while self.at < self.end {
            match self.read(&mut piece) {
                Ok(1..) => {}
                _ => return Err(self.stop.unwrap_or(DAMAGED)),
            }
        }
        Ok(Some(self.sum.finalize()))
    }
}

impl<F: File> Read for Raw<'_, F> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
        let most = into.len().min(left);
        match self.file.read_at(self.at, &mut into[..most]) {
            Ok(read) => {
                self.at += read as u64;
                self.sum.update(&into[..read]);
                Ok(read)
            }
            Err(problem) => {
                self.stop = Some(problem.into());
                Err(ErrorKind::Other.into())
            }
        }
    }
}

/// What is left of the index, or of a part of it.
#[derive(Clone, Copy, Debug, Default)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, long: u64) -> Result<&'a [u8], Stop> {
        let long = usize::try_from(long).map_err(|_| DAMAGED)?;
        let (taken, rest) = self.0.split_at_checked(long).ok_or(DAMAGED)?;
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, Stop> {
        self.take(1).map(|b| b[0])
    }

    /// The bits that are set at the beginning of the first byte say how many bytes follow, the lowest first. What is left of
    /// that byte is above them.
    fn number(&mut self) -> Result<u64, Stop> {
        let first = self.byte()?;
        let more = first.leading_ones();
        let rest = self.take(more.into())?;
        let low = rest.iter().rev().fold(0, |all, b| all << 8 | u64::from(*b));
        let high = u64::from(0x7F_u32 >> more & u32::from(first));
        Ok(low | high.checked_shl(8 * more).unwrap_or(0))
    }

    /// So many of them, and nothing of what is behind these.
    fn numbers(&mut self, count: u64) -> Result<Bytes<'a>, Stop> {
        let all = *self;
        (0..count).try_for_each(|_| self.number().map(|_| ()))?;
        Ok(all.until(self))
    }

    /// What is in front of `rest`, which is the end of it.
    fn until(self, rest: &Bytes) -> Bytes<'a> {
        Bytes(&self.0[..self.0.len() - rest.0.len()])
    }

    fn bits(&mut self, count: u64) -> Result<Bits<'a>, Stop> {
        self.take(count.div_ceil(8)).map(Bits)
    }

    /// Which of so many have one. None if all do.
    fn which(&mut self, count: u64) -> Result<Option<Bits<'a>>, Stop> {
        match self.byte()? {
            0 => self.bits(count).map(Some),
            _ => Ok(None),
        }
    }

    /// The sums of so many, of which only the first may be of use, and which of them there are.
    fn sums(&mut self, count: u64) -> Result<(Option<Bits<'a>>, Option<u32>), Stop> {
        let which = self.which(count)?;
        let all = match which {
            Some(bits) => (0..count).filter(|n| bits.has(*n)).count() as u64,
            None => count,
        };
        let sums = self.take(all.checked_mul(4).ok_or(DAMAGED)?)?;
        let first = sums.first_chunk().map(|sum| u32::from_le_bytes(*sum));
        Ok((
            which,
            first.filter(|_| which.is_none_or(|bits| bits.has(0))),
        ))
    }
}

/// The highest one of a byte is the first.
#[derive(Clone, Copy, Debug)]
struct Bits<'a>(&'a [u8]);

impl Bits<'_> {
    fn get(self, n: u64) -> Option<bool> {
        let byte = self.0.get(usize::try_from(n / 8).ok()?)?;
        Some(byte << (n % 8) & 0x80 != 0)
    }

    fn has(self, n: u64) -> bool {
        self.get(n) == Some(true)
    }
}

/// Files that are packed as one, and with what.
struct Group<'a> {
    /// How many sizes there are of it: one for what comes out of each coder.
    outs: u64,
    /// The one of them that goes into no other coder.
    last: u64,
    /// How many pieces of the archive go into it.
    packs: u64,
    locked: bool,
    /// Its only coder, and how that is set.
    only: Option<(&'a [u8], &'a [u8])>,
}

impl<'a> Group<'a> {
    fn read(from: &mut Bytes<'a>) -> Result<Group<'a>, Stop> {
        let coders = from.number()?;
        let (mut ins, mut outs) = (0, 0);
        let (mut locked, mut only) = (false, None);
        if !(1..=CODERS).contains(&coders) {
            return Err(DAMAGED);
        }
        for _ in 0..coders {
            let flags = from.byte()?;
            if flags & 0xC0 != 0 {
                return Err(UNSUPPORTED);
            }
            let id = from.take((flags & 15).into())?;
            // Those that begin so are ciphers.
            locked |= id.first() == Some(&6);
            let (i, o) = if flags & 0x10 != 0 {
                (from.number()?, from.number()?)
            } else {
                (1, 1)
            };
            if i > CODERS - ins || o > CODERS - outs {
                return Err(DAMAGED);
            }
            (ins, outs) = (ins + i, outs + o);
            let how = if flags & 0x20 != 0 {
                let long = from.number()?;
                from.take(long)?
            } else {
                &[]
            };
            only = (coders == 1 && (i, o) == (1, 1)).then_some((id, how));
        }
        // Each that comes out goes into another, but for the last.
        let pairs = outs.checked_sub(1).ok_or(DAMAGED)?;
        let mut bound = 0_u32;
        for _ in 0..pairs {
            let (into, out) = (from.number()?, from.number()?);
            if into >= ins || out >= outs {
                return Err(DAMAGED);
            }
            bound |= 1 << out;
        }
        let packs = ins.checked_sub(pairs).ok_or(DAMAGED)?;
        if packs > 1 {
            from.numbers(packs)?;
        }
        let last = u64::from(bound.trailing_ones());
        if last >= outs {
            return Err(DAMAGED);
        }
        Ok(Group {
            outs,
            last,
            packs,
            locked,
            only,
        })
    }
}

/// What is packed: columns of the pieces of the archive, of the groups, and of the files in these.
#[derive(Clone, Default)]
struct Streams<'a> {
    /// Where the first piece begins.
    at: u64,
    packs: Bytes<'a>,
    /// Of the first piece.
    packed_sum: Option<u32>,
    /// There are more or fewer pieces than the groups are made of.
    is_uneven: bool,
    /// How many are left, and what they are.
    groups: u64,
    folders: Bytes<'a>,
    sizes: Bytes<'a>,
    /// Of the first group.
    sum: Option<u32>,
    /// How many files each has. One, if that is not said.
    counts: Option<Bytes<'a>>,
    /// The sizes of all but the last of each group.
    parts: Bytes<'a>,
    now: Now,
}

/// The group that the next file is in.
#[derive(Clone, Default)]
struct Now {
    /// How many files are left, and how much. None if that would be less than nothing.
    count: u64,
    size: Option<u64>,
    packed: Packed,
    locked: bool,
}

struct Stream {
    size: Option<u64>,
    packed: Packed,
    locked: bool,
}

impl<'a> Streams<'a> {
    fn read(from: &mut Bytes<'a>) -> Result<Streams<'a>, Stop> {
        let mut all = Streams::default();
        let mut next = from.byte()?;
        let (mut packs, mut needed) = (0, 0_u64);
        if next == is::PACKS {
            all.at = from.number()?;
            packs = from.number()?;
            loop {
                match from.byte()? {
                    is::END => break,
                    is::SIZES => all.packs = from.numbers(packs)?,
                    is::SUMS => all.packed_sum = from.sums(packs)?.1,
                    _ => return Err(DAMAGED),
                }
            }
            next = from.byte()?;
        }
        // Which groups have a sum. That of one with a single file is the file's.
        let (mut has_sums, mut which) = (false, None);
        if next == is::GROUPS {
            if from.byte()? != is::GROUP {
                return Err(DAMAGED);
            }
            all.groups = from.number()?;
            if from.byte()? != 0 {
                return Err(UNSUPPORTED);
            }
            let begin = *from;
            let mut outs = 0;
            for _ in 0..all.groups {
                let group = Group::read(from)?;
                outs += group.outs;
                needed += group.packs;
            }
            all.folders = begin.until(from);
            if from.byte()? != is::GROUP_SIZES {
                return Err(DAMAGED);
            }
            all.sizes = from.numbers(outs)?;
            loop {
                match from.byte()? {
                    is::END => break,
                    is::SUMS => {
                        has_sums = true;
                        (which, all.sum) = from.sums(all.groups)?;
                    }
                    _ => return Err(DAMAGED),
                }
            }
            next = from.byte()?;
        }
        all.is_uneven = packs != needed;
        if next == is::PARTS {
            next = from.byte()?;
            if next == is::COUNTS {
                all.counts = Some(from.numbers(all.groups)?);
                next = from.byte()?;
            }
            if next == is::SIZES {
                let begin = *from;
                let mut counts = all.counts;
                for _ in 0..all.groups {
                    from.numbers(count_of(&mut counts)?.saturating_sub(1))?;
                }
                all.parts = begin.until(from);
                next = from.byte()?;
            }
            if next == is::SUMS {
                let (mut counts, mut unknown) = (all.counts, 0_u64);
                let mut is_first = false;
                for n in 0..all.groups {
                    let count = count_of(&mut counts)?;
                    let has_one = has_sums && which.is_none_or(|bits| bits.has(n));
                    if count != 1 || !has_one {
                        // The first of them is that of all of the first group.
                        is_first |= n == 0 && count == 1;
                        unknown = unknown.checked_add(count).ok_or(DAMAGED)?;
                    }
                }
                let first = from.sums(unknown)?.1;
                all.sum = all.sum.or(first.filter(|_| is_first));
                next = from.byte()?;
            }
            if next != is::END {
                return Err(DAMAGED);
            }
            next = from.byte()?;
        }
        if next != is::END {
            return Err(DAMAGED);
        }
        Ok(all)
    }

    /// The next file that is not empty.
    fn next(&mut self) -> Option<Stream> {
        while self.now.count == 0 {
            self.groups = self.groups.checked_sub(1)?;
            let group = Group::read(&mut self.folders).ok()?;
            let mut size = None;
            for n in 0..group.outs {
                let of = self.sizes.number().ok()?;
                size = if n == group.last { Some(of) } else { size };
            }
            let count = count_of(&mut self.counts).ok()?;
            let mut packed = Some(0_u64);
            for _ in 0..group.packs {
                let of = self.packs.number().ok();
                packed = packed.zip(of).and_then(|(all, of)| all.checked_add(of));
            }
            self.now = Now {
                count,
                size,
                // How much of it is one file's nobody can tell if there are several.
                packed: match packed.filter(|n| i64::try_from(*n).is_ok()) {
                    _ if count > 1 => Packed::Never,
                    Some(packed) => Packed::Is(packed),
                    None => Packed::Unknown,
                },
                locked: group.locked,
            };
        }
        self.now.count -= 1;
        // The last has what the others have left.
        let size = if self.now.count == 0 {
            self.now.size
        } else {
            let size = self.parts.number().ok();
            let left = self.now.size.zip(size);
            self.now.size = left.and_then(|(left, size)| left.checked_sub(size));
            size
        };
        Some(Stream {
            size: size.filter(|size| i64::try_from(*size).is_ok()),
            packed: self.now.packed,
            locked: self.now.locked,
        })
    }
}

fn count_of(counts: &mut Option<Bytes>) -> Result<u64, Stop> {
    counts.as_mut().map_or(Ok(1), Bytes::number)
}

/// What is known of the files: one column for each thing.
#[derive(Default)]
struct Columns<'a> {
    count: u64,
    names: Option<Bytes<'a>>,
    /// Which have no content, and of these which are files nevertheless.
    empty: Option<Bits<'a>>,
    empty_files: Option<Bits<'a>>,
    /// And which only say that there is no such file any more, for who has an older archive of the same.
    removed: Option<Bits<'a>>,
    times: Column<'a>,
    attributes: Column<'a>,
}

/// Numbers of the same length, of those that have one.
#[derive(Default)]
struct Column<'a> {
    which: Option<Bits<'a>>,
    values: Bytes<'a>,
}

impl<'a> Column<'a> {
    fn read(mut from: Bytes<'a>, count: u64) -> Result<Column<'a>, Stop> {
        let which = from.which(count)?;
        // They may be somewhere else, and then they are left out.
        let is_here = from.byte()? == 0;
        Ok(Column {
            which,
            values: if is_here { from } else { Bytes::default() },
        })
    }

    /// The one of the next file, which is the `n`th.
    fn next<const LONG: usize>(&mut self, n: u64) -> Option<[u8; LONG]> {
        let has_one = self.which.is_none_or(|bits| bits.has(n));
        let value = has_one.then(|| self.values.take(LONG as u64).ok())?;
        value?.try_into().ok()
    }
}

impl<'a> Columns<'a> {
    /// What it comes to before something is wrong stays.
    fn read(&mut self, from: &mut Bytes<'a>) -> Result<(), Stop> {
        self.count = from.number()?;
        loop {
            let what = from.byte()?;
            if what == is::END {
                return Ok(());
            }
            let long = from.number()?;
            let there = long.min(from.0.len() as u64);
            let mut of = Bytes(from.take(there)?);
            match what {
                is::EMPTY => self.empty = Some(Bits(of.0)),
                is::EMPTY_FILES => self.empty_files = Some(Bits(of.0)),
                is::REMOVED => self.removed = Some(Bits(of.0)),
                is::NAMES => {
                    if of.byte()? != 0 {
                        return Err(UNSUPPORTED);
                    }
                    self.names = Some(of);
                }
                is::TIMES => self.times = Column::read(of, self.count)?,
                is::ATTRIBUTES => self.attributes = Column::read(of, self.count)?,
                _ => {}
            }
            if there < long {
                return Err(DAMAGED);
            }
        }
    }
}

/// Goes through the index once to know where the columns are.
fn columns<'a>(
    from: &mut Bytes<'a>,
    streams: &mut Streams<'a>,
    all: &mut Columns<'a>,
) -> Result<(), Stop> {
    loop {
        match from.byte()? {
            is::END => return Ok(()),
            is::NOTES => {
                while from.byte()? != is::END {
                    let long = from.number()?;
                    from.take(long)?;
                }
            }
            is::MORE_STREAMS => {
                Streams::read(from)?;
            }
            is::STREAMS => *streams = Streams::read(from)?,
            is::FILES => all.read(from)?,
            _ => return Err(DAMAGED),
        }
    }
}

fn files(index: &Index, tell: &mut Tell) -> Result<(), Stop> {
    let (mut streams, mut all) = (Streams::default(), Columns::default());
    let read = columns(&mut Bytes(&index.bytes[1..]), &mut streams, &mut all);
    let wrong = index.wrong.or(read.err());
    // It may have been said further on which of them are empty. Whose size is whose is not known then.
    let is_unknown = wrong.is_some() && all.empty.is_none();
    if let (Some(wrong), true, None) = (wrong, is_unknown, all.names) {
        return Err(wrong);
    }
    if let Some(names) = all.names {
        // Each ends with a 0, if there is nothing else of it.
        tell.total = Some(all.count).filter(|n| *n <= names.0.len() as u64 / 2);
    }
    let mut empties = 0;
    let mut is_same = true;
    for n in 0..all.count {
        let name = match &mut all.names {
            Some(names) => match name(names) {
                Some(name) => name,
                None => {
                    is_same = false;
                    break;
                }
            },
            None => Long::default(),
        };
        let is_empty = all.empty.is_some_and(|bits| bits.has(n));
        let stream = if is_empty || is_unknown {
            None
        } else {
            streams.next()
        };
        if stream.is_none() && !is_empty && !is_unknown {
            is_same = false;
            // Nothing at all is known of it.
            if all.names.is_none() {
                break;
            }
        }
        let (mut is_folder, mut is_removed) = (false, false);
        if is_empty {
            is_removed = all.removed.is_some_and(|bits| bits.has(empties));
            is_folder = !all.empty_files.is_some_and(|bits| bits.has(empties));
            empties += 1;
        }
        let attributes = all.attributes.next(n).map_or(0, u32::from_le_bytes);
        let kind = if is_removed {
            Kind::Special
        } else {
            kind(attributes, is_folder)
        };
        let nothing = Stream {
            size: is_empty.then_some(0),
            packed: if is_empty {
                Packed::Is(0)
            } else {
                Packed::Unknown
            },
            locked: false,
        };
        let stream = stream.unwrap_or(nothing);
        tell.item(&Item {
            name: name.name(true),
            kind,
            size: stream.size.filter(|_| kind == Kind::File),
            rough: false,
            packed: stream.packed,
            time: all
                .times
                .next(n)
                .and_then(|units| Time::of_windows(u64::from_le_bytes(units))),
            locked: stream.locked,
            target: None,
        })?;
    }
    if let Some(wrong) = wrong {
        return Err(wrong);
    }
    let is_over = all.names.is_some_and(|names| !names.0.is_empty());
    if !is_same || is_over || streams.is_uneven || streams.next().is_some() {
        tell.mark(Mark::Doubtful);
    }
    Ok(())
}

fn kind(attributes: u32, is_folder: bool) -> Kind {
    // Those of Unix may be above the ones of Windows, and one of these says so.
    // <https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/sys_stat.h.html>
    let unix = if attributes & 0x8000 != 0 {
        attributes >> 28
    } else {
        0
    };
    match unix {
        0o12 => Kind::Link,
        0o01 | 0o02 | 0o06 | 0o14 => Kind::Special,
        _ if is_folder => Kind::Folder,
        _ => Kind::File,
    }
}

/// The next name, which is in UTF-16 and ends with a 0. None if there is none, or no end of it.
fn name(names: &mut Bytes) -> Option<Long> {
    let units = names.0.as_chunks::<2>().0;
    let end = units.iter().position(|unit| *unit == [0, 0])?;
    names.0 = &names.0[(end + 1) * 2..];
    let units = units[..end].iter().map(|unit| u16::from_le_bytes(*unit));
    let mut name = Long::default();
    let mut some = String::new();
    // Half of a pair stands for nothing that could be shown.
    for letter in char::decode_utf16(units) {
        some.push(letter.unwrap_or(char::REPLACEMENT_CHARACTER));
        if some.len() >= 4_096 {
            name.add(some.as_bytes());
            some.clear();
        }
    }
    name.add(some.as_bytes());
    Some(name)
}

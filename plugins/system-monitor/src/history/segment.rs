//! Up to sixty minutes as they are on the disk: one file, which is always written whole, so that whatever is not as it should
//! be was not left there by an end in the middle of writing. All numbers are little-endian.
//!
//! `SMHISTRY`, the version, the count of sections, and for each where it begins, how long it is and its CRC-32; then the CRC-32
//! of all that. The sections come one after the other: [`META`], the times, the items, the programs, the busiest, and one for
//! the values of each item. So the values of one item are read without those of the others.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Busy, Cell, Gap, Key, Kind, Minute, Name, Part, Program, Time, Top, BUSIEST, MEASURES};
use crate::metrics::outside::Outside;

/// The most that is in one.
pub const LONG: usize = 60;
const MAGIC: &[u8; 8] = b"SMHISTRY";
const VERSION: u32 = 1;
/// Sections before those of the values.
const FIRST: usize = 5;
/// More than any computer has.
const ITEMS: usize = 4096;
/// So much at the beginning of a file has nearly always all that [`Head`] needs.
pub const HEAD: u64 = 16 << 10;
/// A gap is this and its number, in the place of the seconds.
const GAP: u8 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Broken,
    /// It says itself that a later version wrote it.
    Newer,
}

type Read<T> = Result<T, Unreadable>;

/// By which the numbers of devices are made ([`super::device`]). It is of no use to anybody else.
pub type Salt = [u8; 16];

/// What is known of a segment beside its minutes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// The place of its first minute among all there ever were.
    pub first: u64,
    pub salt: Salt,
    /// The range, in minutes, that nothing was beyond when it was chosen, or that the person has confirmed to delete by.
    /// Without it nothing goes by itself.
    pub agreed: Option<u32>,
    /// Why there is nothing after the last one, if that is known already.
    pub after: Option<Gap>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub key: Key,
    pub name: Name,
    /// Of each minute as many as the item has lines.
    pub cells: Vec<Cell>,
    pub more: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub about: About,
    pub times: Vec<Time>,
    pub columns: Vec<Column>,
    pub programs: Vec<Program>,
    pub tops: Vec<[Top; MEASURES]>,
}

/// All but the values and the programs.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub about: About,
    pub times: Vec<Time>,
    /// Each with where its values are.
    pub items: Vec<(Key, Name, Place)>,
    boots: Vec<u64>,
    programs: Place,
    tops: Place,
}

/// Where in the file, how long, and the CRC-32 of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub at: u32,
    pub long: u32,
    crc: u32,
}

/// What is read of the beginning of a file.
pub enum Begun {
    Whole(Box<Head>),
    /// So much of it is needed.
    More(u64),
}

struct Writer(Vec<u8>);

impl Writer {
    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
    fn u8(&mut self, n: u8) {
        self.0.push(n);
    }
    fn u16(&mut self, n: u16) {
        self.bytes(&n.to_le_bytes());
    }
    fn u32(&mut self, n: u32) {
        self.bytes(&n.to_le_bytes());
    }
    fn u64(&mut self, n: u64) {
        self.bytes(&n.to_le_bytes());
    }
    fn f32(&mut self, n: f32) {
        self.bytes(&n.to_le_bytes());
    }

    fn name(&mut self, name: &Name) {
        let Some(name) = name else {
            return self.u8(4);
        };
        let units = name.kept();
        let is_wide = units.iter().any(|u| *u > 0xff);
        self.u8(u8::from(name.is_cut()) | u8::from(is_wide) << 1);
        self.u16(units.len() as u16);
        match is_wide {
            true => units.iter().for_each(|u| self.u16(*u)),
            false => units.iter().for_each(|u| self.u8(*u as u8)),
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, long: usize) -> Read<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(long).ok_or(Unreadable::Broken)?;
        self.0 = rest;
        Ok(bytes)
    }
    fn array<const N: usize>(&mut self) -> Read<[u8; N]> {
        self.bytes(N)?.try_into().map_err(|_| Unreadable::Broken)
    }
    fn u8(&mut self) -> Read<u8> {
        self.array().map(|[n]| n)
    }
    fn u16(&mut self) -> Read<u16> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Read<u32> {
        self.array().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Read<u64> {
        self.array().map(u64::from_le_bytes)
    }
    /// A number that is one, and not less than nothing.
    fn f32(&mut self) -> Read<f32> {
        let n = self.array().map(f32::from_le_bytes)?;
        is(n.is_finite() && n >= 0.)?;
        Ok(n)
    }
    /// No more than `most` of anything.
    fn count(&mut self, most: usize) -> Read<usize> {
        let count = self.u32()? as usize;
        is(count <= most)?;
        Ok(count)
    }
    fn gap(&mut self) -> Read<Option<Gap>> {
        match self.u8()? {
            0 => Ok(None),
            code => Gap::of(code).map(Some).ok_or(Unreadable::Broken),
        }
    }
    fn name(&mut self) -> Read<Name> {
        let how = self.u8()?;
        if how == 4 {
            return Ok(None);
        }
        is(how < 4)?;
        let long = usize::from(self.u16()?);
        let units: Vec<u16> = match how & 2 == 0 {
            true => self.bytes(long)?.iter().map(|b| u16::from(*b)).collect(),
            false => {
                let bytes = self.bytes(long * 2)?.chunks_exact(2);
                bytes.map(|b| u16::from_le_bytes([b[0], b[1]])).collect()
            }
        };
        Ok(Some(Arc::new(Outside::again(&units, how & 1 == 1))))
    }
    fn end(self) -> Read<()> {
        is(self.0.is_empty())
    }
}

fn is(right: bool) -> Read<()> {
    match right {
        true => Ok(()),
        false => Err(Unreadable::Broken),
    }
}

impl Segment {
    pub fn new(about: About) -> Segment {
        Segment {
            about,
            times: Vec::new(),
            columns: Vec::new(),
            programs: Vec::new(),
            tops: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    pub fn push(&mut self, minute: Minute) {
        let count = self.len();
        self.times.push(minute.time);
        for part in minute.items {
            let lines = part.key.kind.lines();
            let at = self.columns.iter().position(|c| c.key == part.key);
            let at = at.unwrap_or_else(|| {
                self.columns.push(Column {
                    key: part.key,
                    name: None,
                    cells: vec![Cell::Gap(Gap::Absent); count * lines],
                    more: vec![0; count],
                });
                self.columns.len() - 1
            });
            let column = &mut self.columns[at];
            // What it is called may be another by now, or was not known before.
            column.name = part.name.or_else(|| column.name.take());
            column.cells.extend(part.cells);
            column.cells.resize((count + 1) * lines, Cell::Gap(Gap::Absent));
            column.more.push(part.more);
        }
        for column in &mut self.columns {
            let lines = column.key.kind.lines();
            column.cells.resize((count + 1) * lines, Cell::Gap(Gap::Absent));
            column.more.resize(count + 1, 0);
        }
        let mut places = Vec::with_capacity(minute.programs.len());
        for program in minute.programs {
            let at = self.programs.iter().position(|p| *p == program);
            places.push(at.unwrap_or_else(|| {
                self.programs.push(program);
                self.programs.len() - 1
            }) as u16);
        }
        let mut tops = minute.tops;
        for busy in tops.iter_mut().flat_map(|t| &mut t.all) {
            busy.program = places[usize::from(busy.program)];
        }
        self.tops.push(tops);
    }

    /// Without its first `count` minutes, of which there have to be more.
    pub fn without(&self, count: usize) -> Segment {
        let mut rest = Segment::new(About {
            first: self.about.first + count as u64,
            ..self.about.clone()
        });
        (count..self.len()).for_each(|n| rest.push(self.minute(n)));
        rest
    }

    pub fn minute(&self, n: usize) -> Minute {
        let part = |column: &Column| {
            let lines = column.key.kind.lines();
            let cells = column.cells[n * lines..(n + 1) * lines].to_vec();
            let is_there = cells.iter().any(|c| *c != Cell::Gap(Gap::Absent));
            is_there.then(|| Part {
                key: column.key,
                name: column.name.clone(),
                cells,
                more: column.more[n],
            })
        };
        let (programs, tops) = programs_of(&self.programs, &self.tops[n]);
        Minute {
            time: self.times[n],
            items: self.columns.iter().filter_map(part).collect(),
            programs,
            tops,
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut meta = Writer(Vec::new());
        meta.u64(self.about.first);
        meta.bytes(&self.about.salt);
        // No range is nothing.
        meta.u32(self.about.agreed.unwrap_or_default());
        meta.u8(self.about.after.map_or(0, |g| g as u8));
        let mut boots: Vec<u64> = self.times.iter().map(|t| t.boot).collect();
        boots.extend(self.programs.iter().map(|p| p.boot));
        boots.sort_unstable();
        boots.dedup();
        let boot = |of: u64| boots.binary_search(&of).unwrap_or_default() as u16;
        meta.u32(boots.len() as u32);
        boots.iter().for_each(|b| meta.u64(*b));

        let mut times = Writer(Vec::new());
        times.u32(self.len() as u32);
        for time in &self.times {
            times.u64(time.at as u64);
            times.u32(time.minute);
            times.u32(time.run);
            times.u16(boot(time.boot));
            times.u8(time.seconds);
            times.u8(time.before.map_or(0, |g| g as u8));
        }

        let mut items = Writer(Vec::new());
        items.u32(self.columns.len() as u32);
        for column in &self.columns {
            items.u8(column.key.kind as u8);
            items.u64(column.key.id);
            items.name(&column.name);
        }

        let mut programs = Writer(Vec::new());
        programs.u32(self.programs.len() as u32);
        let (mut names, mut places) = (Vec::new(), HashMap::new());
        let mut own = Vec::with_capacity(self.programs.len());
        for program in &self.programs {
            own.push(*places.entry(&program.name).or_insert_with(|| {
                names.push(&program.name);
                names.len() as u16 - 1
            }));
        }
        programs.u32(names.len() as u32);
        names.into_iter().for_each(|n| programs.name(n));
        for (program, name) in self.programs.iter().zip(own) {
            programs.u32(program.pid);
            programs.u64(program.created);
            programs.u16(boot(program.boot));
            programs.u16(name);
        }

        let mut tops = Writer(Vec::new());
        for top in self.tops.iter().flatten() {
            tops.u16(top.uncounted);
            tops.u8(top.all.len() as u8);
            for busy in &top.all {
                tops.u16(busy.program);
                tops.f32(busy.average);
                tops.u8(busy.seconds);
            }
        }

        let mut sections = vec![meta.0, times.0, items.0, programs.0, tops.0];
        for column in &self.columns {
            let mut values = Writer(Vec::new());
            for cell in &column.cells {
                match *cell {
                    Cell::Value {
                        average,
                        most,
                        seconds,
                    } => {
                        values.f32(average);
                        values.f32(most);
                        values.u8(seconds);
                    }
                    Cell::Gap(gap) => {
                        values.u64(0);
                        values.u8(GAP + gap as u8);
                    }
                }
            }
            if column.key.kind.has_more() {
                column.more.iter().for_each(|n| values.u64(*n));
            }
            sections.push(values.0);
        }
        whole(&sections)
    }

    pub fn read(bytes: &[u8]) -> Read<Segment> {
        let head = match Head::read(bytes)? {
            Begun::Whole(head) => head,
            Begun::More(_) => return Err(Unreadable::Broken),
        };
        let part = |place: Place| {
            let at = place.at as usize;
            bytes
                .get(at..at + place.long as usize)
                .ok_or(Unreadable::Broken)
        };
        let (programs, tops) = head.programs(part(head.programs)?, part(head.tops)?)?;
        let mut columns = Vec::with_capacity(head.items.len());
        let mut end = head.tops;
        for (key, name, place) in &head.items {
            let (cells, more) = head.values(*key, *place, part(*place)?)?;
            columns.push(Column {
                key: *key,
                name: name.clone(),
                cells,
                more,
            });
            end = *place;
        }
        is((end.at + end.long) as usize == bytes.len())?;
        Ok(Segment {
            about: head.about,
            times: head.times,
            columns,
            programs,
            tops,
        })
    }
}

/// Those of one minute, and the busiest by their places among these.
pub fn programs_of(all: &[Program], tops: &[Top; MEASURES]) -> (Vec<Program>, [Top; MEASURES]) {
    let (mut own, mut tops) = (Vec::<u16>::new(), tops.clone());
    for busy in tops.iter_mut().flat_map(|t| &mut t.all) {
        let at = own.iter().position(|p| *p == busy.program);
        busy.program = at.unwrap_or_else(|| {
            own.push(busy.program);
            own.len() - 1
        }) as u16;
    }
    let own = own.iter().map(|p| all[usize::from(*p)].clone());
    (own.collect(), tops)
}

/// The sections with what comes before them.
fn whole(sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Writer(MAGIC.to_vec());
    out.u32(VERSION);
    out.u32(sections.len() as u32);
    let mut at = table(sections.len());
    for section in sections {
        out.u32(at as u32);
        out.u32(section.len() as u32);
        out.u32(crc32fast::hash(section));
        at += section.len();
    }
    let crc = crc32fast::hash(&out.0);
    out.u32(crc);
    sections.iter().for_each(|s| out.bytes(s));
    out.0
}

/// How long all before the first section is.
fn table(count: usize) -> usize {
    MAGIC.len() + 8 + count * 12 + 4
}

impl Head {
    /// From the beginning of a file, or all of it.
    pub fn read(bytes: &[u8]) -> Read<Begun> {
        let mut from = Reader(bytes);
        is(from.array()? == *MAGIC)?;
        match from.u32()? {
            VERSION => {}
            later if later > VERSION => return Err(Unreadable::Newer),
            _ => return Err(Unreadable::Broken),
        }
        let count = from.count(FIRST + ITEMS)?;
        is(count >= FIRST)?;
        let long = table(count);
        if bytes.len() < long {
            return Ok(Begun::More(long as u64 + HEAD));
        }
        let mut places = Vec::with_capacity(count);
        let mut at = long as u32;
        for _ in 0..count {
            let place = Place {
                at: from.u32()?,
                long: from.u32()?,
                crc: from.u32()?,
            };
            is(place.at == at)?;
            at = at.checked_add(place.long).ok_or(Unreadable::Broken)?;
            places.push(place);
        }
        is(from.u32()? == crc32fast::hash(&bytes[..long - 4]))?;
        let end = (places[2].at + places[2].long) as usize;
        if bytes.len() < end {
            return Ok(Begun::More(end as u64));
        }
        let part = |n: usize| {
            let place: Place = places[n];
            let bytes = &bytes[place.at as usize..(place.at + place.long) as usize];
            is(crc32fast::hash(bytes) == place.crc).map(|()| Reader(bytes))
        };

        let mut meta = part(0)?;
        let about = About {
            first: meta.u64()?,
            salt: meta.array()?,
            agreed: Some(meta.u32()?).filter(|n| *n > 0),
            after: meta.gap()?,
        };
        let boots = meta.count(1 << 16)?;
        let boots: Vec<u64> = (0..boots).map(|_| meta.u64()).collect::<Read<_>>()?;
        meta.end()?;

        let mut times = part(1)?;
        let minutes = times.count(LONG)?;
        is(minutes > 0)?;
        let time = |_| {
            let (at, minute, run) = (times.u64()? as i64, times.u32()?, times.u32()?);
            let boot = boots.get(usize::from(times.u16()?));
            let time = Time {
                at,
                minute,
                run,
                boot: *boot.ok_or(Unreadable::Broken)?,
                seconds: times.u8()?,
                before: times.gap()?,
            };
            is(time.seconds <= 60).map(|()| time)
        };
        let all: Vec<Time> = (0..minutes).map(time).collect::<Read<_>>()?;
        times.end()?;

        let mut from = part(2)?;
        is(from.count(ITEMS)? == count - FIRST)?;
        let mut items: Vec<(Key, Name, Place)> = Vec::with_capacity(count - FIRST);
        for place in &places[FIRST..] {
            let kind = from.u8()?;
            let kind = Kind::ALL.into_iter().find(|k| *k as u8 == kind);
            let key = Key {
                kind: kind.ok_or(Unreadable::Broken)?,
                id: from.u64()?,
            };
            is(items.iter().all(|(k, ..)| *k != key))?;
            items.push((key, from.name()?, *place));
        }
        from.end()?;
        Ok(Begun::Whole(Box::new(Head {
            about,
            times: all,
            items,
            boots,
            programs: places[3],
            tops: places[4],
        })))
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// Where the programs and the busiest are, one after the other.
    pub fn place_of_programs(&self) -> (u32, u32) {
        (self.programs.at, self.programs.long + self.tops.long)
    }

    /// `bytes` is what is there.
    pub fn both(&self, bytes: &[u8]) -> Read<(Vec<Program>, Vec<[Top; MEASURES]>)> {
        let (programs, tops) = bytes
            .split_at_checked(self.programs.long as usize)
            .ok_or(Unreadable::Broken)?;
        self.programs(programs, tops)
    }

    fn programs(&self, bytes: &[u8], tops: &[u8]) -> Read<(Vec<Program>, Vec<[Top; MEASURES]>)> {
        is(crc32fast::hash(bytes) == self.programs.crc && crc32fast::hash(tops) == self.tops.crc)?;
        let mut from = Reader(bytes);
        let most = LONG * MEASURES * BUSIEST;
        let (count, names) = (from.count(most)?, from.count(most)?);
        let names: Vec<Name> = (0..names).map(|_| from.name()).collect::<Read<_>>()?;
        let program = |_| {
            let (pid, created) = (from.u32()?, from.u64()?);
            let boot = self.boots.get(usize::from(from.u16()?));
            let name = names.get(usize::from(from.u16()?));
            Ok(Program {
                pid,
                created,
                boot: *boot.ok_or(Unreadable::Broken)?,
                name: name.ok_or(Unreadable::Broken)?.clone(),
            })
        };
        let programs: Vec<Program> = (0..count).map(program).collect::<Read<_>>()?;
        from.end()?;

        let mut from = Reader(tops);
        let mut top = || {
            let uncounted = from.u16()?;
            let count = usize::from(from.u8()?);
            is(count <= BUSIEST)?;
            let busy = |_| {
                let busy = Busy {
                    program: from.u16()?,
                    average: from.f32()?,
                    seconds: from.u8()?,
                };
                is(usize::from(busy.program) < programs.len() && busy.seconds <= 60)?;
                Ok(busy)
            };
            let all = (0..count).map(busy).collect::<Read<_>>()?;
            Ok(Top { all, uncounted })
        };
        let mut minute = || Ok([top()?, top()?, top()?]);
        let tops = (0..self.len()).map(|_| minute()).collect::<Read<_>>()?;
        from.end()?;
        Ok((programs, tops))
    }

    /// Those of one item, of which `bytes` is what is there.
    pub fn values(&self, key: Key, place: Place, bytes: &[u8]) -> Read<(Vec<Cell>, Vec<u64>)> {
        is(crc32fast::hash(bytes) == place.crc)?;
        let mut from = Reader(bytes);
        let mut cells = Vec::with_capacity(self.len() * key.kind.lines());
        for _ in 0..self.len() * key.kind.lines() {
            let (average, most, seconds) = (from.f32()?, from.f32()?, from.u8()?);
            cells.push(match seconds.checked_sub(GAP) {
                None => {
                    is(seconds <= 60)?;
                    Cell::Value {
                        average,
                        most,
                        seconds,
                    }
                }
                Some(gap) => Cell::Gap(Gap::of(gap).ok_or(Unreadable::Broken)?),
            });
        }
        let more = match key.kind.has_more() {
            true => (0..self.len()).map(|_| from.u64()).collect::<Read<_>>()?,
            false => vec![0; self.len()],
        };
        from.end()?;
        Ok((cells, more))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::metrics::outside;

    pub fn name(text: &str) -> Name {
        Some(Arc::new(Outside::of(text, outside::LONG)))
    }

    pub fn value(average: f32, most: f32, seconds: u8) -> Cell {
        Cell::Value {
            average,
            most,
            seconds,
        }
    }

    pub fn about(first: u64) -> About {
        About {
            first,
            salt: [7; 16],
            agreed: Some(720 * 60),
            after: None,
        }
    }

    /// The `n`th of a run, by which all that is in it can be told.
    pub fn minute(n: u32) -> Minute {
        let part = |key, cells, more| Part {
            key,
            name: name("以太网"),
            cells,
            more,
        };
        let disk = Key {
            kind: Kind::Disk,
            id: 5,
        };
        let mut items = vec![
            part(
                Key::only(Kind::Processors),
                vec![value(n as f32 / 256., 1., 60)],
                0,
            ),
            part(
                Key::only(Kind::Memory),
                vec![value(1e9, 2e9, 60)],
                (16 << 30) + u64::from(n),
            ),
        ];
        if n % 3 == 1 {
            let cells = vec![
                Cell::Gap(Gap::DeviceAsleep),
                value(0., 0., 30),
                value(3., 4., 1),
            ];
            items.push(part(disk, cells, 0));
        }
        let program = |pid, text| Program {
            pid,
            created: 1 << 60 | u64::from(n / 7),
            boot: 11,
            name: name(text),
        };
        let busy = |program, average| Busy {
            program,
            average,
            seconds: 60,
        };
        Minute {
            time: Time {
                at: 1_798_450_200_000 + i64::from(n) * 60_000,
                minute: n,
                run: 3,
                boot: 11,
                seconds: 60,
                before: (n % 10 == 0).then_some(Gap::Slept),
            },
            items,
            programs: vec![program(4 + n, "a.exe"), program(9, "\u{202e}程序")],
            tops: [
                Top {
                    all: vec![busy(0, 0.5), busy(1, 0.25)],
                    uncounted: 2,
                },
                Top::default(),
                Top {
                    all: vec![busy(1, 7.)],
                    uncounted: n as u16,
                },
            ],
        }
    }

    pub fn segment(first: u64, count: u32) -> Segment {
        let mut segment = Segment::new(about(first));
        (0..count).for_each(|n| segment.push(minute(first as u32 + n)));
        segment
    }

    #[test]
    fn what_is_written_is_what_is_read() {
        let segment = segment(100, 60);
        let bytes = segment.bytes();
        let again = Segment::read(&bytes).unwrap();
        assert_eq!(again, segment);
        assert_eq!(again.bytes(), bytes);
        for n in 0..60 {
            assert_eq!(again.minute(n as usize), minute(100 + n));
        }
        // The same minutes, whatever was before them.
        let rest = segment.without(23);
        assert_eq!((rest.about.first, rest.len()), (123, 37));
        for n in 0..37 {
            assert_eq!(rest.minute(n as usize), minute(123 + n));
        }
        assert!(rest.bytes().len() < bytes.len());
        assert_eq!(Segment::read(&rest.bytes()), Ok(rest));
    }

    #[test]
    fn the_beginning_says_where_the_rest_is() {
        let segment = segment(0, 60);
        let bytes = segment.bytes();
        let Ok(Begun::More(needed)) = Head::read(&bytes[..120]) else {
            panic!("it is not enough");
        };
        let Ok(Begun::Whole(head)) = Head::read(&bytes[..needed as usize]) else {
            panic!("it is enough");
        };
        assert_eq!(head.times, segment.times);
        for ((key, _, place), column) in head.items.iter().zip(&segment.columns) {
            let own = &bytes[place.at as usize..(place.at + place.long) as usize];
            let (cells, more) = head.values(*key, *place, own).unwrap();
            assert_eq!((&cells, &more), (&column.cells, &column.more));
        }
        let (at, long) = head.place_of_programs();
        let both = head.both(&bytes[at as usize..(at + long) as usize]);
        assert_eq!(both, Ok((segment.programs, segment.tops)));
    }

    #[test]
    fn no_change_of_any_byte_goes_unseen_and_none_breaks_the_program() {
        let bytes = segment(0, 5).bytes();
        for at in 0..bytes.len() {
            let mut other = bytes.clone();
            other[at] ^= 0x55;
            assert!(Segment::read(&other).is_err(), "at {at}");
            assert!(Segment::read(&bytes[..at]).is_err(), "cut at {at}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Segment::read(&longer).is_err());
        assert!(Segment::read(&vec![0; bytes.len()]).is_err());
        let mut newer = bytes;
        newer[8] = 2;
        assert_eq!(Segment::read(&newer), Err(Unreadable::Newer));
    }

    /// Numbers that no version writes, with the right sum.
    #[test]
    fn what_makes_no_sense_is_not_taken_for_a_value() {
        let mut segment = segment(0, 1);
        for (average, seconds) in [(f32::NAN, 1), (-1., 1), (f32::INFINITY, 1), (1., 61)] {
            segment.columns[0].cells[0] = value(average, 1., seconds);
            assert_eq!(Segment::read(&segment.bytes()), Err(Unreadable::Broken));
        }
        segment.columns[0].cells[0] = value(1., 1., 0);
        assert!(Segment::read(&segment.bytes()).is_ok());
        segment.tops[0][0].all[0].program = 9;
        assert_eq!(Segment::read(&segment.bytes()), Err(Unreadable::Broken));
    }
}

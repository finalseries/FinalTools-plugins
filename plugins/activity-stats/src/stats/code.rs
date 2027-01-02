//! How it is written in a file. Each has what it is and its version in front and a check of all of it at its end, so that one
//! in which so much as one bit is another is known for it. What is read is only taken when it is what would be written for it:
//! in order, each thing once, and no number where there can be none.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use super::day::{
    Began, Boot, Count, Counts, Day, Ended, Flow, Interface, Keys, Minutes, Names, Net, Program,
    Totals, COUNTS, MINUTES, NO_PROGRAM,
};

/// The version of what is written. One that is higher was written by a later version of this program.
pub const VERSION: u8 = 1;
/// The oldest that can be read. Before the first release there is none but that for tests, in which the counts are written
/// with all those that are 0.
pub const OLDEST: u8 = if cfg!(any(test, feature = "trial")) {
    0
} else {
    1
};

const MAGIC: [u8; 8] = *b"ActStats";
const FRONT: usize = MAGIC.len() + 2;
const CHECK: usize = size_of::<u64>();

/// Twice as many as the longest path of Windows has.
const LONGEST_TEXT: u64 = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Index = 1,
    Names,
    Days,
    Keys,
    Copy,
}

/// Why what is there cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Also where it cannot be read at all.
    Damaged,
    /// A later version of this program wrote it (AS-EDGE-206).
    Later,
}

/// CRC-64/XZ. Every change of up to eight bytes in a row is found.
#[derive(Clone, Copy)]
pub struct Check(u64);

static TABLE: [u64; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut of = n as u64;
        let mut bit = 0;
        while bit < 8 {
            of = if of & 1 == 1 {
                (of >> 1) ^ 0xc96c_5795_d787_0f42
            } else {
                of >> 1
            };
            bit += 1;
        }
        table[n] = of;
        n += 1;
    }
    table
};

impl Check {
    pub fn new() -> Check {
        Check(u64::MAX)
    }

    pub fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = TABLE[usize::from(self.0 as u8 ^ byte)] ^ (self.0 >> 8);
        }
    }

    pub fn done(self) -> u64 {
        !self.0
    }

    pub fn of(bytes: &[u8]) -> u64 {
        let mut check = Check::new();
        check.add(bytes);
        check.done()
    }
}

impl Default for Check {
    fn default() -> Check {
        Check::new()
    }
}

/// The check at the end of a file, when it is that of what is in front of it. One of the whole file says nothing: with its own
/// check at the end that is the same for every content.
pub fn check_of(bytes: &[u8]) -> Option<u64> {
    let (content, check) = bytes.split_at_checked(bytes.len().checked_sub(CHECK)?)?;
    let is = Check::of(content);
    (is.to_le_bytes() == check).then_some(is)
}

pub struct Writer {
    bytes: Vec<u8>,
    version: u8,
}

impl Writer {
    pub fn new(kind: Kind) -> Writer {
        Writer::of(kind, VERSION)
    }

    /// For tests: one of an earlier version.
    pub fn of(kind: Kind, version: u8) -> Writer {
        let mut bytes = MAGIC.to_vec();
        bytes.extend([kind as u8, version]);
        Writer { bytes, version }
    }

    /// The bytes so far, without the check.
    pub fn open(self) -> Vec<u8> {
        self.bytes
    }

    pub fn done(mut self) -> Vec<u8> {
        let check = Check::of(&self.bytes);
        self.bytes.extend(check.to_le_bytes());
        self.bytes
    }

    /// Seven bits in each byte, the lowest first.
    pub fn number(&mut self, number: impl Into<u64>) {
        let mut rest = number.into();
        while rest >= 0x80 {
            self.bytes.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        self.bytes.push(rest as u8);
    }

    pub fn many(&mut self, many: usize) {
        self.number(many as u64);
    }

    pub fn fixed(&mut self, number: u64) {
        self.bytes.extend(number.to_le_bytes());
    }

    pub fn day(&mut self, day: Day) {
        self.number(day.0 as u32);
    }

    /// In the units of Windows, of which some make no character: so a path is the same when it is read.
    fn text(&mut self, text: &OsStr) {
        let units: Vec<u16> = text.encode_wide().collect();
        self.many(units.len());
        units
            .iter()
            .for_each(|u| self.bytes.extend(u.to_le_bytes()));
    }

    fn counts(&mut self, counts: &Counts) {
        if self.version > 0 {
            let there = counts.0.iter().enumerate().filter(|(_, n)| **n > 0);
            self.number(there.fold(0u32, |all, (at, _)| all | 1 << at));
        }
        for many in counts.0 {
            if many > 0 || self.version == 0 {
                self.number(many);
            }
        }
    }

    fn minutes(&mut self, of: &Minutes) {
        self.many(of.ranges().len());
        let mut last = 0;
        for (from, to) in of.ranges() {
            self.number(from - last);
            self.number(to - from);
            last = *to;
        }
    }

    fn totals(&mut self, of: &Totals) {
        self.many(of.hours.len());
        for (hour, counts) in &of.hours {
            self.number(*hour);
            self.counts(counts);
        }
        self.many(of.programs.len());
        for (id, counts) in &of.programs {
            self.number(*id);
            self.counts(counts);
        }
        self.many(of.nets.len());
        for (id, net) in &of.nets {
            self.number(*id);
            self.many(net.hours.len());
            for (hour, flow) in &net.hours {
                self.number(*hour);
                self.number(flow.down);
                self.number(flow.up);
            }
            self.minutes(&net.missed);
        }
        of.minutes.iter().for_each(|m| self.minutes(m));
        self.many(of.boots.len());
        for (number, boot) in &of.boots {
            self.number(*number);
            match boot.began {
                Began::NotRecorded => self.number(0u8),
                Began::Unknown => self.number(1u8),
                Began::At(day, minute) => {
                    self.number(2u8);
                    self.day(day);
                    self.number(minute);
                }
            }
            self.number(boot.ended as u8);
            self.number(boot.from);
            self.number(boot.to);
            self.number(boot.on);
            self.number(boot.slept);
        }
    }
}

pub struct Reader<'a> {
    rest: &'a [u8],
    pub version: u8,
}

/// The version of what has this in front.
pub fn version(front: &[u8], kind: Kind) -> Result<u8, Bad> {
    match front.get(..FRONT).and_then(|f| f.strip_prefix(&MAGIC)) {
        Some([of, version]) if *of == kind as u8 && (OLDEST..=u8::MAX).contains(version) => {
            Ok(*version)
        }
        _ => Err(Bad::Damaged),
    }
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], kind: Kind) -> Result<Reader<'a>, Bad> {
        check_of(bytes).ok_or(Bad::Damaged)?;
        let bytes = &bytes[..bytes.len() - CHECK];
        let version = version(bytes, kind)?;
        // The check is at the end of every version, so this one is whole.
        if version > VERSION {
            return Err(Bad::Later);
        }
        let rest = &bytes[FRONT..];
        Ok(Reader { rest, version })
    }

    /// What is inside another, which was looked at as a whole.
    pub fn inside(rest: &'a [u8], version: u8) -> Reader<'a> {
        Reader { rest, version }
    }

    /// Nothing may be left.
    pub fn done(self) -> Result<(), Bad> {
        sound(self.rest.is_empty())
    }

    pub fn left(&self) -> usize {
        self.rest.len()
    }

    pub fn bytes(&mut self, many: usize) -> Result<&'a [u8], Bad> {
        let (of, rest) = self.rest.split_at_checked(many).ok_or(Bad::Damaged)?;
        self.rest = rest;
        Ok(of)
    }

    pub fn long(&mut self) -> Result<u64, Bad> {
        let mut number = 0;
        for at in 0.. {
            let byte = self.bytes(1)?[0];
            let part = u64::from(byte & 0x7f);
            // The tenth has room for one bit. And there is one way to write a number.
            sound(at < 9 || at == 9 && part < 2)?;
            sound(byte != 0 || at == 0)?;
            number |= part << (7 * at);
            if byte & 0x80 == 0 {
                break;
            }
        }
        Ok(number)
    }

    pub fn number<T: TryFrom<u64>>(&mut self) -> Result<T, Bad> {
        T::try_from(self.long()?).map_err(|_| Bad::Damaged)
    }

    pub fn fixed(&mut self) -> Result<u64, Bad> {
        let of = self.bytes(size_of::<u64>())?;
        Ok(u64::from_le_bytes(of.try_into().expect("as long as that")))
    }

    /// How many follow, of which each is a byte at least: so nobody makes room for more than there can be.
    pub fn many(&mut self) -> Result<usize, Bad> {
        let many = self.number()?;
        sound(many <= self.rest.len())?;
        Ok(many)
    }

    pub fn day(&mut self) -> Result<Day, Bad> {
        let day = Day(self.number()?);
        sound(day.is_sound())?;
        Ok(day)
    }

    fn text(&mut self) -> Result<OsString, Bad> {
        let many = self.long()?;
        sound(many <= LONGEST_TEXT)?;
        let units = self.bytes(many as usize * 2)?.as_chunks().0.iter();
        let units: Vec<_> = units.map(|u| u16::from_le_bytes(*u)).collect();
        Ok(OsString::from_wide(&units))
    }

    /// In the order of what they are by, each once.
    fn map<K: Ord, V>(
        &mut self,
        mut key: impl FnMut(&mut Self) -> Result<K, Bad>,
        mut value: impl FnMut(&mut Self) -> Result<V, Bad>,
    ) -> Result<BTreeMap<K, V>, Bad> {
        let mut map = BTreeMap::new();
        for _ in 0..self.many()? {
            let key = key(self)?;
            sound(map.last_key_value().is_none_or(|(last, _)| *last < key))?;
            map.insert(key, value(self)?);
        }
        Ok(map)
    }

    fn counts(&mut self, without: Count) -> Result<Counts, Bad> {
        let mut counts = Counts::default();
        let there: u32 = match self.version {
            0 => (1 << COUNTS) - 1,
            _ => self.number()?,
        };
        sound(there >> COUNTS == 0)?;
        for (at, to) in counts.0.iter_mut().enumerate() {
            if there >> at & 1 == 1 {
                *to = self.long()?;
                sound(*to > 0 || self.version == 0)?;
            }
        }
        sound(counts.get(without) == 0)?;
        Ok(counts)
    }

    fn minutes(&mut self) -> Result<Minutes, Bad> {
        let (many, mut last) = (self.many()?, 0u16);
        let mut ranges = Vec::new();
        for _ in 0..many {
            let from = last.checked_add(self.number()?).ok_or(Bad::Damaged)?;
            let to = from.checked_add(self.number()?).ok_or(Bad::Damaged)?;
            ranges.push((from, to));
            last = to;
        }
        Minutes::of(ranges).ok_or(Bad::Damaged)
    }

    fn hour(&mut self) -> Result<u8, Bad> {
        let hour = self.number()?;
        sound(hour < 24)?;
        Ok(hour)
    }

    fn minute(&mut self) -> Result<u16, Bad> {
        let minute = self.number()?;
        sound(minute < MINUTES)?;
        Ok(minute)
    }

    fn totals(&mut self) -> Result<Totals, Bad> {
        let hours = self.map(Self::hour, |r| r.counts(Count::Unheard))?;
        let programs = self.map(Self::number, |r| r.counts(Count::On))?;
        let nets = self.map(Self::number, |r| {
            let flow = |r: &mut Self| {
                let (down, up) = (r.long()?, r.long()?);
                Ok(Flow { down, up })
            };
            Ok(Net {
                hours: r.map(Self::hour, flow)?,
                missed: r.minutes()?,
            })
        })?;
        let mut minutes: [Minutes; _] = Default::default();
        for of in &mut minutes {
            *of = self.minutes()?;
        }
        let boots = self.map(Self::number, Self::boot)?;
        Ok(Totals {
            hours,
            programs,
            nets,
            minutes,
            boots,
        })
    }

    fn boot(&mut self) -> Result<Boot, Bad> {
        let began = match self.long()? {
            0 => Began::NotRecorded,
            1 => Began::Unknown,
            2 => Began::At(self.day()?, self.minute()?),
            _ => return Err(Bad::Damaged),
        };
        let ended = [Ended::Not, Ended::Off, Ended::Left, Ended::Broken];
        let at: usize = self.number()?;
        Ok(Boot {
            began,
            ended: *ended.get(at).ok_or(Bad::Damaged)?,
            from: self.minute()?,
            to: self.minute()?,
            on: self.long()?,
            slept: self.long()?,
        })
    }
}

/// Or it is damaged.
pub fn sound(is: bool) -> Result<(), Bad> {
    is.then_some(()).ok_or(Bad::Damaged)
}

pub fn days(of: &BTreeMap<Day, Totals>, version: u8) -> Vec<u8> {
    let mut to = Writer::of(Kind::Days, version);
    to.many(of.len());
    for (day, totals) in of {
        to.day(*day);
        to.totals(totals);
    }
    to.done()
}

pub fn read_days(bytes: &[u8]) -> Result<BTreeMap<Day, Totals>, Bad> {
    let mut from = Reader::new(bytes, Kind::Days)?;
    let days = from.map(Reader::day, Reader::totals)?;
    from.done()?;
    Ok(days)
}

pub fn keys(of: &BTreeMap<Day, Keys>) -> Vec<u8> {
    let mut to = Writer::new(Kind::Keys);
    to.many(of.len());
    for (day, keys) in of {
        to.day(*day);
        to.many(keys.len());
        for (key, many) in keys {
            to.number(*key);
            to.number(*many);
        }
    }
    to.done()
}

pub fn read_keys(bytes: &[u8]) -> Result<BTreeMap<Day, Keys>, Bad> {
    let mut from = Reader::new(bytes, Kind::Keys)?;
    let days = from.map(Reader::day, |r| r.map(Reader::number, Reader::long))?;
    from.done()?;
    Ok(days)
}

pub fn names(of: &Names) -> Vec<u8> {
    let mut to = Writer::new(Kind::Names);
    to.many(of.programs.len());
    for (id, program) in &of.programs {
        to.number(*id);
        let Program {
            name,
            file,
            product,
            path,
            package,
        } = program;
        [name, file, product, path, package]
            .iter()
            .for_each(|t| to.text(t));
    }
    to.many(of.nets.len());
    for (id, net) in &of.nets {
        to.number(*id);
        to.text(&net.name);
        to.fixed(net.guid as u64);
        to.fixed((net.guid >> 64) as u64);
        to.number(net.kind);
        to.number(net.is_hardware);
    }
    to.done()
}

pub fn read_names(bytes: &[u8]) -> Result<Names, Bad> {
    let mut from = Reader::new(bytes, Kind::Names)?;
    let id = |r: &mut Reader| {
        let id = r.number()?;
        sound(id != NO_PROGRAM)?;
        Ok(id)
    };
    let programs = from.map(id, |r| {
        Ok(Program {
            name: r.text()?,
            file: r.text()?,
            product: r.text()?,
            path: r.text()?,
            package: r.text()?,
        })
    })?;
    let nets = from.map(id, |r| {
        Ok(Interface {
            name: r.text()?,
            guid: u128::from(r.fixed()?) | u128::from(r.fixed()?) << 64,
            kind: r.number()?,
            is_hardware: r
                .number::<u8>()
                .and_then(|n| sound(n < 2).map(|()| n == 1))?,
        })
    })?;
    from.done()?;
    Ok(Names { programs, nets })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stats::day::{Of, AGAIN};

    pub fn a_day(seed: u64) -> Totals {
        let mut day = Totals::default();
        for hour in [0, 9, 23] {
            let of = [
                (Count::Keys, seed * 7),
                (Count::Distance, 1 << 40),
                (Count::On, 3600),
            ];
            day.hours.insert(hour, Counts::of(&of));
        }
        day.programs.insert(0, Counts::of(&[(Count::Used, 9)]));
        day.programs
            .insert(3, Counts::of(&[(Count::Keys, seed), (Count::Unheard, 2)]));
        let flow = Flow {
            down: u64::MAX,
            up: 0,
        };
        let mut net = Net::default();
        net.hours.insert(5, flow);
        net.missed.add(1, 2);
        day.nets.insert(1, net);
        day.of_mut(Of::Recorded).add(0, 700);
        day.of_mut(Of::Recorded).add(AGAIN + 60, AGAIN + 120);
        day.of_mut(Of::Doubtful).add(600, 601);
        let boot = Boot {
            began: Began::At(Day(3), 77),
            ended: Ended::Broken,
            from: 0,
            to: 700,
            on: 42_000,
            slept: 0,
        };
        day.boots.insert(1, boot);
        let began = Began::Unknown;
        day.boots.insert(2, Boot { began, ..boot });
        day
    }

    fn strange() -> Names {
        let long = "\u{6587}".repeat(32_767);
        let texts = [
            "=1+1",
            "+a\"b\"",
            "\u{202e}gpj.exe",
            "\r\n\0\u{7}",
            "\u{1f600}",
            &long,
            "",
        ];
        let mut names = Names::default();
        for (id, text) in (1..).zip(texts) {
            let program = Program {
                name: text.into(),
                path: text.into(),
                // Half of a character, which a file may have in its name.
                file: OsString::from_wide(&[0xd83d, 65]),
                ..Program::default()
            };
            names.programs.insert(id, program);
        }
        let net = Interface {
            name: "Wi-Fi".into(),
            guid: 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef,
            kind: 71,
            is_hardware: true,
        };
        names.nets.insert(1, net);
        names
    }

    #[test]
    fn the_check_is_the_one_that_is_known() {
        assert_eq!(Check::of(b"123456789"), 0x995d_c9bb_df19_39fa);
        let of = |key| {
            let day = BTreeMap::from([(Day(3), Keys::from([(key, 1)]))]);
            check_of(&keys(&day)).unwrap()
        };
        assert_ne!(of(1), of(2), "each content has its own");
        assert_eq!((check_of(b"1234567"), check_of(b"12345678")), (None, None));
    }

    #[test]
    fn what_is_read_is_what_was_written() {
        let all: BTreeMap<_, _> = [(Day(3), a_day(1)), (Day::LAST, a_day(u64::MAX / 7))].into();
        for version in [0, VERSION] {
            assert_eq!(read_days(&days(&all, version)), Ok(all.clone()));
        }
        let pressed = BTreeMap::from([(Day(3), Keys::from([(0, 1), (0xe05b, u64::MAX)]))]);
        assert_eq!(read_keys(&keys(&pressed)), Ok(pressed));
        assert_eq!(read_names(&names(&strange())), Ok(strange()));
    }

    /// AS-SAFE-14: any bit that is another, and anything that is missing or too much, is known.
    #[test]
    fn nothing_that_was_changed_is_taken_for_whole() {
        let bytes = days(&BTreeMap::from([(Day(3), a_day(1))]), VERSION);
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut other = bytes.clone();
                other[at] ^= 1 << bit;
                assert_eq!(read_days(&other), Err(Bad::Damaged), "{at} {bit}");
            }
            assert_eq!(read_days(&bytes[..at]), Err(Bad::Damaged));
        }
        let longer: Vec<_> = bytes.iter().copied().chain([0]).collect();
        assert_eq!(read_days(&longer), Err(Bad::Damaged));
        assert_eq!(
            read_keys(&bytes),
            Err(Bad::Damaged),
            "it is of another kind"
        );
    }

    /// With a check that is right: somebody may have made it so.
    #[test]
    fn what_makes_no_sense_is_not_taken() {
        let written = |write: &dyn Fn(&mut Writer)| {
            let mut to = Writer::new(Kind::Keys);
            write(&mut to);
            read_keys(&to.done())
        };
        let numbers =
            |all: &'static [u64]| move |to: &mut Writer| all.iter().for_each(|n| to.number(*n));
        assert!(written(&numbers(&[1, 3, 1, 4, 5])).is_ok());
        for all in [
            // Two days of which the second is no later, two keys that are the same.
            &[2, 3, 0, 3, 0][..],
            &[1, 3, 2, 4, 5, 4, 5],
            // A day there is not, a key there cannot be, more than there is, and something behind it.
            &[1, 5_000_000, 0],
            &[1, 3, 1, 70_000, 5],
            &[u64::MAX],
            &[1, 3, 0, 0],
        ] {
            assert_eq!(
                written(&|to| all.iter().for_each(|n| to.number(*n))),
                Err(Bad::Damaged),
                "{all:?}"
            );
        }
        // One more way to write 3, and a number that is too high.
        assert!(written(&|to| to.bytes.extend([1, 0x83, 0, 0])).is_err());
        assert!(written(&|to| to.bytes.extend([[0xff; 9].as_slice(), &[2]].concat())).is_err());
    }

    #[test]
    fn a_later_version_is_known_for_it() {
        let later = |version| Writer::of(Kind::Keys, version).done();
        assert_eq!(read_keys(&later(VERSION + 1)), Err(Bad::Later));
        let mut broken = later(VERSION + 1);
        broken[FRONT] ^= 1;
        assert_eq!(read_keys(&broken), Err(Bad::Damaged));
    }
}

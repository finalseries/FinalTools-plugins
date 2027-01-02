//! The files that are one content. Each is written once and never changed: what is saved goes into new files, then the index
//! that names them takes the place of the one before, in one step, and then the old ones go. So whatever ends the program or
//! the computer meets the whole content before or the whole content after (AS-REQ-209, AS-SAFE-13).
//!
//! The days that are written to again and again are in a file of their own, and each of the others has a month: so what is
//! saved in a minute is small, however many years there are, and little of it has to be in the memory.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::time::{Duration, SystemTime};

use super::code::{self, sound, Bad, Kind, Reader, Writer, VERSION};
use super::day::{add_keys, Day, Keys, Month, Names, News, Totals, NO_PROGRAM};
use super::sum::Sum;
use crate::disk::{Content, Folder};

pub const INDEX: &str = "index.dat";
/// Longer than either can be.
pub const LONGEST_INDEX: u64 = 4 << 20;
pub const LONGEST_PART: u64 = 256 << 20;

/// Another program has a file for a moment.
const TRIES: u32 = 5;
const BETWEEN: Duration = Duration::from_millis(50);

/// What a file is of, in the order in which they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    Names,
    /// The days of which more may come, and those of other months are not in both.
    Recent,
    RecentKeys,
    Days(Month),
    Keys(Month),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub what: What,
    /// That of the index it came with.
    pub generation: u64,
    pub long: u64,
    pub check: u64,
}

impl Part {
    pub fn name(&self) -> String {
        name(self.what, self.generation)
    }
}

fn name(what: What, generation: u64) -> String {
    match what {
        What::Names => format!("names.{generation}.dat"),
        What::Recent => format!("recent.{generation}.dat"),
        What::RecentKeys => format!("recent-keys.{generation}.dat"),
        What::Days(month) => format!("days-{month}.{generation}.dat"),
        What::Keys(month) => format!("keys-{month}.{generation}.dat"),
    }
}

/// Whether a file of the folder is one of these, of any time.
pub fn is_own(of: &str) -> bool {
    let read = || {
        let (what, generation) = of.strip_suffix(".dat")?.rsplit_once('.')?;
        let month = |text: &str| {
            let (year, month) = text.rsplit_once('-')?;
            let (year, month): (i32, i32) = (year.parse().ok()?, month.parse().ok()?);
            Some(Month(year.checked_mul(12)?.checked_add(month - 1)?))
        };
        let what = match what {
            "names" => What::Names,
            "recent" => What::Recent,
            "recent-keys" => What::RecentKeys,
            _ => match what.split_once('-')? {
                ("days", of) => What::Days(month(of)?),
                ("keys", of) => What::Keys(month(of)?),
                _ => return None,
            },
        };
        Some(name(what, generation.parse().ok()?) == of)
    };
    of == INDEX || read() == Some(true)
}

/// The last time it was saved while the clock may have been wrong (AS-REQ-216).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Doubt {
    /// In minutes since 1970.
    pub at: u64,
    /// How long the computer had been on, in minutes, with the time it slept.
    pub on: u64,
}

/// Since a content of an earlier version was made one of this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    /// The number of the copy of what there was.
    pub copy: u64,
    /// On which something was recorded since (AS-REQ-221).
    pub days: BTreeSet<Day>,
}

/// What is kept with what was counted. Times are in minutes since 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// When it was last saved, and the clock was not in doubt.
    pub saved: Option<u64>,
    /// None when it was not in doubt the last time.
    pub doubt: Option<Doubt>,
    /// Until when the single keys are there (AS-REQ-1010).
    pub keys_until: Option<u64>,
    pub converted: Option<Converted>,
    /// On which days no copy could be made, since the last one that could.
    pub without_copy: BTreeSet<Day>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub version: u8,
    pub generation: u64,
    pub meta: Meta,
    pub parts: Vec<Part>,
}

fn optional(to: &mut Writer, of: Option<u64>) {
    to.many(of.iter().len());
    of.iter().for_each(|n| to.number(*n));
}

fn read_optional(from: &mut Reader) -> Result<Option<u64>, Bad> {
    match from.long()? {
        0 => Ok(None),
        1 => Ok(Some(from.long()?)),
        _ => Err(Bad::Damaged),
    }
}

fn write_days(to: &mut Writer, of: &BTreeSet<Day>) {
    to.many(of.len());
    of.iter().for_each(|d| to.day(*d));
}

fn read_days(from: &mut Reader) -> Result<BTreeSet<Day>, Bad> {
    let mut days = BTreeSet::new();
    for _ in 0..from.many()? {
        let day = from.day()?;
        sound(days.last().is_none_or(|last| *last < day))?;
        days.insert(day);
    }
    Ok(days)
}

impl Index {
    pub fn bytes(&self) -> Vec<u8> {
        let mut to = Writer::of(Kind::Index, self.version);
        to.number(self.generation);
        let meta = &self.meta;
        optional(&mut to, meta.saved);
        optional(&mut to, meta.doubt.map(|d| d.at));
        optional(&mut to, meta.doubt.map(|d| d.on));
        optional(&mut to, meta.keys_until);
        optional(&mut to, meta.converted.as_ref().map(|c| c.copy));
        write_days(
            &mut to,
            &meta
                .converted
                .as_ref()
                .map(|c| c.days.clone())
                .unwrap_or_default(),
        );
        write_days(&mut to, &meta.without_copy);
        to.many(self.parts.len());
        for part in &self.parts {
            let (what, month) = match part.what {
                What::Names => (0u8, None),
                What::Recent => (1, None),
                What::RecentKeys => (2, None),
                What::Days(month) => (3, Some(month)),
                What::Keys(month) => (4, Some(month)),
            };
            to.number(what);
            month.iter().for_each(|m| to.number(m.0 as u32));
            to.number(part.generation);
            to.number(part.long);
            to.fixed(part.check);
        }
        to.done()
    }

    pub fn read(bytes: &[u8]) -> Result<Index, Bad> {
        let mut from = Reader::new(bytes, Kind::Index)?;
        let version = from.version;
        let generation = from.long()?;
        let saved = read_optional(&mut from)?;
        let doubt = match (read_optional(&mut from)?, read_optional(&mut from)?) {
            (Some(at), Some(on)) => Some(Doubt { at, on }),
            (None, None) => None,
            _ => return Err(Bad::Damaged),
        };
        let keys_until = read_optional(&mut from)?;
        let (copy, days) = (read_optional(&mut from)?, read_days(&mut from)?);
        sound(copy.is_some() || days.is_empty())?;
        let meta = Meta {
            saved,
            doubt,
            keys_until,
            converted: copy.map(|copy| Converted { copy, days }),
            without_copy: read_days(&mut from)?,
        };
        let mut parts: Vec<Part> = Vec::new();
        for _ in 0..from.many()? {
            let month = |from: &mut Reader| {
                let month = Month(from.number()?);
                sound(month.is_sound()).map(|()| month)
            };
            let what = match from.long()? {
                0 => What::Names,
                1 => What::Recent,
                2 => What::RecentKeys,
                3 => What::Days(month(&mut from)?),
                4 => What::Keys(month(&mut from)?),
                _ => return Err(Bad::Damaged),
            };
            let part = Part {
                what,
                generation: from.long()?,
                long: from.long()?,
                check: from.fixed()?,
            };
            sound(parts.last().is_none_or(|last| last.what < what))?;
            sound(part.generation <= generation && part.long <= LONGEST_PART)?;
            parts.push(part);
        }
        from.done()?;
        Ok(Index {
            version,
            generation,
            meta,
            parts,
        })
    }
}

/// A content that was looked at from its first byte to its last.
pub struct Whole {
    pub index: Index,
    pub names: Names,
    pub recent: BTreeMap<Day, Totals>,
    pub recent_keys: BTreeMap<Day, Keys>,
    pub sum: Sum,
}

/// Looks at all of it. `read` gives the files, which are asked for in the order of the index, one after the other.
pub fn look(
    index: &[u8],
    mut read: impl FnMut(&Part) -> Result<Vec<u8>, Bad>,
) -> Result<Whole, Bad> {
    let mut whole = Whole {
        index: Index::read(index)?,
        names: Names::default(),
        recent: BTreeMap::new(),
        recent_keys: BTreeMap::new(),
        sum: Sum::default(),
    };
    for part in &whole.index.parts {
        let bytes = read(part)?;
        sound(bytes.len() as u64 == part.long && code::check_of(&bytes) == Some(part.check))?;
        match part.what {
            What::Names => whole.names = code::read_names(&bytes)?,
            What::Recent | What::Days(_) => {
                let days = code::read_days(&bytes)?;
                sound(are_named(&days, &whole.names))?;
                days.iter()
                    .for_each(|(day, totals)| whole.sum.add_day(*day, totals));
                match part.what {
                    What::Days(month) => is_month(&days, month, &whole.recent)?,
                    _ => whole.recent = days,
                }
            }
            What::RecentKeys | What::Keys(_) => {
                let days = code::read_keys(&bytes)?;
                days.iter()
                    .for_each(|(day, keys)| whole.sum.add_keys(*day, keys));
                match part.what {
                    What::Keys(month) => is_month(&days, month, &whole.recent_keys)?,
                    _ => whole.recent_keys = days,
                }
            }
        }
    }
    Ok(whole)
}

/// What each number in them is of is known.
fn are_named(days: &BTreeMap<Day, Totals>, names: &Names) -> bool {
    days.values().all(|of| {
        let mut programs = of.programs.keys().filter(|id| **id != NO_PROGRAM);
        programs.all(|id| names.programs.contains_key(id))
            && of.nets.keys().all(|id| names.nets.contains_key(id))
    })
}

/// Whether what is about to be written would be taken when it is read: each file by itself, and with the names there are
/// then. What is not must not take the place of what is. Gives the bytes of the index.
fn would_be_taken(index: &Index, files: &Files, names: &Names) -> Result<Vec<u8>, Bad> {
    let bytes = index.bytes();
    sound(bytes.len() as u64 <= LONGEST_INDEX && Index::read(&bytes)? == *index)?;
    for (what, content) in files {
        let Some(content) = content else { continue };
        match what {
            What::Names => sound(code::read_names(content)? == *names)?,
            What::Recent | What::Days(_) => {
                let days = code::read_days(content)?;
                sound(are_named(&days, names))?;
                if let What::Days(month) = what {
                    is_month(&days, *month, &BTreeMap::new())?;
                }
            }
            What::RecentKeys | What::Keys(_) => {
                let days = code::read_keys(content)?;
                if let What::Keys(month) = what {
                    is_month(&days, *month, &BTreeMap::new())?;
                }
            }
        }
    }
    Ok(bytes)
}

/// No day is counted twice.
fn is_month<T>(
    days: &BTreeMap<Day, T>,
    month: Month,
    recent: &BTreeMap<Day, T>,
) -> Result<(), Bad> {
    let fits = |day: &Day| day.month() == month && !recent.contains_key(day);
    sound(!days.is_empty() && days.keys().all(fits))
}

/// Why nothing was saved.
#[derive(Debug)]
pub enum Refused {
    /// What is there is not what was left there: somebody removed it or put something else in its place (AS-EDGE-207).
    Changed,
    Failed(io::Error),
}

impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Refused {
        Refused::Failed(e)
    }
}

impl Refused {
    /// Of a file that the index names.
    fn of_part(e: io::Error) -> Refused {
        match e.kind() {
            ErrorKind::NotFound | ErrorKind::InvalidData => Refused::Changed,
            _ => Refused::Failed(e),
        }
    }
}

/// New files. One without a content is not there any more.
type Files = Vec<(What, Option<Vec<u8>>)>;

/// The content that is written to.
pub struct Set {
    folder: Folder,
    index: Index,
    /// The index as it is on the disk.
    bytes: Vec<u8>,
    names: Names,
    recent: BTreeMap<Day, Totals>,
    recent_keys: BTreeMap<Day, Keys>,
    /// When each file was written, by what the folder says.
    times: BTreeMap<String, SystemTime>,
    /// There may be files in the folder that are of no content any more.
    has_rest: bool,
    /// Each index that may have taken the place of this one, though nobody could say so. Until it is known which is there, all
    /// files stay. What was saved with it is still new to whoever wanted to save it, so the next one is made of this again.
    unsure: Vec<Vec<u8>>,
    /// The highest generation that was written, whatever came of it.
    tried: u64,
}

/// What came of looking for it.
pub enum Found {
    Set(Box<Set>),
    /// There is none.
    Nothing,
    Bad(Bad),
    /// It could not be put where it belongs now. It is whole as it was, and the next try may do it.
    Failed(io::Error),
}

/// The content of a file that may be busy for a moment. None when there is no such file.
pub fn read(folder: &Folder, name: &str, most: u64) -> Result<Option<Vec<u8>>, Bad> {
    for n in 1.. {
        match folder.read(name, most) {
            Ok(Content::Bytes(bytes)) => return Ok(Some(bytes)),
            Ok(Content::TooBig) => break,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) if n < TRIES => std::thread::sleep(BETWEEN),
            Err(_) => break,
        }
    }
    Err(Bad::Damaged)
}

/// All of the content in a folder, and its index as it is there.
pub fn look_in(folder: &Folder) -> Result<Option<(Whole, Vec<u8>)>, Bad> {
    let Some(bytes) = read(folder, INDEX, LONGEST_INDEX)? else {
        return Ok(None);
    };
    let whole = look(&bytes, |part| {
        read(folder, &part.name(), part.long)?.ok_or(Bad::Damaged)
    })?;
    Ok(Some((whole, bytes)))
}

/// A month, or the days of it, by which files there are.
type Months<T> = BTreeMap<Month, BTreeMap<Day, T>>;

/// Adds what is new to the days that are written to, takes those out of their months that are again, and puts those into
/// theirs to which nothing came. Gives the months that are others then.
fn sort_in<T: Default>(
    recent: &mut BTreeMap<Day, T>,
    news: &BTreeMap<Day, T>,
    add: impl Fn(&mut T, &T),
    mut load: impl FnMut(Month) -> io::Result<BTreeMap<Day, T>>,
) -> io::Result<Months<T>> {
    let (mut months, mut others) = (Months::new(), BTreeSet::new());
    if news.is_empty() {
        return Ok(months);
    }
    let mut month_of = |months: &mut Months<T>, day: Day| -> io::Result<()> {
        if let std::collections::btree_map::Entry::Vacant(to) = months.entry(day.month()) {
            to.insert(load(day.month())?);
        }
        Ok(())
    };
    for (day, more) in news {
        if !recent.contains_key(day) {
            month_of(&mut months, *day)?;
            let before = months.get_mut(&day.month()).and_then(|m| m.remove(day));
            if before.is_some() {
                others.insert(day.month());
            }
            recent.insert(*day, before.unwrap_or_default());
        }
        add(recent.get_mut(day).expect("put there above"), more);
    }
    let over: Vec<_> = recent
        .keys()
        .filter(|d| !news.contains_key(d))
        .copied()
        .collect();
    for day in over {
        month_of(&mut months, day)?;
        let of = recent.remove(&day).expect("one of its keys");
        months.entry(day.month()).or_default().insert(day, of);
        others.insert(day.month());
    }
    months.retain(|m, _| others.contains(m));
    Ok(months)
}

impl Set {
    pub fn open(folder: Folder) -> Found {
        let (whole, bytes) = match look_in(&folder) {
            Ok(Some(of)) => of,
            Ok(None) => return Found::Nothing,
            Err(bad) => return Found::Bad(bad),
        };
        let mut set = Set {
            folder,
            tried: whole.index.generation,
            index: whole.index,
            bytes,
            names: whole.names,
            recent: whole.recent,
            recent_keys: whole.recent_keys,
            times: BTreeMap::new(),
            has_rest: true,
            unsure: Vec::new(),
        };
        set.tidy();
        set.times = set.times_now().unwrap_or_default();
        Found::Set(Box::new(set))
    }

    /// Writes an empty content, where there is none.
    pub fn make(folder: &Folder, meta: Meta) -> io::Result<()> {
        let index = Index {
            version: VERSION,
            generation: 0,
            meta,
            parts: Vec::new(),
        };
        let bytes = would_be_taken(&index, &Files::new(), &Names::default())
            .map_err(|_| ErrorKind::InvalidData)?;
        folder.stage(INDEX, &bytes)?.put_for_good()
    }

    /// The folder has another name now, and the same in it.
    pub fn moved(&mut self, to: Folder) {
        self.folder = to;
    }

    pub fn meta(&self) -> &Meta {
        &self.index.meta
    }

    /// What was saved of one of the last days.
    pub fn recent(&self, day: Day) -> Option<&Totals> {
        self.recent.get(&day)
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    pub fn version(&self) -> u8 {
        self.index.version
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    pub fn index(&self) -> (&Index, &[u8]) {
        (&self.index, &self.bytes)
    }

    fn part(&self, what: What) -> Option<&Part> {
        self.index.parts.iter().find(|p| p.what == what)
    }

    fn load<T>(
        &self,
        what: What,
        decode: impl Fn(&[u8]) -> Result<BTreeMap<Day, T>, Bad>,
    ) -> io::Result<BTreeMap<Day, T>> {
        let Some(part) = self.part(what) else {
            return Ok(BTreeMap::new());
        };
        let damaged = || io::Error::from(ErrorKind::InvalidData);
        match self.folder.read(&part.name(), part.long)? {
            Content::Bytes(bytes) if code::check_of(&bytes) == Some(part.check) => {
                decode(&bytes).map_err(|_| damaged())
            }
            _ => Err(damaged()),
        }
    }

    /// Each day of these that there is anything of, in no order.
    pub fn each_day(
        &self,
        days: std::ops::RangeInclusive<Day>,
        mut see: impl FnMut(Day, &Totals),
    ) -> io::Result<()> {
        for part in &self.index.parts {
            let What::Days(month) = part.what else {
                continue;
            };
            if (days.start().month()..=days.end().month()).contains(&month) {
                let of = self.load(part.what, code::read_days)?;
                of.range(days.clone()).for_each(|(d, t)| see(*d, t));
            }
        }
        self.recent.range(days).for_each(|(d, t)| see(*d, t));
        Ok(())
    }

    /// The same of the single keys that are kept.
    pub fn each_days_keys(
        &self,
        days: std::ops::RangeInclusive<Day>,
        mut see: impl FnMut(Day, &Keys),
    ) -> io::Result<()> {
        for part in &self.index.parts {
            let What::Keys(month) = part.what else {
                continue;
            };
            if (days.start().month()..=days.end().month()).contains(&month) {
                let of = self.load(part.what, code::read_keys)?;
                of.range(days.clone()).for_each(|(d, k)| see(*d, k));
            }
        }
        self.recent_keys.range(days).for_each(|(d, k)| see(*d, k));
        Ok(())
    }

    /// Keeps what is new with what there is, all of it or nothing. The single keys only go with it where that is said: they
    /// have times of their own (AS-REQ-206). `change` is what becomes of the rest.
    pub fn save(
        &mut self,
        news: &News,
        with_keys: bool,
        change: impl FnOnce(&mut Meta),
    ) -> Result<(), Refused> {
        let held = self.is_as_left()?;
        let generation = self.next()?;
        let (mut recent, mut recent_keys) = (self.recent.clone(), self.recent_keys.clone());
        let months = sort_in(&mut recent, &news.days, Totals::add, |month| {
            self.load(What::Days(month), code::read_days)
        })
        .map_err(Refused::of_part)?;
        let none = BTreeMap::new();
        let keys = if with_keys { &news.keys } else { &none };
        let months_of_keys = sort_in(&mut recent_keys, keys, add_keys, |month| {
            self.load(What::Keys(month), code::read_keys)
        })
        .map_err(Refused::of_part)?;
        let mut names = self.names.clone();
        names.add(&news.names);

        let mut files = Files::new();
        if names != self.names {
            files.push((What::Names, Some(code::names(&names))));
        }
        let some = |is: bool, bytes: &dyn Fn() -> Vec<u8>| is.then(bytes);
        if !news.days.is_empty() {
            files.push((
                What::Recent,
                some(!recent.is_empty(), &|| code::days(&recent, VERSION)),
            ));
        }
        for (month, days) in &months {
            files.push((
                What::Days(*month),
                some(!days.is_empty(), &|| code::days(days, VERSION)),
            ));
        }
        if !keys.is_empty() {
            files.push((
                What::RecentKeys,
                some(!recent_keys.is_empty(), &|| code::keys(&recent_keys)),
            ));
        }
        for (month, days) in &months_of_keys {
            files.push((
                What::Keys(*month),
                some(!days.is_empty(), &|| code::keys(days)),
            ));
        }
        let mut index = self.index.clone();
        index.generation = generation;
        change(&mut index.meta);
        self.put(&held, index, &files, &names)?;
        (self.names, self.recent, self.recent_keys) = (names, recent, recent_keys);
        Ok(())
    }

    /// Writes all of it anew as this version has it, and takes it only when it comes to the same (AS-REQ-221).
    pub fn convert(&mut self, copy: u64) -> Result<(), Refused> {
        let held = self.is_as_left()?;
        let damaged = || Refused::Failed(ErrorKind::InvalidData.into());
        let mut files = Files::new();
        for part in &self.index.parts {
            let bytes = match part.what {
                What::Names => code::names(&self.names),
                What::Recent | What::Days(_) => {
                    code::days(&self.load(part.what, code::read_days)?, VERSION)
                }
                What::RecentKeys | What::Keys(_) => {
                    code::keys(&self.load(part.what, code::read_keys)?)
                }
            };
            files.push((part.what, Some(bytes)));
        }
        let before = look_in(&held).ok().flatten().ok_or_else(damaged)?.0.sum;
        let mut index = self.index.clone();
        index.version = VERSION;
        index.generation = self.next()?;
        index.meta.converted = Some(Converted {
            copy,
            days: BTreeSet::new(),
        });
        let by_name: BTreeMap<_, _> = files
            .iter()
            .map(|(w, b)| (*w, b.clone().unwrap_or_default()))
            .collect();
        let after = look(&with_parts(index.clone(), &files).bytes(), |part| {
            by_name.get(&part.what).cloned().ok_or(Bad::Damaged)
        });
        if after.map_err(|_| damaged())?.sum != before {
            return Err(damaged());
        }
        let names = self.names.clone();
        self.put(&held, index, &files, &names)
    }

    /// The generation of what is written next: none of its files has the name of one that there may be.
    fn next(&self) -> io::Result<u64> {
        let next = self.tried.checked_add(1);
        next.ok_or(ErrorKind::InvalidData.into())
    }

    /// The new files, then the index in the place of the one before, then the old ones away.
    fn put(
        &mut self,
        held: &Folder,
        index: Index,
        files: &Files,
        names: &Names,
    ) -> Result<(), Refused> {
        // What goes is what was left there, and not what somebody put in its place, whatever time it has (AS-EDGE-207).
        for (what, _) in files {
            if let Some(part) = self.part(*what) {
                is_left(held, part)?;
            }
        }
        let index = with_parts(index, files);
        let bytes = would_be_taken(&index, files, names)
            .map_err(|_| Refused::Failed(ErrorKind::InvalidData.into()))?;
        self.tried = index.generation;
        let written = || -> io::Result<()> {
            for (what, content) in files {
                if let Some(content) = content {
                    held.write_new(&name(*what, index.generation), content)?;
                }
            }
            // Windows says that nobody may put this one in its place also where another program only has that open
            // (AS-EDGE-204).
            let busy = |e: io::Error| match e.raw_os_error() {
                Some(5) if held.is_busy(INDEX) => io::Error::from_raw_os_error(32),
                _ => e,
            };
            held.stage(INDEX, &bytes)?.put_for_good().map_err(busy)
        };
        // An error may come after it took its place.
        self.has_rest = true;
        if let Err(e) = written() {
            match read(held, INDEX, LONGEST_INDEX) {
                Ok(Some(is)) if is == bytes => {}
                Ok(Some(is)) if is == self.bytes => {
                    self.unsure.clear();
                    self.tidy();
                    return Err(e.into());
                }
                _ => {
                    self.unsure.push(bytes);
                    return Err(e.into());
                }
            }
        }
        self.unsure.clear();
        (self.index, self.bytes) = (index, bytes);
        self.tidy();
        self.times = self.times_now().unwrap_or_default();
        Ok(())
    }

    /// Removes the files that are of no content any more. What does not go now is tried again the next time.
    fn tidy(&mut self) {
        if !self.has_rest || !self.unsure.is_empty() {
            return;
        }
        let Ok(Some(held)) = self.folder.held() else {
            return;
        };
        held.sweep(is_own);
        let Ok(names) = held.names() else { return };
        let own: BTreeSet<_> = self.index.parts.iter().map(Part::name).collect();
        let rest = names
            .iter()
            .filter(|n| *n != INDEX && is_own(n) && !own.contains(*n));
        self.has_rest = rest.filter(|name| held.remove(name).is_err()).count() > 0;
    }

    fn times_now(&self) -> io::Result<BTreeMap<String, SystemTime>> {
        let own: BTreeMap<_, _> = self
            .index
            .parts
            .iter()
            .map(|p| (p.name(), p.long))
            .collect();
        let mut times = BTreeMap::new();
        for (name, long, time) in self.folder.listing()? {
            if own.get(&name) == Some(&long) {
                times.insert(name, time);
            }
        }
        Ok(times)
    }

    /// Fails unless all of it is there as it was left. What is there stays in its place until what is given is dropped.
    pub fn is_as_left(&mut self) -> Result<Folder, Refused> {
        let held = self.folder.held()?.ok_or(Refused::Changed)?;
        if !held.is_private()? {
            return Err(Refused::Failed(ErrorKind::PermissionDenied.into()));
        }
        match held.read(INDEX, LONGEST_INDEX) {
            Ok(Content::Bytes(bytes)) if bytes == self.bytes => self.unsure.clear(),
            Ok(Content::Bytes(bytes)) if self.unsure.contains(&bytes) => {
                // Its own files go with the next save, and so have to be what was left there as well.
                let index = Index::read(&bytes).map_err(|_| Refused::Changed)?;
                let mut new = index.parts.iter().filter(|p| !self.index.parts.contains(p));
                new.try_for_each(|part| is_left(&held, part))?;
                self.unsure = vec![bytes];
            }
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => return Err(Refused::Changed),
        }
        let now = self.times_now()?;
        for part in &self.index.parts {
            let name = part.name();
            let Some(time) = now.get(&name) else {
                return Err(Refused::Changed);
            };
            // It may only have been touched.
            if self.times.get(&name) != Some(time) {
                is_left(&held, part)?;
            }
        }
        self.times = now;
        self.tidy();
        Ok(held)
    }
}

/// Whether a file has in it what the index says.
fn is_left(held: &Folder, part: &Part) -> Result<(), Refused> {
    match held
        .read(&part.name(), part.long)
        .map_err(Refused::of_part)?
    {
        Content::Bytes(bytes) if code::check_of(&bytes) == Some(part.check) => Ok(()),
        _ => Err(Refused::Changed),
    }
}

/// The index with these files in the place of those before.
fn with_parts(mut index: Index, files: &[(What, Option<Vec<u8>>)]) -> Index {
    for (what, bytes) in files {
        index.parts.retain(|p| p.what != *what);
        index.parts.extend(bytes.as_ref().map(|bytes| Part {
            what: *what,
            generation: index.generation,
            long: bytes.len() as u64,
            check: code::check_of(bytes).expect("written with it"),
        }));
    }
    index.parts.sort_by_key(|p| p.what);
    index
}

#[cfg(test)]
pub(crate) mod tests;

//! The folder of the history: one file for each hour of it, in the order in which they were recorded. There is one writer, and
//! whatever it does begins at the oldest end or is at the newest: an end in the middle of it leaves all between as it was
//! (SM-REQ-1041, SM-EDGE-1012). A file that is not as it was written locks all of it: nothing is written or removed then
//! (SM-REQ-1039).

use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::segment::{About, Salt, Segment, Unreadable, LONG};
use super::{Gap, Minute, Time, BY_ITSELF, FOLDER, SPACE};
use crate::disk::{Content, Folder};
use crate::metrics::sys::device::unit;
use crate::originals::{Failure, NotCleared, KEPT};

/// More than any file of it has.
const LARGEST: u64 = 64 << 20;
/// Of the space some is left for what is written beside the one it replaces, and before the oldest go for it.
const SPARE: u64 = 4 << 20;
const ROOM: u64 = SPACE - SPARE;
/// What a file takes on the disk is a multiple of this, where Windows does not say it.
const UNIT: u64 = 4096;
/// Read at once at the start.
const READERS: usize = 4;

const PREFIX: &str = "minutes-";
const SUFFIX: &str = ".bin";

/// By the place of the first minute it began with, which stays its name when those go.
pub fn name(number: u64) -> String {
    format!("{PREFIX}{number:010}{SUFFIX}")
}

/// Only of a name that [`name`] gives.
pub fn number(file: &str) -> Option<u64> {
    let digits = file.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let number = digits.parse().ok()?;
    (name(number) == file).then_some(number)
}

pub fn is_own(file: &str) -> bool {
    number(file).is_some()
}

/// The names of all of them in order.
pub fn numbers(folder: &Folder) -> std::io::Result<Vec<u64>> {
    #[cfg(feature = "trial")]
    crate::trial::reads_history("list");
    let names = folder.names()?;
    let mut all: Vec<u64> = names.iter().filter_map(|n| number(n)).collect();
    all.sort_unstable();
    Ok(all)
}

/// Whether something was recorded once. `data` is the folder of all data.
pub fn is_there(data: &Folder) -> bool {
    numbers(&data.inner(FOLDER)).is_ok_and(|all| !all.is_empty())
}

/// Why it cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shut {
    /// For now (SM-REQ-1038).
    Busy(Failure),
    Locked(Unreadable),
}

impl From<Unreadable> for Shut {
    fn from(why: Unreadable) -> Shut {
        Shut::Locked(why)
    }
}

/// Whether what is in a file is of the hour it is named by. Of the oldest some may be gone, and none comes for those.
pub fn is_placed(number: u64, first: u64, count: u64) -> bool {
    // As far as there are numbers for its minutes.
    let is_told = first.checked_add(count).is_some();
    is_told
        && first
            .checked_sub(number)
            .and_then(|gone| gone.checked_add(count))
            .is_some_and(|all| all <= LONG as u64)
}

/// What is known of one file.
#[derive(Clone, Debug)]
struct File {
    number: u64,
    first: u64,
    count: u64,
    size: u64,
    begins: Time,
    ends: Time,
}

impl File {
    fn of(number: u64, segment: &Segment, size: u64) -> File {
        File {
            number,
            first: segment.about.first,
            count: segment.len() as u64,
            size,
            begins: segment.times[0],
            ends: segment.times[segment.len() - 1],
        }
    }
}

/// How many may stay, and whether any may go now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    /// In minutes. None when it is not what the person chose (SM-REQ-1028).
    pub keep: Option<u32>,
    /// Nobody is being asked about any of it.
    pub may_go: bool,
}

/// For what the person's answer is waited (SM-REQ-1027, 1030).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Waits {
    /// There are more than the range has.
    Range,
    Space,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Weighed {
    pub waits: Option<Waits>,
    /// The next one has no room, and none goes for it.
    pub is_full: bool,
    /// The space ends before the range does (SM-REQ-1025).
    pub is_short: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// There is no room, and none may go for it.
    Full,
    Failed(Failure),
    Shut(Shut),
}

impl From<Shut> for Trouble {
    fn from(shut: Shut) -> Trouble {
        Trouble::Shut(shut)
    }
}

impl From<Failure> for Trouble {
    fn from(failure: Failure) -> Trouble {
        Trouble::Failed(failure)
    }
}

/// Some of the oldest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stretch {
    /// The places of its first and of the one after its last.
    pub first: u64,
    pub end: u64,
    /// When it began and ended, by the clocks of then.
    pub from: i64,
    pub to: i64,
    pub bytes: u64,
}

impl Stretch {
    pub fn count(&self) -> u64 {
        self.end - self.first
    }
}

pub struct Shelf {
    folder: Folder,
    files: Vec<File>,
    last: Option<Segment>,
    /// The one of which some had to go last, or are to go next, with its number.
    oldest: Option<(u64, Segment)>,
    /// Of the next one that is written.
    about: About,
    space: u64,
    spare: u64,
    /// What a file takes on this disk is a multiple of it.
    unit: u64,
    /// The next one is of more devices than there is place for in the last file, and begins another.
    is_other: bool,
    /// So many went to make room for one that was then not written.
    went: u64,
}

/// When a minute ended by the clock of then.
fn end(of: Time) -> i64 {
    of.at + i64::from(of.seconds) * 1000
}

fn read(folder: &Folder, number: u64) -> Result<(Segment, u64), Shut> {
    #[cfg(feature = "trial")]
    crate::trial::reads_history(&name(number));
    match folder.read(&name(number), LARGEST) {
        Ok(Content::Bytes(bytes)) => Ok((Segment::read(&bytes)?, bytes.len() as u64)),
        Ok(Content::TooBig) => Err(Shut::Locked(Unreadable::Broken)),
        Err(e) => Err(Shut::Busy(e.into())),
    }
}

impl Shelf {
    /// Reads all there is, so that nothing is written beside what is not whole. `salt` is for a history that begins.
    pub fn open(folder: Folder, salt: Salt) -> Result<Shelf, Shut> {
        let numbers = numbers(&folder).map_err(|e| Shut::Busy(e.into()))?;
        folder.sweep(is_own);
        let unit = unit(folder.path()).unwrap_or(UNIT);
        let next = AtomicUsize::new(0);
        let all = Mutex::new(Vec::with_capacity(numbers.len()));
        let work = || loop {
            let Some(number) = numbers.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return Ok(());
            };
            let of = read(&folder, *number);
            let is_last = Some(number) == numbers.last();
            let of = of.map(|(segment, long)| {
                let file = File::of(*number, &segment, long.next_multiple_of(unit));
                (file, segment.about.salt, is_last.then_some(segment))
            });
            // The others need not go on.
            let of = of.inspect_err(|_| next.store(numbers.len(), Ordering::Relaxed))?;
            all.lock().map_err(|_| Unreadable::Broken)?.push(of);
        };
        std::thread::scope(|scope| {
            let others: Vec<_> = (1..READERS.min(numbers.len()))
                .map(|_| scope.spawn(work))
                .collect();
            let own = work();
            let mut done: Vec<Result<(), Shut>> = vec![own];
            let broken = Err(Shut::Locked(Unreadable::Broken));
            done.extend(others.into_iter().map(|o| o.join().unwrap_or(broken)));
            // What is broken stays so, and what is busy does not.
            let is_locked = |r: &&Result<(), Shut>| matches!(r, Err(Shut::Locked(_)));
            let worst = done.iter().find(is_locked);
            worst
                .or(done.iter().find(|r| r.is_err()))
                .copied()
                .unwrap_or(Ok(()))
        })?;
        let mut all = all.into_inner().map_err(|_| Unreadable::Broken)?;
        all.sort_by_key(|(file, ..)| file.number);
        let last = all.last_mut().and_then(|(.., segment)| segment.take());
        // None is of another history.
        let is_one = all.windows(2).all(|two| two[0].1 == two[1].1);
        let files: Vec<File> = all.into_iter().map(|(file, ..)| file).collect();
        for (n, file) in files.iter().enumerate() {
            // Only of the oldest some may be gone, and none is missing between two.
            let is_next = n.checked_sub(1).map(|n| &files[n]).is_none_or(|before| {
                file.first == file.number && file.first == before.first + before.count
            });
            if !is_one || !is_next || !is_placed(file.number, file.first, file.count) {
                return Err(Shut::Locked(Unreadable::Broken));
            }
        }
        let about = last.as_ref().map_or(
            About {
                first: 0,
                salt,
                agreed: None,
                after: None,
            },
            |last| last.about.clone(),
        );
        Ok(Shelf {
            folder,
            files,
            last,
            oldest: None,
            about,
            space: ROOM,
            spare: SPARE,
            unit,
            is_other: false,
            went: 0,
        })
    }

    pub fn count(&self) -> u64 {
        self.files.iter().map(|f| f.count).sum()
    }

    /// On the disk.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn salt(&self) -> Salt {
        self.about.salt
    }

    pub fn last(&self) -> Option<Time> {
        self.files.last().map(|f| f.ends)
    }

    /// Why there is nothing after the last one, where that was written down.
    pub fn after(&self) -> Option<Gap> {
        self.about.after
    }

    /// All there is.
    pub fn all(&self) -> Option<Stretch> {
        let (first, last) = (self.files.first()?, self.files.last()?);
        Some(Stretch {
            first: first.first,
            end: last.first + last.count,
            from: first.begins.at,
            to: end(last.ends),
            bytes: self.bytes(),
        })
    }

    /// None of them, before the next one.
    pub fn none(&self, from: i64) -> Stretch {
        Stretch {
            first: self.next(),
            end: self.next(),
            from,
            to: from,
            bytes: 0,
        }
    }

    #[cfg(any(test, feature = "trial"))]
    pub fn set_space(&mut self, space: u64) {
        self.space = space;
    }

    /// The place of the next one.
    pub fn next(&self) -> u64 {
        let last = self.files.last();
        last.map_or(self.about.first, |f| f.first + f.count)
    }

    /// Whether the next one begins a file. The hour of the last one is over also when some of it are gone.
    fn begins_file(&self) -> bool {
        let is_whole = |f: &File| !is_placed(f.number, f.first, f.count + 1);
        self.is_other || self.files.last().is_none_or(is_whole)
    }

    /// How much there may be when a file of this length is written. One that is written anew and the one it replaces are there
    /// both for a moment, and that never makes them too many: twice as much, for the next one may be longer than this.
    fn room(&self, long: u64) -> u64 {
        let beside = 2 * self.beside(long);
        self.space
            .min((self.space + self.spare).saturating_sub(beside))
    }

    /// What is there besides the files, at the most, while they are written: a new one, or the rest of an old one.
    fn beside(&self, long: u64) -> u64 {
        let largest = self.files.iter().map(|f| f.size).max().unwrap_or(0);
        long.next_multiple_of(self.unit) + largest
    }

    /// The last file as it is with one more.
    fn with(&self, minute: Minute) -> Segment {
        let last = self.last.as_ref().filter(|_| !self.begins_file());
        let about = |first| About {
            first,
            after: None,
            ..self.about.clone()
        };
        let mut segment = match last {
            Some(last) => Segment {
                about: about(last.about.first),
                ..last.clone()
            },
            None => Segment::new(about(self.next())),
        };
        segment.push(minute);
        segment
    }

    /// How many of the oldest have to go for one more that makes the last file this long. None when that is not enough.
    fn for_space(&mut self, long: u64) -> Result<Option<u64>, Shut> {
        let unit = self.unit;
        let long = long.next_multiple_of(unit);
        let is_new = self.begins_file();
        let rewritten = self.files.last().filter(|_| !is_new).map_or(0, |f| f.size);
        let mut over = (self.bytes() - rewritten + long).saturating_sub(self.room(long));
        if over == 0 {
            return Ok(Some(0));
        }
        let mut count = 0;
        // The one that is written now does not go.
        let others = self.files.len() - usize::from(!is_new);
        for n in 0..others {
            let file = self.files[n].clone();
            if file.size < over {
                over -= file.size;
                count += file.count;
                continue;
            }
            let segment = self.segment(n)?;
            // The fewest of them. What is left gets no longer the more go.
            let is_enough = |gone: usize| {
                let left = match gone == segment.len() {
                    true => 0,
                    false => segment.without(gone).bytes().len() as u64,
                };
                file.size.saturating_sub(left.next_multiple_of(unit)) >= over
            };
            let (mut few, mut enough) = (0, segment.len());
            while enough - few > 1 {
                let middle = few + (enough - few) / 2;
                match is_enough(middle) {
                    true => enough = middle,
                    false => few = middle,
                }
            }
            return Ok(Some(count + enough as u64));
        }
        Ok(None)
    }

    fn segment(&mut self, n: usize) -> Result<Segment, Shut> {
        if n + 1 == self.files.len() {
            if let Some(last) = &self.last {
                return Ok(last.clone());
            }
        }
        let number = self.files[n].number;
        if let Some((_, oldest)) = self.oldest.as_ref().filter(|(of, _)| *of == number) {
            return Ok(oldest.clone());
        }
        let segment = read(&self.folder, number)?.0;
        // Somebody else has changed it since.
        let file = &self.files[n];
        let is_same = segment.about.salt == self.about.salt
            && (segment.about.first, segment.len() as u64) == (file.first, file.count);
        if !is_same {
            return Err(Shut::Locked(Unreadable::Broken));
        }
        self.oldest = Some((number, segment.clone()));
        Ok(segment)
    }

    /// There are more than `keep`, and nothing says that those are to go, or they are more than may go at once.
    fn is_over(&self, keep: Option<u32>) -> bool {
        let count = self.count();
        match keep {
            Some(keep) => {
                let own = u64::from(keep);
                let agreed = self.about.agreed == Some(keep);
                count > own && (!agreed || count >= own + BY_ITSELF)
            }
            None => false,
        }
    }

    /// How it is now, by a next minute like the last one. `usual` is the range that is used while there is none of the
    /// person's own.
    pub fn weigh(&mut self, rule: Rule, usual: u32) -> Result<Weighed, Shut> {
        let count = self.count();
        let is_over = match rule.keep {
            Some(_) => self.is_over(rule.keep),
            None => count > u64::from(usual),
        };
        let mut weighed = Weighed {
            waits: is_over.then_some(Waits::Range),
            ..Weighed::default()
        };
        let Some(last) = &self.last else {
            return Ok(weighed);
        };
        let next = last.minute(last.len() - 1);
        let long = self.with(next).bytes().len() as u64;
        let space = self.for_space(long)?;
        let keep = rule.keep.filter(|_| !is_over);
        // What goes for one leaves room for a few more, so that it is said all the while, there is as much as an hour takes.
        let hour = self.bytes() / self.files.len().max(1) as u64;
        let is_near = space != Some(0) || self.bytes() + hour > self.room(long);
        weighed.is_short = is_near && keep.is_some_and(|keep| count < u64::from(keep));
        if space != Some(0) {
            let by_itself = space.is_some_and(|n| n <= BY_ITSELF);
            weighed.is_full = !(by_itself && keep.is_some());
            if !by_itself && !is_over {
                weighed.waits = Some(Waits::Space);
            }
        }
        Ok(weighed)
    }

    /// Reads what is to be written anew when so many go, so that it is known before that whether it can be.
    fn reads_for(&mut self, gone: u64) -> Result<(), Shut> {
        let mut left = gone;
        for n in 0..self.files.len() {
            let count = self.files[n].count;
            if left < count {
                return match left {
                    0 => Ok(()),
                    _ => self.segment(n).map(drop),
                };
            }
            left -= count;
        }
        Ok(())
    }

    /// Writes one more, and then the oldest go that have to for it (SM-REQ-1026). So many went. One that cannot be written
    /// costs nothing of what is there (SM-REQ-1042).
    pub fn add(&mut self, minute: Minute, rule: Rule) -> Result<u64, Trouble> {
        if !Segment::new(self.about.clone()).takes(&minute) {
            return Err(Failure::TooBig.into());
        }
        self.is_other = self.last.as_ref().is_some_and(|l| !l.takes(&minute));
        let added = self.add_it(minute, rule);
        self.is_other = false;
        added.map(|gone| gone + std::mem::take(&mut self.went))
    }

    fn add_it(&mut self, minute: Minute, rule: Rule) -> Result<u64, Trouble> {
        let count = self.count();
        self.about.agreed = match rule.keep {
            None => None,
            Some(keep) if count <= u64::from(keep) => Some(keep),
            Some(_) => self.about.agreed,
        };
        let new = self.with(minute);
        let long = new.bytes().len() as u64;
        if self.bytes() + self.beside(long) > self.space + self.spare {
            self.drop_overdue(long, rule)?;
        }
        let count = self.count();
        let by_space = self.for_space(long)?;
        let keep = rule
            .keep
            .filter(|_| rule.may_go && !self.is_over(rule.keep));
        let by_range = keep.map_or(0, |keep| (count + 1).saturating_sub(keep.into()));
        let gone = by_space.ok_or(Trouble::Full)?.max(by_range);
        if gone > 0 {
            if keep.is_none() || gone > BY_ITSELF {
                return Err(Trouble::Full);
            }
            self.reads_for(gone)?;
        }
        let is_new = self.begins_file();
        let number = match self.files.last() {
            Some(last) if !is_new => last.number,
            _ => new.about.first,
        };
        let size = self.write(number, &new)?;
        if !is_new {
            self.files.pop();
        }
        self.files.push(File::of(number, &new, size));
        self.about = new.about.clone();
        self.last = Some(new);
        // It is there, whatever becomes of them. Those that stay go with the next one, and if they are not as they were, that
        // is found then.
        Ok(self.drop(gone).map_or_else(|(went, _)| went, |()| gone))
    }

    /// There is no room for one beside the others, since of those that were to go for the last ones some could not. These go
    /// now: what they went for is there. None goes for the one that is not.
    fn drop_overdue(&mut self, long: u64, rule: Rule) -> Result<(), Trouble> {
        let keep = rule
            .keep
            .filter(|_| rule.may_go && !self.is_over(rule.keep));
        let keep = keep.ok_or(Trouble::Full)?;
        let now = match self.begins_file() {
            true => 0,
            false => self.files.last().map_or(0, |f| f.size),
        };
        let by_space = self.for_space(now)?.ok_or(Trouble::Full)?;
        let overdue = by_space.max(self.count().saturating_sub(keep.into()));
        // Some of the last file would be of those, and that is about to be written.
        let others = self.count() - self.files.last().map_or(0, |f| f.count);
        if overdue > BY_ITSELF.min(others) {
            return Err(Trouble::Full);
        }
        self.reads_for(overdue)?;
        let dropped = self.drop(overdue);
        self.went += dropped.map_or_else(|(went, _)| went, |()| overdue);
        dropped.map_err(|(_, why)| why)?;
        match self.bytes() + self.beside(long) > self.space + self.spare {
            true => Err(Trouble::Full),
            false => Ok(()),
        }
    }

    /// What it takes on the disk then.
    fn write(&self, number: u64, segment: &Segment) -> Result<u64, Failure> {
        let bytes = segment.bytes();
        self.folder.write_for_good(&name(number), &bytes)?;
        Ok((bytes.len() as u64).next_multiple_of(self.unit))
    }

    /// Writes down what is to be known after the last one, if it is another.
    pub fn note(&mut self, agreed: Option<u32>, after: Option<Gap>) -> Result<(), Failure> {
        let about = About {
            agreed,
            after,
            ..self.about.clone()
        };
        if let (Some(last), Some(file)) = (&self.last, self.files.last()) {
            if (last.about.agreed, last.about.after) != (agreed, after) {
                let mut last = last.clone();
                (last.about.agreed, last.about.after) = (agreed, after);
                self.write(file.number, &last)?;
                self.last = Some(last);
            }
        }
        self.about = about;
        Ok(())
    }

    pub fn agreed(&self) -> Option<u32> {
        self.about.agreed
    }

    /// Removes the `count` oldest, one file after the other. How many went before it failed, and why.
    pub fn drop(&mut self, count: u64) -> Result<(), (u64, Trouble)> {
        let mut left = count.min(self.count());
        let mut gone = 0;
        if left == 0 {
            return Ok(());
        }
        // What is there stays there, and is no way to somewhere else. As long as it is held nothing can be written in it.
        let held = match self.folder.held() {
            Ok(Some(held)) => held,
            Ok(None) => return Err((0, Failure::Gone.into())),
            Err(e) => return Err((0, Failure::from(e).into())),
        };
        let mut held = Some(held);
        while let Some(file) = self.files.first().filter(|_| left > 0).cloned() {
            if let Some(held) = held.as_ref().filter(|_| file.count <= left) {
                let removed = remove(held, &name(file.number));
                removed.map_err(|e| (gone, e.into()))?;
                self.files.remove(0);
                if self.files.is_empty() {
                    // Whatever comes next is after all of these.
                    self.about.first = file.first + file.count;
                    self.last = None;
                }
                left -= file.count;
                gone += file.count;
                continue;
            }
            // This is the last thing to be done.
            held = None;
            let segment = self.segment(0).map_err(|e| (gone, e.into()))?;
            let rest = segment.without(left as usize);
            let written = self.write(file.number, &rest);
            let size = written.map_err(|e| (gone, e.into()))?;
            self.files[0] = File::of(file.number, &rest, size);
            match self.files.len() {
                1 => self.last = Some(rest),
                _ => self.oldest = Some((file.number, rest)),
            }
            left = 0;
        }
        Ok(())
    }

    /// What is asked about when there are more than `keep`, or the next one has no room: the oldest that have to go.
    pub fn too_many(&mut self, keep: u32) -> Result<Option<Stretch>, Shut> {
        let mut count = self.count().saturating_sub(keep.into());
        if let Some(last) = &self.last {
            let next = last.minute(last.len() - 1);
            let long = self.with(next).bytes().len() as u64;
            let others = self.count() - self.files.last().map_or(0, |f| f.count);
            count = count.max(self.for_space(long)?.unwrap_or(others));
        }
        self.oldest(count)
    }

    /// The `count` oldest.
    fn oldest(&mut self, count: u64) -> Result<Option<Stretch>, Shut> {
        let Some(mut stretch) = self.all().filter(|all| count > 0 && count <= all.count()) else {
            return Ok(None);
        };
        stretch.end = stretch.first + count;
        stretch.bytes = 0;
        for n in 0..self.files.len() {
            let file = self.files[n].clone();
            let within = stretch.end - file.first;
            if within > file.count {
                stretch.bytes += file.size;
                continue;
            }
            stretch.bytes += file.size * within / file.count;
            stretch.to = match within == file.count {
                true => end(file.ends),
                false => end(self.segment(n)?.times[within as usize - 1]),
            };
            break;
        }
        Ok(Some(stretch))
    }
}

fn remove(folder: &Folder, name: &str) -> Result<(), Failure> {
    // Somebody may be reading it just now, such as the window.
    for _ in 0..4 {
        match folder.remove(name) {
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done.map_err(Failure::from),
        }
    }
    folder.remove(name).map_err(Failure::from)
}

/// Histories that were locked and put aside as the person had a new one begun (SM-REQ-1040): each is a folder in the one of
/// all originals, and which is the oldest is told by the number.
pub struct Aside<'a>(pub &'a Folder);

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Original {
    pub name: String,
    pub bytes: u64,
}

impl Aside<'_> {
    const MOST: usize = 3;
    const PREFIX: &'static str = "history-";

    fn name(number: u64) -> String {
        format!("{}{number:06}", Self::PREFIX)
    }

    pub fn number(name: &str) -> Option<u64> {
        let number = name.strip_prefix(Self::PREFIX)?.parse().ok()?;
        (Self::name(number) == name).then_some(number)
    }

    fn kept(&self) -> Folder {
        self.0.inner(KEPT)
    }

    /// The oldest first.
    pub fn all(&self) -> std::io::Result<Vec<Original>> {
        let kept = self.kept();
        let mut names = kept.everything()?.unwrap_or_default();
        names.retain(|n| Self::number(n).is_some() && kept.path().join(n).is_dir());
        names.sort_by_key(|n| Self::number(n));
        let of = |name: String| Original {
            bytes: size(&kept.inner(&name)),
            name,
        };
        Ok(names.into_iter().map(of).collect())
    }

    /// Those that go when one more is put there: the oldest, and more than one only when some could not go before.
    pub fn will_drop(all: &[Original]) -> &[Original] {
        &all[..(all.len() + 1).saturating_sub(Self::MOST)]
    }

    /// Where they are, which stays what it is until this is dropped. None when there are none. A way to another folder is
    /// none of this program's, and nothing of what is there goes.
    fn held(&self) -> std::io::Result<Option<Folder>> {
        // Not for longer: the settings are written there meanwhile.
        match self.0.held()? {
            Some(_) => self.kept().held(),
            None => Ok(None),
        }
    }

    /// Puts the history there, as it is.
    pub fn put(&self) -> Result<Original, Failure> {
        let all = self.all()?;
        let mut number = all.last().and_then(|o| Self::number(&o.name)).unwrap_or(0) + 1;
        let kept = self.kept();
        std::fs::create_dir_all(kept.path())?;
        // Only to see that it is one: nothing could be put there while it is held.
        drop(self.held()?);
        let from = self.0.path().join(FOLDER);
        for tries in 0.. {
            let name = Self::name(number);
            let to = kept.path().join(&name);
            // One of this name that is no folder is somebody else's.
            if std::fs::symlink_metadata(&to).is_ok() {
                number += 1;
                continue;
            }
            match std::fs::rename(&from, &to) {
                Ok(()) => {
                    let bytes = size(&kept.inner(&name));
                    return Ok(Original { name, bytes });
                }
                Err(e) if tries < 8 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!("the last try returns")
    }

    /// Removes these and no others. Why, when one of them is left.
    pub fn drop_these(&self, these: &[Original]) -> Result<(), Failure> {
        if these.is_empty() {
            return Ok(());
        }
        let _kept = self.held()?.ok_or(Failure::Gone)?;
        let failed = these.iter().filter_map(|o| self.remove(&o.name).err());
        // All of them are tried.
        let failed: Vec<_> = failed.collect();
        failed.into_iter().next().map_or(Ok(()), |e| Err(e.into()))
    }

    fn remove(&self, name: &str) -> std::io::Result<()> {
        let folder = self.kept().inner(name);
        empty(&folder)?;
        match folder.remove_empty() {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn clear(&self) -> Result<(), NotCleared> {
        let unknown = |e: std::io::Error| (None, e.into());
        let Some(_kept) = self.held().map_err(unknown)? else {
            return Ok(());
        };
        let all = self.all().map_err(unknown)?;
        let failed = all.iter().filter_map(|o| self.remove(&o.name).err());
        let failed: Vec<_> = failed.collect();
        let left = failed.len();
        match failed.into_iter().next() {
            Some(e) => Err((Some(left), e.into())),
            None => Ok(()),
        }
    }
}

/// Removes what is this program's in a history, and what it left there half written.
pub fn empty(folder: &Folder) -> std::io::Result<()> {
    let Some(held) = folder.held()? else {
        return Ok(());
    };
    let mut names = held.names()?;
    names.retain(|n| is_own(n));
    names.extend(held.left_over(is_own)?);
    let failed = names.iter().filter_map(|n| held.remove(n).err());
    failed
        .collect::<Vec<_>>()
        .into_iter()
        .next()
        .map_or(Ok(()), Err)
}

fn size(folder: &Folder) -> u64 {
    let entries = std::fs::read_dir(folder.path()).into_iter().flatten();
    let long = |e: std::io::Result<std::fs::DirEntry>| e.and_then(|e| e.metadata());
    entries.filter_map(|e| long(e).ok()).map(|m| m.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::super::segment::tests::{minute, segment};
    use super::*;
    use crate::disk::tests::Temp;
    use crate::disk::Step;

    const KEEP: u32 = 150;
    const OWN: Rule = Rule {
        keep: Some(KEEP),
        may_go: true,
    };

    fn open(temp: &Temp) -> Shelf {
        Shelf::open(Folder::new(&temp.0), [7; 16]).unwrap()
    }

    /// Of `count` minutes from the first on.
    fn filled(count: u32) -> (Temp, Shelf) {
        let temp = Temp::new();
        for from in (0..count).step_by(LONG) {
            let mut hour = segment(from.into(), (count - from).min(60));
            hour.about.agreed = Some(count);
            std::fs::write(temp.0.join(name(from.into())), hour.bytes()).unwrap();
        }
        let shelf = open(&temp);
        (temp, shelf)
    }

    /// Every minute there is, as another program would find it.
    fn told(temp: &Temp) -> Vec<Minute> {
        let folder = Folder::new(&temp.0);
        let of = |number| read(&folder, number).unwrap().0;
        let all = numbers(&folder).unwrap().into_iter().map(of);
        all.flat_map(|s| (0..s.len()).map(|n| s.minute(n)).collect::<Vec<_>>())
            .collect()
    }

    fn minutes(from: u32, end: u32) -> Vec<Minute> {
        (from..end).map(minute).collect()
    }

    #[test]
    fn what_was_added_is_there_the_next_time() {
        let (temp, shelf) = filled(130);
        assert_eq!(told(&temp), minutes(0, 130));
        assert_eq!(numbers(&Folder::new(&temp.0)).unwrap(), [0, 60, 120]);
        let mut again = open(&temp);
        assert_eq!((again.count(), again.bytes()), (130, shelf.bytes()));
        assert_eq!(again.last(), Some(minute(129).time));
        assert_eq!(again.add(minute(130), OWN), Ok(0));
        assert_eq!(told(&temp), minutes(0, 131));
        let all = again.all().unwrap();
        assert_eq!((all.first, all.end, all.from), (0, 131, minute(0).time.at));
        assert_eq!(all.to, minute(130).time.at + 60_000);
    }

    #[test]
    fn at_the_range_nothing_goes_and_after_it_one_for_one() {
        let (temp, mut shelf) = filled(KEEP);
        assert_eq!(told(&temp).len(), 150);
        for n in 0..75 {
            assert_eq!(shelf.add(minute(150 + n), OWN), Ok(1));
            if n % 20 == 0 {
                shelf = open(&temp);
            }
        }
        assert_eq!(told(&temp), minutes(75, 225));
        assert_eq!(shelf.weigh(OWN, 1).unwrap(), Weighed::default());
    }

    #[test]
    fn nothing_goes_by_itself_that_was_not_agreed_to() {
        let (temp, mut shelf) = filled(200);
        // The range is another than the one all of it was recorded by.
        assert_eq!(shelf.add(minute(200), OWN), Ok(0));
        assert_eq!(shelf.weigh(OWN, 1).unwrap().waits, Some(Waits::Range));
        shelf = open(&temp);
        assert_eq!(shelf.weigh(OWN, 1).unwrap().waits, Some(Waits::Range));
        let asked = shelf.too_many(KEEP).unwrap().unwrap();
        assert_eq!((asked.first, asked.end), (0, 51));
        assert_eq!(asked.to, minute(50).time.at + 60_000);
        assert!(asked.bytes > 0 && asked.bytes < shelf.bytes() / 2);
        // More come while the person is asked.
        let held = Rule {
            may_go: false,
            ..OWN
        };
        assert_eq!(shelf.add(minute(201), held), Ok(0));
        shelf.drop(asked.count()).unwrap();
        shelf.note(Some(KEEP), None).unwrap();
        assert_eq!(told(&temp), minutes(51, 202));
        assert_eq!(shelf.weigh(OWN, 1).unwrap().waits, None);
        assert_eq!(shelf.add(minute(202), OWN), Ok(2));
        assert_eq!(told(&temp), minutes(53, 203));
        // A larger range takes the question away, and nothing with it.
        let (_temp, mut shelf) = filled(200);
        assert!(shelf.weigh(OWN, 1).unwrap().waits.is_some());
        let larger = Rule {
            keep: Some(200),
            ..OWN
        };
        assert_eq!(shelf.weigh(larger, 1).unwrap().waits, None);
    }

    #[test]
    fn without_a_range_of_the_persons_own_nothing_goes() {
        let (temp, mut shelf) = filled(KEEP);
        let none = Rule {
            keep: None,
            may_go: true,
        };
        assert_eq!(shelf.weigh(none, KEEP).unwrap(), Weighed::default());
        assert_eq!(shelf.add(minute(150), none), Ok(0));
        assert_eq!(shelf.weigh(none, KEEP).unwrap().waits, Some(Waits::Range));
        // It was chosen anew since, and it is the same.
        assert_eq!(open(&temp).add(minute(151), OWN), Ok(0));
        assert_eq!(told(&temp), minutes(0, 152));
    }

    #[test]
    fn more_than_an_hour_never_goes_by_itself() {
        let (temp, mut shelf) = filled(KEEP);
        let held = Rule {
            may_go: false,
            ..OWN
        };
        (150..210).for_each(|n| assert_eq!(shelf.add(minute(n), held), Ok(0)));
        assert_eq!(shelf.weigh(OWN, 1).unwrap().waits, Some(Waits::Range));
        assert_eq!(shelf.add(minute(210), OWN), Ok(0));
        assert_eq!(told(&temp), minutes(0, 211));
    }

    #[test]
    fn the_space_is_never_exceeded_and_the_fewest_go_for_it() {
        let (temp, mut shelf) = filled(200);
        let far = Rule {
            keep: Some(1000),
            may_go: true,
        };
        shelf.space = shelf.bytes();
        let mut all = 200;
        let mut gone = 0;
        for _ in 0..50 {
            let went = shelf.add(minute(all), far).unwrap();
            all += 1;
            gone += went as u32;
            assert!(shelf.bytes() <= shelf.space && went <= 60);
            assert!(shelf.weigh(far, 1).unwrap().is_short);
        }
        assert!(gone > 0);
        assert_eq!(told(&temp), minutes(gone, all));
        // Nobody may take any away now: it stops, and all stays.
        let before = told(&temp);
        let held = Rule {
            may_go: false,
            ..far
        };
        let mut n = all;
        while shelf.add(minute(n), held).is_ok() {
            n += 1;
        }
        assert_eq!(shelf.add(minute(n), held), Err(Trouble::Full));
        assert_eq!(told(&temp)[..before.len()], before);
        // It would take more than an hour of it.
        shelf.space = shelf.bytes() / 2;
        assert_eq!(shelf.add(minute(n), far), Err(Trouble::Full));
        let weighed = shelf.weigh(far, 1).unwrap();
        assert_eq!((weighed.waits, weighed.is_full), (Some(Waits::Space), true));
        let asked = shelf.too_many(1000).unwrap().unwrap();
        assert!(asked.count() > 60);
        shelf.drop(asked.count()).unwrap();
        assert_eq!(shelf.add(minute(n), far), Ok(0));
    }

    /// What there is with one more is exactly as much as there may be.
    #[test]
    fn nothing_goes_for_what_just_fits() {
        let (temp, mut shelf) = filled(90);
        let far = Rule {
            keep: Some(1000),
            may_go: true,
        };
        let next = shelf.with(minute(90)).bytes().len() as u64;
        let last = shelf.files.last().unwrap().size;
        shelf.space = shelf.bytes() - last + next.next_multiple_of(shelf.unit);
        assert_eq!(shelf.add(minute(90), far), Ok(0));
        assert_eq!(shelf.bytes(), shelf.space);
        assert_eq!(told(&temp), minutes(0, 91));
    }

    /// SM-REQ-1042: the oldest are not taken for one that is not written then.
    #[test]
    fn what_cannot_be_written_costs_nothing() {
        for of_range in [true, false] {
            let (temp, _) = filled(180);
            let is_full = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let is = is_full.clone();
            let fault = move |step, _: &str| {
                let is_it = step == Step::Write && is.load(Ordering::Relaxed);
                is_it.then(|| std::io::Error::from_raw_os_error(112))
            };
            let folder = Folder::with_fault(&temp.0, fault);
            let mut shelf = Shelf::open(folder, [7; 16]).unwrap();
            let rule = Rule {
                keep: Some(if of_range { 180 } else { 1000 }),
                may_go: true,
            };
            if !of_range {
                shelf.space = shelf.bytes();
            }
            let failed = shelf.add(minute(180), rule).unwrap_err();
            assert!(matches!(failed, Trouble::Failed(_)), "{failed:?}");
            assert_eq!((shelf.count(), told(&temp)), (180, minutes(0, 180)));
            is_full.store(false, Ordering::Relaxed);
            let gone = shelf.add(minute(180), rule).unwrap() as u32;
            assert!(gone > 0);
            assert_eq!(told(&temp), minutes(gone, 181));
        }
    }

    /// One that is recorded is there, also when the oldest cannot go for it: they go with the next one that comes after.
    #[test]
    fn the_oldest_that_stayed_go_later() {
        let (temp, _) = filled(180);
        let is_kept = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let is = is_kept.clone();
        let fault = move |step, file: &str| {
            let is_it = step == Step::Write && file == name(0) && is.load(Ordering::Relaxed);
            is_it.then(|| std::io::Error::from_raw_os_error(5))
        };
        let folder = Folder::with_fault(&temp.0, fault);
        let mut shelf = Shelf::open(folder, [7; 16]).unwrap();
        let rule = Rule {
            keep: Some(180),
            may_go: true,
        };
        (180..183).for_each(|n| assert_eq!(shelf.add(minute(n), rule), Ok(0)));
        assert_eq!(told(&temp), minutes(0, 183));
        is_kept.store(false, Ordering::Relaxed);
        assert_eq!(shelf.add(minute(183), rule), Ok(4));
        assert_eq!(told(&temp), minutes(4, 184));
    }

    /// However long they stay, there are never more than there may be, and none goes for one that is not there.
    #[test]
    fn those_that_stayed_go_before_there_is_no_room_beside_them() {
        let (temp, _) = filled(180);
        let is_kept = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let is_full = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (kept, full) = (is_kept.clone(), is_full.clone());
        let fault = move |step, file: &str| {
            let is_old = file == name(0);
            let is_it = match step {
                Step::Write => (if is_old { &kept } else { &full }).load(Ordering::Relaxed),
                _ => false,
            };
            is_it.then(|| std::io::Error::from_raw_os_error(5))
        };
        let folder = Folder::with_fault(&temp.0, fault);
        let mut shelf = Shelf::open(folder, [7; 16]).unwrap();
        shelf.unit = 512;
        for file in &mut shelf.files {
            let long = std::fs::metadata(temp.0.join(name(file.number)))
                .unwrap()
                .len();
            file.size = long.next_multiple_of(512);
        }
        let rule = Rule {
            keep: Some(1000),
            may_go: true,
        };
        shelf.space = shelf.bytes();
        let largest = shelf.files.iter().map(|f| f.size).max().unwrap();
        shelf.spare = 4 * (largest + 512);
        let all = shelf.space + shelf.spare;
        let is_beside = |shelf: &Shelf| shelf.bytes() + 2 * largest <= all;
        let mut n = 180;
        // They cannot go for it, which is no reason not to have it.
        while is_beside(&shelf) && shelf.add(minute(n), rule).is_ok() {
            n += 1;
            assert!(n < 400 && shelf.bytes() <= all);
        }
        assert!(n > 180);
        assert_eq!(told(&temp), minutes(0, n));
        // Once they can, and the new one cannot be written, no more go than those that were to go before.
        is_kept.store(false, Ordering::Relaxed);
        is_full.store(true, Ordering::Relaxed);
        let _ = shelf.add(minute(n), rule).unwrap_err();
        let left = told(&temp);
        assert_eq!(left.last(), Some(&minute(n - 1)));
        assert!(left.len() as u64 + BY_ITSELF >= u64::from(n));
    }

    /// What went to make room is told of with the one it was made for, also when others go for that as well.
    #[test]
    fn those_that_went_before_it_are_counted_too() {
        let temp = Temp::new();
        let oldest = segment(0, 60).without(50);
        std::fs::write(temp.0.join(name(0)), oldest.bytes()).unwrap();
        for from in [60, 120] {
            std::fs::write(temp.0.join(name(from)), segment(from, 60).bytes()).unwrap();
        }
        let mut shelf = open(&temp);
        shelf.unit = 512;
        // As if the oldest took more than any other.
        let largest = shelf.files[1].size;
        shelf.files[0].size = largest + 512;
        shelf.space = shelf.bytes();
        shelf.spare = shelf.files[0].size - 1;
        let rule = Rule {
            keep: Some(1000),
            may_go: true,
        };
        let went = shelf.add(minute(180), rule).unwrap();
        assert!(went > 10, "{went}");
        assert_eq!(told(&temp), minutes(50 + went as u32, 181));
        assert_eq!(shelf.went, 0);
    }

    /// The oldest was replaced by one of another history that has the same place and as many.
    #[test]
    fn none_goes_of_another_history() {
        let (temp, mut shelf) = filled(180);
        let mut other = segment(0, 60);
        other.about.salt = [9; 16];
        std::fs::write(temp.0.join(name(0)), other.bytes()).unwrap();
        let rule = Rule {
            keep: Some(180),
            may_go: true,
        };
        let broken = Shut::Locked(Unreadable::Broken);
        assert_eq!(shelf.add(minute(180), rule), Err(broken.into()));
        let bytes = std::fs::read(temp.0.join(name(0))).unwrap();
        assert_eq!((bytes, told(&temp).len()), (other.bytes(), 180));
    }

    /// There is an end to how many devices one file is of, and what is over it goes in another.
    #[test]
    fn more_devices_than_a_file_takes_begin_another() {
        use super::super::segment::ITEMS;
        use super::super::{Key, Kind};
        let of = |n: u32, ids: std::ops::Range<usize>| {
            let mut minute = minute(n);
            let mut one = minute.items[0].clone();
            minute.items.clear();
            for id in ids {
                one.key = Key {
                    kind: Kind::Network,
                    id: id as u64,
                };
                one.cells = vec![one.cells[0]; Kind::Network.lines()];
                minute.items.push(one.clone());
            }
            minute
        };
        let temp = Temp::new();
        let mut shelf = open(&temp);
        let half = ITEMS / 2;
        assert_eq!(shelf.add(of(0, 0..half), OWN), Ok(0));
        assert_eq!(shelf.add(of(1, half..ITEMS), OWN), Ok(0));
        assert_eq!(numbers(&shelf.folder).unwrap(), [0]);
        assert_eq!(shelf.add(of(2, ITEMS..ITEMS + 1), OWN), Ok(0));
        assert_eq!(shelf.add(minute(3), OWN), Ok(0));
        assert_eq!(numbers(&shelf.folder).unwrap(), [0, 2]);
        let too_many = shelf.add(of(4, 0..ITEMS + 1), OWN);
        assert_eq!(too_many, Err(Failure::TooBig.into()));
        let again = open(&temp);
        assert_eq!((again.count(), again.next()), (4, 4));
        assert_eq!(told(&temp).len(), 4);
    }

    /// The rest of an hour is not longer because its beginning went.
    #[test]
    fn an_hour_ends_where_it_would_have_although_its_first_are_gone() {
        let (temp, mut shelf) = filled(100);
        shelf.drop(70).unwrap();
        assert_eq!(numbers(&Folder::new(&temp.0)).unwrap(), [60]);
        for n in 100..125 {
            assert_eq!(shelf.add(minute(n), OWN), Ok(0));
            if n % 8 == 0 {
                shelf = open(&temp);
            }
        }
        assert_eq!(numbers(&Folder::new(&temp.0)).unwrap(), [60, 120]);
        assert_eq!(told(&temp), minutes(70, 125));
        assert_eq!(open(&temp).count(), 55);
    }

    /// Not every disk is divided as most are.
    #[test]
    fn a_file_takes_what_its_disk_gives_at_once() {
        let (_temp, mut shelf) = filled(130);
        let long = |shelf: &Shelf, n: usize| {
            let file = shelf.folder.path().join(name(shelf.files[n].number));
            std::fs::metadata(file).unwrap().len()
        };
        let least = |shelf: &Shelf| (0..3).map(|n| long(shelf, n)).sum::<u64>();
        assert!(shelf.unit.is_power_of_two() && shelf.bytes() >= least(&shelf));
        let folder = Folder::new(shelf.folder.path());
        assert_eq!(
            unit(&folder.path().join("not").join("there")),
            Some(shelf.unit)
        );
        shelf.unit = 1 << 16;
        let far = Rule {
            keep: Some(1000),
            may_go: true,
        };
        // The last file alone takes one of these then, and that is one byte more than there is.
        shelf.space = shelf.bytes() - shelf.files[2].size + (1 << 16) - 1;
        assert_eq!(shelf.add(minute(130), far), Ok(60));
        let last = shelf.files.last().unwrap();
        assert_eq!(
            last.size,
            long(&shelf, shelf.files.len() - 1).next_multiple_of(1 << 16)
        );
    }

    #[test]
    fn all_can_go_and_it_goes_on_after_that() {
        let (temp, mut shelf) = filled(70);
        let all = shelf.all().unwrap();
        shelf.add(minute(70), OWN).unwrap();
        shelf.drop(all.count()).unwrap();
        assert_eq!(told(&temp), minutes(70, 71));
        shelf.drop(9).unwrap();
        assert!(told(&temp).is_empty() && shelf.all().is_none());
        shelf.add(minute(71), OWN).unwrap();
        assert_eq!(shelf.all().map(|a| (a.first, a.end)), Some((71, 72)));
        assert_eq!(open(&temp).count(), 1);
    }

    #[test]
    fn what_cannot_go_is_left_and_the_rest_is_whole() {
        let (temp, _) = filled(200);
        let fault = |step, file: &str| {
            let is_it = step == Step::Write && file == name(60);
            is_it.then(|| std::io::Error::from_raw_os_error(5))
        };
        let folder = Folder::with_fault(&temp.0, fault);
        let mut shelf = Shelf::open(folder, [7; 16]).unwrap();
        let failed = Trouble::Failed(Failure::Denied);
        assert_eq!(shelf.drop(130), Err((60, failed)));
        assert_eq!((shelf.count(), told(&temp)), (140, minutes(60, 200)));
        assert_eq!(shelf.drop(10), Err((0, failed)));
        assert_eq!(told(&temp), minutes(60, 200));
    }

    /// Whatever is there is left as it is (SM-SAFE-14).
    #[test]
    fn whatever_is_not_whole_locks_it() {
        let broken = Shut::Locked(Unreadable::Broken);
        let whole = segment(60, 60).bytes();
        let half = whole[..whole.len() / 2].to_vec();
        let mut middle = whole.clone();
        middle[3000..3400].fill(b'x');
        let mut newer = whole.clone();
        newer[8] = 9;
        let all = [
            (Vec::new(), broken),
            (vec![0; whole.len()], broken),
            (half, broken),
            (middle, broken),
            (newer, Shut::Locked(Unreadable::Newer)),
            // One that belongs somewhere else.
            (segment(61, 59).bytes(), broken),
        ];
        for (bytes, why) in all {
            let (temp, _) = filled(130);
            std::fs::write(temp.0.join(name(60)), &bytes).unwrap();
            let opened = Shelf::open(Folder::new(&temp.0), [7; 16]);
            assert_eq!(opened.err(), Some(why));
            assert_eq!(std::fs::read(temp.0.join(name(60))).unwrap(), bytes);
        }
        // Whole, and of another history.
        for number in [0, 60, 120] {
            let (temp, _) = filled(130);
            let mut other = segment(number, if number == 120 { 10 } else { 60 });
            other.about.salt = [9; 16];
            std::fs::write(temp.0.join(name(number)), other.bytes()).unwrap();
            let opened = Shelf::open(Folder::new(&temp.0), [7; 16]);
            assert_eq!(opened.err(), Some(broken), "{number}");
        }
        // The only one, and of another hour.
        let temp = Temp::new();
        std::fs::write(temp.0.join(name(0)), segment(120, 10).bytes()).unwrap();
        let opened = Shelf::open(Folder::new(&temp.0), [7; 16]);
        assert_eq!(opened.err(), Some(broken));
        let (temp, _) = filled(130);
        std::fs::remove_file(temp.0.join(name(60))).unwrap();
        let opened = Shelf::open(Folder::new(&temp.0), [7; 16]);
        assert_eq!(opened.err(), Some(broken), "one between is missing");
        // One that is in use is not broken.
        let fault = |step, file: &str| {
            let is_it = step == Step::Read && file == name(0);
            is_it.then(|| std::io::Error::from_raw_os_error(32))
        };
        let (temp, _) = filled(130);
        let opened = Shelf::open(Folder::with_fault(&temp.0, fault), [7; 16]);
        assert_eq!(opened.err(), Some(Shut::Busy(Failure::InUse)));
    }

    #[test]
    fn no_more_than_three_are_put_aside_and_the_newest_stay() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let aside = Aside(&folder);
        for n in 0..5_u8 {
            folder.inner(FOLDER).write(&name(0), &[n; 9]).unwrap();
            let all = aside.all().unwrap();
            assert_eq!(all.len(), usize::from(n.min(3)));
            let go = Aside::will_drop(&all).to_vec();
            assert_eq!(go, all[..usize::from(n >= 3)]);
            let put = aside.put().unwrap();
            assert_eq!(put.bytes, 9);
            assert_eq!(aside.drop_these(&go), Ok(()));
            assert!(!temp.0.join(FOLDER).exists());
        }
        let all = aside.all().unwrap();
        let names: Vec<_> = all.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(
            names,
            ["history-000003", "history-000004", "history-000005"]
        );
        let newest = temp.0.join(KEPT).join(names[2]).join(name(0));
        assert_eq!(std::fs::read(newest).unwrap(), [4; 9]);
        // Whatever somebody else put there stays, and is told of.
        let other = temp.0.join(KEPT).join(names[0]).join("notes.txt");
        std::fs::write(&other, "x").unwrap();
        // One more than there may be, as the oldest cannot go: two are to go for the next one, and these only.
        folder.inner(FOLDER).write(&name(0), &[5; 9]).unwrap();
        aside.put().unwrap();
        assert!(aside.drop_these(&all[..1]).is_err());
        let now = aside.all().unwrap();
        assert_eq!((now.len(), Aside::will_drop(&now)), (4, &now[..2]));
        assert_eq!(aside.drop_these(&now[3..]), Ok(()));
        assert_eq!(aside.all().unwrap(), now[..3]);
        assert_eq!(aside.clear().unwrap_err().0, Some(1));
        assert!(other.exists());
        std::fs::remove_file(other).unwrap();
        assert_eq!(aside.clear(), Ok(()));
        assert!(aside.all().unwrap().is_empty());
        // There is nothing to put aside.
        assert_eq!(aside.put(), Err(Failure::Gone));
    }
}

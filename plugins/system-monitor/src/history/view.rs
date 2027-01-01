//! What the window reads of the history. It writes nothing, and holds no file longer than it takes to read it: the other
//! process may be about to replace it. A file that cannot be read takes no other with it (SM-REQ-1039).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::sync::mpsc::{channel, Receiver, RecvError, Sender, TryRecvError};
use std::sync::Arc;

use super::device::Keys;
use super::recording::Devices;
use super::segment::{Begun, Head, Place, Salt, Unreadable, HEAD, LONG};
use super::shelf::{is_placed, name, numbers};
use super::{Cell, Gap, Key, Name, Program, Time, Top, FOLDER, MEASURES};
use crate::disk::Folder;
use crate::originals::Failure;

/// Read at once.
const READERS: usize = 4;
/// More than any file of it has.
const LARGEST: u64 = 64 << 20;

/// Why there is nothing of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    Busy(Failure),
    Unreadable,
}

impl From<Unreadable> for Bad {
    fn from(_: Unreadable) -> Bad {
        Bad::Unreadable
    }
}

impl From<std::io::Error> for Bad {
    fn from(error: std::io::Error) -> Bad {
        match error.kind() {
            ErrorKind::UnexpectedEof => Bad::Unreadable,
            _ => Bad::Busy(error.into()),
        }
    }
}

/// One file.
#[derive(Clone, Debug)]
pub struct Hour {
    pub number: u64,
    /// The place of its first minute, and how many there are. Of one that cannot be read, as many as are missing there.
    pub first: u64,
    pub count: u64,
    pub head: Result<Arc<Head>, Bad>,
}

impl Hour {
    pub fn end(&self) -> u64 {
        self.first + self.count
    }

    pub fn time(&self, place: u64) -> Option<&Time> {
        let head = self.head.as_ref().ok()?;
        head.times.get(place.checked_sub(self.first)? as usize)
    }
}

/// All there is but the values.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub hours: Vec<Hour>,
    /// Every one there is in any of them, by its kind and then by when it came, with the last name it had.
    pub items: Vec<(Key, Name)>,
    /// The starts of Windows, the first one first.
    pub boots: Vec<u64>,
    /// There is one more where another is already. Nothing of it is shown.
    pub has_stray: bool,
}

impl Index {
    /// Something of it is not as it was written.
    pub fn is_damaged(&self) -> bool {
        let is_bad = |h: &Hour| matches!(h.head, Err(Bad::Unreadable));
        self.has_stray || self.hours.iter().any(is_bad)
    }

    /// The places of the first and of the one after the last.
    pub fn range(&self) -> (u64, u64) {
        let first = self.hours.first().map_or(0, |h| h.first);
        (first, self.hours.last().map_or(0, Hour::end))
    }

    pub fn is_empty(&self) -> bool {
        self.hours.is_empty()
    }

    /// Which of the files a place is in.
    pub fn hour(&self, place: u64) -> Option<usize> {
        let after = self.hours.partition_point(|h| h.first <= place);
        let n = after.checked_sub(1)?;
        (place < self.hours[n].end()).then_some(n)
    }

    pub fn time(&self, place: u64) -> Option<&Time> {
        self.hours[self.hour(place)?].time(place)
    }

    /// None as long as nothing of it can be read.
    pub fn salt(&self) -> Option<Salt> {
        let mut heads = self.hours.iter().rev().filter_map(|h| h.head.as_ref().ok());
        heads.next().map(|h| h.about.salt)
    }

    /// `folder` is that of all data.
    #[cfg(test)]
    pub fn now(folder: &Folder) -> Index {
        Index::read(&folder.inner(FOLDER), &Index::default()).unwrap()
    }

    fn read(folder: &Folder, before: &Index) -> Result<Index, Failure> {
        let numbers = match numbers(folder) {
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            numbers => numbers?,
        };
        let known: HashMap<u64, &Hour> = before.hours.iter().map(|h| (h.number, h)).collect();
        let last = before.hours.last().map(|h| h.number);
        // Only those at the ends are ever written again, and the last one of before may have been as well.
        let is_end = |n: usize, of: u64| n == 0 || n + 2 >= numbers.len() || Some(of) == last;
        let read = |(n, number): (usize, u64)| match known.get(&number) {
            Some(hour) if hour.head.is_ok() && !is_end(n, number) => Some(hour.head.clone()),
            _ => head_of(folder, number),
        };
        let all: Vec<_> = numbers.iter().copied().enumerate().collect();
        let mut heads = side_by_side(&all, |at| read(*at));
        if of_others(&heads).next().is_some() {
            // Begun anew as it was read, or since what is known of it.
            heads = side_by_side(&all, |(_, number)| head_of(folder, *number));
            let others: Vec<usize> = of_others(&heads).collect();
            others
                .into_iter()
                .for_each(|n| heads[n] = Some(Err(Bad::Unreadable)));
        }
        let mut hours: Vec<Hour> = Vec::with_capacity(heads.len());
        let mut has_stray = false;
        for (number, head) in numbers.iter().zip(heads) {
            // One that went meanwhile was deleted.
            let Some(head) = head else { continue };
            let (first, count) = match &head {
                Ok(head) => (head.about.first, head.len() as u64),
                Err(_) => (*number, 1),
            };
            // What was read is not covered by what cannot be, or does not belong there.
            let is_after = |l: &Hour| l.head.is_err() || first >= l.end();
            if first.checked_add(count).is_none() || !hours.last().is_none_or(is_after) {
                has_stray = true;
                continue;
            }
            if let Some(last) = hours.last_mut().filter(|l| l.head.is_err()) {
                last.count = first.saturating_sub(last.first).clamp(1, LONG as u64);
            }
            hours.push(Hour {
                number: *number,
                first,
                count,
                head,
            });
        }
        let mut index = Index {
            hours,
            has_stray,
            ..Index::default()
        };
        index.gather();
        Ok(index)
    }

    fn gather(&mut self) {
        let mut places: HashMap<Key, usize> = HashMap::new();
        let mut boots = HashSet::new();
        for hour in &mut self.hours {
            let Ok(head) = &mut hour.head else { continue };
            for time in &head.times {
                if boots.insert(time.boot) {
                    self.boots.push(time.boot);
                }
            }
            for (key, name, _) in &head.items {
                let at = *places.entry(*key).or_insert_with(|| {
                    self.items.push((*key, None));
                    self.items.len() - 1
                });
                let known = &mut self.items[at].1;
                if name.is_some() && name != known {
                    *known = name.clone();
                }
            }
        }
        self.items.sort_by_key(|(key, _)| key.kind);
    }
}

/// Which of them are of another history than the last one.
fn of_others(heads: &[Option<Result<Arc<Head>, Bad>>]) -> impl Iterator<Item = usize> + '_ {
    let salt = |h: &Option<Result<Arc<Head>, Bad>>| Some(h.as_ref()?.as_ref().ok()?.about.salt);
    let last = heads.iter().rev().find_map(salt);
    let is_other = move |n: &usize| salt(&heads[*n]).is_some_and(|own| Some(own) != last);
    (0..heads.len()).filter(is_other)
}

/// `of` of each, by a few threads.
fn side_by_side<A: Sync, B: Send>(all: &[A], of: impl Fn(&A) -> B + Sync) -> Vec<B> {
    let each = all.len().div_ceil(READERS).max(8);
    let of = &of;
    std::thread::scope(|scope| {
        let parts = all.chunks(each);
        let parts = parts.map(|part| scope.spawn(move || part.iter().map(of).collect::<Vec<_>>()));
        let parts: Vec<_> = parts.collect();
        let mut out = Vec::with_capacity(all.len());
        for part in parts {
            out.extend(
                part.join()
                    .unwrap_or_else(|why| std::panic::resume_unwind(why)),
            );
        }
        out
    })
}

fn file_of(folder: &Folder, number: u64) -> std::io::Result<File> {
    #[cfg(feature = "trial")]
    crate::trial::reads_history(&name(number));
    File::open(folder.path().join(name(number)))
}

/// None when it is not there any more.
fn head_of(folder: &Folder, number: u64) -> Option<Result<Arc<Head>, Bad>> {
    match file_of(folder, number) {
        Ok(mut file) => Some(head_in(&mut file, number).map(Arc::new)),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => Some(Err(e.into())),
    }
}

/// `number` is what the file is named by.
fn head_in(file: &mut File, number: u64) -> Result<Head, Bad> {
    let mut bytes = Vec::new();
    let mut needed = HEAD;
    // The second time all of it is there that is needed.
    for _ in 0..3 {
        file.seek(SeekFrom::Start(0))?;
        bytes.clear();
        file.by_ref().take(needed).read_to_end(&mut bytes)?;
        match Head::read(&bytes)? {
            // One that belongs somewhere else is not what is there.
            Begun::Whole(head) if !is_placed(number, head.about.first, head.len() as u64) => break,
            Begun::Whole(head) => return Ok(*head),
            Begun::More(more) if more <= LARGEST => needed = more,
            Begun::More(_) => break,
        }
    }
    Err(Bad::Unreadable)
}

fn part(file: &mut File, at: u32, long: u32) -> Result<Vec<u8>, Bad> {
    if u64::from(long) > LARGEST {
        return Err(Bad::Unreadable);
    }
    file.seek(SeekFrom::Start(at.into()))?;
    let mut bytes = vec![0; long as usize];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Has `of` read something of an hour. It may have been written anew since its head was read, and then that is read again.
fn within<T>(
    folder: &Folder,
    hour: &Hour,
    of: impl Fn(&mut File, &Head) -> Result<T, Bad>,
) -> Result<T, Bad> {
    let head = hour.head.as_ref().map_err(|why| *why)?;
    let mut file = file_of(folder, hour.number)?;
    of(&mut file, head).or_else(|_| {
        let now = head_in(&mut file, hour.number)?;
        // In another history the same place is another minute.
        if now.about.salt != head.about.salt {
            return Err(Bad::Unreadable);
        }
        of(&mut file, &now)
    })
}

/// The values of one item in one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    first: u64,
    cells: Vec<Cell>,
    more: Vec<u64>,
}

/// None when the item is not in it.
type Found = Option<Result<Arc<Strip>, Bad>>;

/// Those of one item in all files.
#[derive(Clone, Debug)]
pub struct Strips {
    pub key: Key,
    /// As many as there are hours.
    all: Vec<Found>,
}

/// What there is of one line in one minute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Point {
    Value {
        average: f32,
        most: f32,
        seconds: u8,
    },
    Gap(Gap),
    /// It is damaged, or cannot be read for now.
    Lost,
}

impl Strips {
    /// Those of a line in the hour of that number, from the place `first` on.
    pub fn points(&self, hour: usize, first: u64, line: usize) -> impl Iterator<Item = Point> + '_ {
        let lines = self.key.kind.lines();
        let found = self.all.get(hour).and_then(Option::as_ref);
        let none = match found {
            None => Point::Gap(Gap::Absent),
            Some(_) => Point::Lost,
        };
        let strip = found.and_then(|f| f.as_ref().ok());
        let cells = strip.map_or(&[][..], |s| {
            let skip = first.saturating_sub(s.first) as usize * lines;
            s.cells.get(skip..).unwrap_or_default()
        });
        let points = cells
            .iter()
            .skip(line)
            .step_by(lines)
            .map(|cell| match *cell {
                Cell::Value {
                    average,
                    most,
                    seconds,
                } => Point::Value {
                    average,
                    most,
                    seconds,
                },
                Cell::Gap(gap) => Point::Gap(gap),
            });
        // Its first ones may have gone meanwhile.
        let gone = strip.map_or(0, |s| s.first.saturating_sub(first)) as usize;
        let gone = std::iter::repeat_n(Point::Lost, gone);
        gone.chain(points).chain(std::iter::repeat(none))
    }

    pub fn more(&self, hour: usize, place: u64) -> Option<u64> {
        let strip = self.all.get(hour)?.as_ref()?.as_ref().ok()?;
        strip
            .more
            .get(place.checked_sub(strip.first)? as usize)
            .copied()
    }

    fn read(folder: &Folder, index: &Index, key: Key, before: Option<&Known>) -> Strips {
        let read = |hour: &Hour| -> Found {
            if let Some(known) = before.and_then(|b| b.of(hour)) {
                return known;
            }
            let own = |head: &Head| {
                let mut items = head.items.iter();
                items.find(|(k, ..)| *k == key).map(|(.., place)| *place)
            };
            match &hour.head {
                Ok(head) => own(head)?,
                Err(why) => return Some(Err(*why)),
            };
            let strip = within(folder, hour, |file, head| {
                let place: Place = own(head).ok_or(Bad::Unreadable)?;
                let bytes = part(file, place.at, place.long)?;
                let (cells, more) = head.values(key, place, &bytes)?;
                let first = head.about.first;
                Ok(Arc::new(Strip { first, cells, more }))
            });
            Some(strip)
        };
        Strips {
            key,
            all: side_by_side(&index.hours, read),
        }
    }
}

/// What was read of the item before, and by which heads.
struct Known<'a> {
    hours: HashMap<u64, (&'a Hour, &'a Found)>,
}

impl Known<'_> {
    fn new<'a>(index: &'a Index, strips: &'a Strips) -> Known<'a> {
        let hours = index.hours.iter().zip(&strips.all);
        Known {
            hours: hours.map(|(h, found)| (h.number, (h, found))).collect(),
        }
    }

    /// As long as the head is the very same nothing in the file is another.
    fn of(&self, hour: &Hour) -> Option<Found> {
        let (before, found) = self.hours.get(&hour.number)?;
        let is_same = match (&before.head, &hour.head) {
            (Ok(before), Ok(now)) => Arc::ptr_eq(before, now) || before == now,
            _ => false,
        };
        let is_read = !matches!(found, Some(Err(_)));
        (is_same && is_read).then(|| (*found).clone())
    }
}

/// The busiest of each minute of one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Busiest {
    pub first: u64,
    pub programs: Vec<Program>,
    pub tops: Vec<[Top; MEASURES]>,
}

fn busiest(folder: &Folder, hour: &Hour) -> Result<Busiest, Bad> {
    within(folder, hour, |file, head| {
        let (at, long) = head.place_of_programs();
        let (programs, tops) = head.both(&part(file, at, long)?)?;
        Ok(Busiest {
            first: head.about.first,
            programs,
            tops,
        })
    })
}

/// What is wanted of the thread that reads.
pub enum Want {
    /// All that is new since the last time.
    New,
    Item(Key),
    /// Of the hour with that place.
    Busiest(u64),
    /// Which items these devices are.
    There(Devices),
}

pub enum Got {
    /// None of the item as long as that is not read.
    Seen(Arc<Index>, Option<Arc<Strips>>),
    /// The names of the files cannot be had.
    Failed(Failure),
    /// Of the hour of that place.
    Busiest(u64, Result<Arc<Busiest>, Bad>),
    There(HashSet<Key>),
}

/// The way to the thread, which ends with this.
pub struct Viewer(Sender<Want>);

impl Viewer {
    /// `data` is the folder of all data.
    pub fn start(data: &Folder, item: Key, tell: impl Fn(Got) + Send + 'static) -> Viewer {
        let (to, wants) = channel();
        let folder = data.inner(FOLDER);
        std::thread::spawn(move || {
            let reading = Reading {
                folder,
                index: Arc::default(),
                item,
                strips: None,
                keys: None,
                is_failed: false,
                tell: Box::new(tell),
            };
            reading.work(&wants);
        });
        Viewer(to)
    }

    pub fn want(&self, what: Want) {
        let _ = self.0.send(what);
    }
}

struct Reading {
    folder: Folder,
    index: Arc<Index>,
    item: Key,
    strips: Option<Arc<Strips>>,
    keys: Option<Keys>,
    /// The last time the names of the files could not be had, and what is known of them is of before.
    is_failed: bool,
    tell: Box<dyn Fn(Got) + Send>,
}

/// Which of the devices there are now are in the history, as far as that is known.
struct There {
    all: Devices,
    /// Those that are still to be looked at.
    left: Devices,
    known: HashSet<Key>,
    /// Of the history the known ones are of.
    salt: Option<Salt>,
}

/// Of several that wait the last of each counts.
#[derive(Default)]
struct Waiting {
    new: bool,
    item: Option<Key>,
    busiest: Option<u64>,
    there: Option<There>,
}

impl Waiting {
    fn take(&mut self, want: Want) {
        match want {
            Want::New => self.new = true,
            Want::Item(key) => self.item = Some(key),
            Want::Busiest(place) => self.busiest = Some(place),
            Want::There(all) => {
                self.there = Some(There {
                    left: all.clone(),
                    all,
                    known: HashSet::new(),
                    salt: None,
                })
            }
        }
    }

    fn is_empty(&self) -> bool {
        !self.new && self.item.is_none() && self.busiest.is_none() && self.there.is_none()
    }
}

impl Reading {
    fn work(mut self, wants: &Receiver<Want>) {
        let mut waiting = Waiting::default();
        loop {
            if waiting.is_empty() {
                match wants.recv() {
                    Ok(want) => waiting.take(want),
                    Err(RecvError) => return,
                }
            }
            loop {
                match wants.try_recv() {
                    Ok(want) => waiting.take(want),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            self.next(&mut waiting);
        }
    }

    /// One of them at a time, so that what is wanted next does not wait for what takes long.
    fn next(&mut self, waiting: &mut Waiting) {
        if std::mem::take(&mut waiting.new) {
            match Index::read(&self.folder, &self.index) {
                Ok(index) => {
                    self.is_failed = false;
                    self.has_new(index, waiting.item.is_some());
                }
                Err(why) => {
                    self.is_failed = true;
                    (self.tell)(Got::Failed(why));
                }
            }
        } else if let Some(key) = waiting.item.take() {
            if self.is_failed {
                // It is read with the files, when these can be had.
                if self.item != key {
                    (self.item, self.strips) = (key, None);
                }
                return;
            }
            if self.item != key || self.strips.is_none() {
                self.item = key;
                let strips = Strips::read(&self.folder, &self.index, key, None);
                self.strips = Some(Arc::new(strips));
            }
            self.says();
        } else if let Some(place) = waiting.busiest.take() {
            let hour = self.index.hour(place).map(|n| &self.index.hours[n]);
            let found = hour.map_or(Err(Bad::Unreadable), |h| busiest(&self.folder, h));
            (self.tell)(Got::Busiest(place, found.map(Arc::new)));
        } else if let Some(mut there) = waiting.there.take() {
            let Some(salt) = self.index.salt() else {
                return;
            };
            if there.salt.replace(salt).is_some_and(|was| was != salt) {
                // Begun anew meanwhile: there each has another number.
                there.left = there.all.clone();
                there.known.clear();
            }
            let Some((kind, is)) = there.left.pop() else {
                return (self.tell)(Got::There(there.known));
            };
            if !self.keys.as_ref().is_some_and(|k| k.is_of(&salt)) {
                self.keys = Some(Keys::new(salt));
            }
            let key = self.keys.as_mut().and_then(|k| k.of(kind, is));
            there.known.extend(key);
            waiting.there = Some(there);
        }
    }

    fn has_new(&mut self, index: Index, is_for_another: bool) {
        let before = std::mem::replace(&mut self.index, Arc::new(index));
        if is_for_another {
            self.strips = None;
        }
        if self.strips.is_none() {
            self.says();
        }
        if is_for_another {
            return;
        }
        let known = self.strips.as_deref().map(|s| Known::new(&before, s));
        let strips = Strips::read(&self.folder, &self.index, self.item, known.as_ref());
        self.strips = Some(Arc::new(strips));
        self.says();
    }

    fn says(&self) {
        (self.tell)(Got::Seen(self.index.clone(), self.strips.clone()));
    }
}

#[cfg(test)]
pub mod tests;

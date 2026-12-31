//! The one that writes the history, and decides when. What was recorded is given to it minute by minute; which of them went
//! missing, and why, is known here alone, and so it says of each what was before it (SM-REQ-1014).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use super::device::{Is, Keys};
use super::segment::{Salt, Unreadable};
use super::shelf::{Aside, Rule, Shelf, Shut, Stretch, Trouble, Weighed};
use super::talk::{Ask, Done, Fault, Held, Now, Place, Plan, Stop, Told, What};
use super::{Gap, Key, Kind, Minute, FOLDER, WAITING};
use crate::diagnostics::{note, Event};
use crate::disk::Folder;
use crate::originals::Failure;
use crate::processes::copy::{kept, Names};

/// The range as long as the person has chosen none.
pub const USUAL: u32 = 720 * 60;
/// How often what cannot be read for now is tried again.
const AGAIN: Duration = Duration::from_secs(2);
/// More devices than are ever there at once.
const DEVICES: usize = 1000;

/// The last one of this run that was written.
#[derive(Clone, Copy)]
struct Last {
    /// The history it was written in, and which run of that this is.
    of: Salt,
    run: u32,
    minute: u32,
    is_whole: bool,
}

pub struct Keeper {
    /// Of all data.
    folder: Folder,
    tell: Box<dyn Fn(Told) + Send>,
    plan: Option<Plan>,
    /// What was told last.
    now: Now,
    shelf: Option<Shelf>,
    shut: Option<Shut>,
    /// When it is tried again, and as its disk slept then, when it is looked at once more whether that still does.
    again: Option<Instant>,
    later: Option<Instant>,
    /// Somebody has looked at it.
    is_seen: bool,
    waiting: VecDeque<Minute>,
    /// Why the last could not be written. None when it was, or there was none yet.
    trouble: Option<Trouble>,
    /// With the number of the question, and of which history it is.
    held: Option<(u64, Held, Salt)>,
    /// One of those that were listed for that has gone since, and the places of the others are not what they were.
    has_moved: bool,
    last: Option<Last>,
    /// From which minute on there was nothing, because of what, and for how many seconds. None is before the first one.
    lost: Vec<(Option<u32>, Gap, u64)>,
    /// The last one that was recorded. None as long as there was none in this run.
    newest: Option<u32>,
    /// Since when it is not to record, and why.
    stopped: Option<(Gap, Instant)>,
    /// Those that something is recorded of now, by the numbers they have until it is written.
    devices: HashMap<u64, Is>,
    numbers: HashMap<Is, u64>,
    /// How many ever had one.
    met: u64,
    keys: Option<Keys>,
    version: u64,
    /// As of which version the originals were listed.
    listed: Option<u64>,
    #[cfg(any(test, feature = "trial"))]
    space: Option<u64>,
}

fn seconds(of: Duration) -> u64 {
    of.as_secs_f64().round() as u64
}

fn failure(of: Trouble) -> Failure {
    match of {
        Trouble::Full => Failure::Full,
        Trouble::Failed(why) | Trouble::Shut(Shut::Busy(why)) => why,
        Trouble::Shut(Shut::Locked(_)) => Failure::Other(0),
    }
}

fn fault(of: Shut) -> Fault {
    match of {
        Shut::Busy(why) => Fault::Busy(why),
        Shut::Locked(_) => Fault::Locked,
    }
}

impl Keeper {
    pub fn new(folder: Folder, tell: impl Fn(Told) + Send + 'static) -> Keeper {
        Keeper {
            folder,
            tell: Box::new(tell),
            plan: None,
            now: Now::default(),
            shelf: None,
            shut: None,
            again: None,
            later: None,
            is_seen: false,
            waiting: VecDeque::new(),
            trouble: None,
            held: None,
            has_moved: false,
            last: None,
            lost: Vec::new(),
            newest: None,
            stopped: None,
            devices: HashMap::new(),
            numbers: HashMap::new(),
            met: 0,
            keys: None,
            version: 0,
            listed: None,
            #[cfg(any(test, feature = "trial"))]
            space: None,
        }
    }

    /// No more than so much, for whoever tries what happens then.
    #[cfg(any(test, feature = "trial"))]
    pub fn set_space(&mut self, space: Option<u64>) {
        self.space = space;
        if let (Some(shelf), Some(space)) = (&mut self.shelf, space) {
            shelf.set_space(space);
        }
    }

    pub fn is_on(&self) -> bool {
        self.plan.is_some_and(|p| p.on == Some(true))
    }

    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The number of a device in what is recorded in this run. The one it has on the disk is only made with the history.
    pub fn key(&mut self, kind: Kind, is: Is) -> Key {
        let id = *self.numbers.entry(is).or_insert_with_key(|is| {
            self.met += 1;
            self.devices.insert(self.met, is.clone());
            self.met
        });
        Key { kind, id }
    }

    /// Of devices that nothing is recorded of any more no number is kept: one that is put in again and again is another each
    /// time. `is_used` is for those whose minutes are not here yet.
    pub fn forget(&mut self, is_used: impl Fn(u64) -> bool) {
        let items = self.waiting.iter().flat_map(|m| &m.items);
        let waiting: HashSet<u64> = items.map(|i| i.key.id).collect();
        let is_used = |id: u64| waiting.contains(&id) || is_used(id);
        self.devices.retain(|id, _| is_used(*id));
        self.numbers.retain(|_, id| is_used(*id));
    }

    /// The window is gone, and with it whatever the person was asked.
    pub fn alone(&mut self, at: Instant) {
        self.is_seen = false;
        self.held = None;
        self.is_told(false, at);
    }

    pub fn ask(&mut self, ask: Ask, may_write: bool, at: Instant) {
        // Whatever else is asked is wanted by the person, for which the disk may be woken.
        let may_read = may_write || !matches!(ask, Ask::Plan(_) | Ask::Release);
        match ask {
            Ask::Plan(plan) => self.go_by(plan, may_write, at),
            Ask::Look { again } => {
                self.is_seen = true;
                if again && self.held.is_none() {
                    (self.shelf, self.shut, self.again) = (None, None, None);
                }
                self.open(at);
            }
            Ask::Hold(number, what) => {
                let held = self.hold(number, what, may_write, at);
                (self.tell)(Told::Held(number, held));
            }
            Ask::Release => self.held = None,
            Ask::Delete(number, keep) => {
                let done = self.delete(number, keep, at);
                note(match done {
                    Ok(Done::Deleted { gone, .. }) => Event::HistoryDeleted(gone, 0),
                    Err(Fault::Left(left, why)) => Event::HistoryDeleted(left, why.code()),
                    _ => Event::HistoryDeleted(0, -1),
                });
                (self.tell)(Told::Done(number, done));
            }
            Ask::Restart(number, agreed) => {
                let done = self.restart(&agreed, at);
                note(Event::HistoryRestarted(match done {
                    Err(Fault::NotKept(why)) => why.code(),
                    Err(_) => -1,
                    Ok(_) => 0,
                }));
                (self.tell)(Told::Done(number, done));
            }
            Ask::ClearOriginals(number) => {
                let cleared = Aside(&self.folder).clear();
                let done = cleared.map(|()| Done::Cleared).map_err(Fault::Originals);
                (self.tell)(Told::Done(number, done));
            }
        }
        self.is_told(may_read, at);
    }

    fn go_by(&mut self, plan: Plan, may_write: bool, at: Instant) {
        let was = self.plan.replace(plan);
        if was.map(|w| w.on) == Some(plan.on) {
            return;
        }
        if let Some((gap, since)) = self.stopped.take() {
            let long = seconds(at.saturating_duration_since(since));
            self.miss_from(self.newest, gap, long);
        }
        match plan.on {
            // Of a disk that sleeps nothing is read for this: it waits for the first that may be written.
            Some(true) if may_write => self.open(at),
            Some(true) => {}
            Some(false) => {
                self.stopped = Some((Gap::Off, at));
                self.trouble = None;
                // What was recorded until now was given before this.
                self.write(may_write, at);
                if may_write {
                    self.says_off();
                }
            }
            None => self.stopped = Some((Gap::Settings, at)),
        }
    }

    /// So that it is known at the next start too. Only in one that is open: for this none is read.
    fn says_off(&mut self) {
        if let Some(shelf) = self.shelf.as_mut().filter(|s| s.after().is_none()) {
            let agreed = shelf.agreed();
            if shelf.note(agreed, Some(Gap::Off)).is_ok() {
                self.version += 1;
            }
        }
    }

    /// From some point of that minute on there was nothing for so many seconds, and why.
    pub fn miss(&mut self, from: u32, gap: Gap, seconds: u64) {
        self.miss_from(Some(from), gap, seconds);
    }

    fn miss_from(&mut self, from: Option<u32>, gap: Gap, seconds: u64) {
        if seconds == 0 {
            return;
        }
        self.lost.push((from, gap, seconds));
        // Whatever is written next is after all that began before this. Of each reason it is enough then to have the sum,
        // however long nothing can be written.
        let front = self.waiting.front().map(|m| m.time.minute);
        let next = front.or(self.newest);
        let is_before = |from: Option<u32>| from.is_none() || from < next;
        let mut sums: BTreeMap<Gap, (Option<u32>, Gap, u64)> = BTreeMap::new();
        self.lost.retain(|&(from, gap, seconds)| {
            if is_before(from) {
                let sum = sums.entry(gap).or_insert((from, gap, 0));
                *sum = (from.max(sum.0), gap, sum.2 + seconds);
            }
            !is_before(from)
        });
        self.lost.extend(sums.into_values());
    }

    fn history(&self) -> Folder {
        self.folder.inner(FOLDER)
    }

    /// Whether it can be used now. One that is locked is not looked at again by itself.
    fn open(&mut self, at: Instant) {
        let is_locked = matches!(self.shut, Some(Shut::Locked(_)));
        if self.shelf.is_some() || is_locked || self.again.is_some_and(|again| at < again) {
            return;
        }
        let salt = crate::startup::digest::salt();
        let opened = match salt {
            Some(salt) => Shelf::open(self.history(), salt),
            None => Err(Shut::Busy(Failure::Other(-1))),
        };
        self.version += 1;
        (self.shut, self.again, self.later) = (None, None, None);
        match opened {
            #[cfg_attr(not(any(test, feature = "trial")), allow(unused_mut))]
            Ok(mut shelf) => {
                #[cfg(any(test, feature = "trial"))]
                if let Some(space) = self.space {
                    shelf.set_space(space);
                }
                self.shelf = Some(shelf);
            }
            Err(why) => self.is_shut(why, at),
        }
        let count = self.shelf.as_ref().map_or(0, Shelf::count);
        note(Event::HistoryOpened(
            count,
            match self.shut {
                None => 0,
                Some(Shut::Busy(why)) => why.code(),
                Some(Shut::Locked(Unreadable::Broken)) => -1,
                Some(Shut::Locked(Unreadable::Newer)) => -2,
            },
        ));
    }

    fn is_shut(&mut self, why: Shut, at: Instant) {
        (self.shelf, self.shut) = (None, Some(why));
        self.version += 1;
        match why {
            Shut::Busy(_) => self.again = Some(at + AGAIN),
            // Nobody is asked about one that is locked (SM-REQ-1028).
            Shut::Locked(_) => self.held = None,
        }
    }

    fn rule(&self) -> Rule {
        Rule {
            keep: self.plan.and_then(|p| p.keep),
            may_go: self.held.is_none(),
        }
    }

    /// A minute that was recorded, with nothing of its names changed yet. `names` are those that may not be in them; without
    /// them no name is kept (SM-REQ-1011).
    pub fn put(&mut self, mut minute: Minute, names: Option<&Names>, may_write: bool, at: Instant) {
        let of = |name: &mut super::Name| {
            *name = name
                .take()
                .zip(names)
                .map(|(name, names)| kept(&name, names).into());
        };
        minute.items.iter_mut().for_each(|i| of(&mut i.name));
        minute.programs.iter_mut().for_each(|p| of(&mut p.name));
        self.newest = Some(minute.time.minute);
        self.waiting.push_back(minute);
        self.write(may_write, at);
        if self.waiting.len() > WAITING {
            self.is_one_less();
            if let Some(oldest) = self.waiting.pop_front() {
                let long = oldest.time.seconds.into();
                self.miss(oldest.time.minute, Gap::NotSaved, long);
            }
        }
        self.is_told(may_write, at);
    }

    /// The next of those that wait is lost.
    fn is_one_less(&mut self) {
        let next = self.shelf.as_ref().map_or(0, Shelf::next);
        self.has_moved |= self.held.is_some_and(|(_, h, _)| h.stretch.end > next);
    }

    /// Between two minutes, for what waits.
    pub fn save(&mut self, may_write: bool, at: Instant) {
        if may_write && self.has_waiting() {
            self.write(true, at);
            self.is_told(true, at);
        }
    }

    /// Writes what waits, if it may: the disk is awake, and is not kept so by this.
    fn write(&mut self, may_write: bool, at: Instant) {
        if self.waiting.is_empty() || !may_write {
            return;
        }
        self.open(at);
        while let Some(minute) = self.waiting.pop_front() {
            let (from, long) = (minute.time.minute, u64::from(minute.time.seconds));
            let Err(why) = self.add(minute) else {
                self.trouble = None;
                continue;
            };
            self.is_one_less();
            self.trouble = Some(why);
            let mut gap = Gap::NotSaved;
            match why {
                Trouble::Shut(shut) => {
                    if matches!(shut, Shut::Locked(_)) {
                        gap = Gap::Locked;
                    }
                    if self.shelf.is_some() {
                        self.is_shut(shut, at);
                    }
                }
                // Another program has it. It is not known then whether it is still as it was.
                Trouble::Failed(Failure::InUse) => self.is_shut(Shut::Busy(Failure::InUse), at),
                Trouble::Full | Trouble::Failed(_) => {}
            }
            // Those that waited with it have no more room than this one.
            let others: u64 = self
                .waiting
                .drain(..)
                .map(|m| u64::from(m.time.seconds))
                .sum();
            self.miss(from, gap, long + others);
            note(Event::HistoryNotSaved(failure(why).code()));
        }
        if self.plan.is_some_and(|p| p.on == Some(false)) {
            self.says_off();
        }
    }

    fn add(&mut self, mut minute: Minute) -> Result<(), Trouble> {
        let rule = self.rule();
        let Some(shelf) = &mut self.shelf else {
            let why = self.shut.unwrap_or(Shut::Busy(Failure::Late));
            return Err(why.into());
        };
        let salt = shelf.salt();
        // Of what was written in another one nothing is known here.
        let last = self.last.filter(|last| last.of == salt);
        let is_another = self.last.is_some() && last.is_none();
        let next = || shelf.last().map_or(0, |t| t.run + 1);
        minute.time.run = last.map_or_else(next, |last| last.run);
        minute.time.before = match last {
            // The first there is, and what was before it was never to be recorded or was deleted.
            _ if shelf.count() == 0 => None,
            Some(last) if last.is_whole && last.minute + 1 == minute.time.minute => None,
            last => {
                let mut by: BTreeMap<Gap, u64> = BTreeMap::new();
                // What began in this one or later is not before it.
                let lost = self.lost.iter();
                let lost = lost.filter(|l| l.0 < Some(minute.time.minute));
                for (_, gap, long) in lost {
                    *by.entry(*gap).or_default() += long;
                }
                if let (None, Some(before)) = (last, shelf.last()) {
                    // The rest of it was before this run. When the clock was set back it cannot be told how long that was.
                    let ended = before.at + i64::from(before.seconds) * 1000;
                    let all = u64::try_from(minute.time.at - ended).map_or(u64::MAX, |l| l / 1000);
                    let own: u64 = by.values().sum();
                    // This program may have run all the while, and written somewhere else.
                    let why = match is_another {
                        true => Gap::Unknown,
                        false => Gap::NotRunning,
                    };
                    let why = shelf.after().unwrap_or(why);
                    let rest = all.saturating_sub(own).max(u64::from(by.is_empty()));
                    *by.entry(why).or_default() += rest;
                }
                let longest = by.into_iter().max_by_key(|(_, long)| *long);
                Some(longest.map_or(Gap::Unknown, |(gap, _)| gap))
            }
        };
        if !self.keys.as_ref().is_some_and(|k| k.is_of(&salt)) {
            self.keys = Some(Keys::new(salt));
        }
        let keys = self.keys.as_mut().ok_or(Trouble::Full)?;
        keys.keep(DEVICES);
        let mut items = Vec::with_capacity(minute.items.len());
        for mut item in minute.items {
            if let Kind::Disk | Kind::Network | Kind::Card = item.key.kind {
                let is = self.devices.get(&item.key.id).cloned();
                // One without a number could be any.
                let Some(key) = is.and_then(|is| keys.of(item.key.kind, is)) else {
                    continue;
                };
                item.key = key;
            }
            items.push(item);
        }
        minute.items = items;
        let time = minute.time;
        let gone = shelf.add(minute, rule)?;
        if gone > 0 {
            note(Event::HistoryTrimmed(gone));
        }
        self.last = Some(Last {
            of: salt,
            run: time.run,
            minute: time.minute,
            is_whole: time.seconds == 60,
        });
        // What began in this one goes on after it.
        self.lost.retain(|(from, ..)| *from >= Some(time.minute));
        self.version += 1;
        Ok(())
    }

    fn hold(
        &mut self,
        number: u64,
        what: What,
        may_write: bool,
        at: Instant,
    ) -> Result<Option<Held>, Fault> {
        (self.held, self.has_moved) = (None, false);
        self.write(may_write, at);
        self.open(at);
        let Some(shelf) = &mut self.shelf else {
            return Err(self.shut.map_or(Fault::Busy(Failure::Late), fault));
        };
        let waiting = self.waiting.len() as u64;
        let stretch = match what {
            What::Over(keep) => shelf.too_many(keep).map_err(fault)?,
            What::All => {
                let ends = |m: &Minute| m.time.at + i64::from(m.time.seconds) * 1000;
                let last = self.waiting.back().map(ends);
                let first = self.waiting.front().map(|m| m.time.at);
                let all = shelf.all();
                let all = all.or_else(|| first.map(|from| shelf.none(from)));
                all.map(|all| Stretch {
                    end: all.end + waiting,
                    to: last.unwrap_or(all.to),
                    ..all
                })
            }
        };
        let Some(stretch) = stretch.filter(|s| s.count() > 0) else {
            return Ok(None);
        };
        let held = Held {
            what,
            stretch,
            stays: shelf.count() + waiting - stretch.count(),
        };
        self.held = Some((number, held, shelf.salt()));
        Ok(Some(held))
    }

    fn delete(&mut self, number: u64, keep: Option<u32>, at: Instant) -> Result<Done, Fault> {
        let held = self.held.take().filter(|(of, ..)| *of == number);
        let (_, held, salt) = held.ok_or(Fault::Changed)?;
        if self.shelf.as_ref().is_some_and(|s| s.count() > 0) {
            // What is on the disk goes by its name. So it is read again whether that is still what was listed.
            self.shelf = None;
        }
        self.open(at);
        let Some(shelf) = &mut self.shelf else {
            return Err(self.shut.map_or(Fault::Changed, fault));
        };
        let stretch = held.stretch;
        let next = shelf.next();
        let written = stretch.end.min(next) - stretch.first.min(next);
        let first = shelf.all().map_or(next, |all| all.first);
        let is_same = first == stretch.first && shelf.salt() == salt;
        let waiting = stretch.end.saturating_sub(next);
        if self.has_moved || !is_same || waiting > self.waiting.len() as u64 {
            return Err(Fault::Changed);
        }
        let dropped = shelf.drop(written);
        self.version += 1;
        if let Err((gone, why)) = dropped {
            let fault = Fault::Left(stretch.count() - gone, failure(why));
            if let Trouble::Shut(shut) = why {
                self.is_shut(shut, at);
            }
            return Err(fault);
        }
        self.waiting.drain(..waiting as usize);
        // There may be room now. The next one tells.
        self.trouble = self.trouble.filter(|t| *t != Trouble::Full);
        let after = shelf.after();
        if keep.is_some() {
            // Those that came while the person was asked are more than the range, and go one for one.
            if let Err(why) = shelf.note(keep, after) {
                note(Event::HistoryNotSaved(why.code()));
            }
        }
        Ok(Done::Deleted {
            gone: stretch.count(),
            stay: shelf.count() + self.waiting.len() as u64,
        })
    }

    fn restart(&mut self, agreed: &[String], at: Instant) -> Result<Done, Fault> {
        if !matches!(self.shut, Some(Shut::Locked(_))) {
            return Err(Fault::Changed);
        }
        let aside = Aside(&self.folder);
        let all = aside.all().map_err(|e| Fault::NotKept(e.into()))?;
        let go = Aside::will_drop(&all);
        if !go.iter().all(|o| agreed.contains(&o.name)) {
            return Err(Fault::Changed);
        }
        let original = aside.put().map_err(Fault::NotKept)?;
        let left = aside.drop_these(go).err();
        (self.shut, self.again, self.trouble) = (None, None, None);
        self.open(at);
        Ok(Done::Restarted(original, left))
    }

    /// When [`Keeper::wait`] has something to do.
    pub fn due(&self) -> Option<Instant> {
        let again = self.again.filter(|_| self.is_seen || self.is_on())?;
        Some(self.later.map_or(again, |later| later.max(again)))
    }

    /// Nobody has asked for this, and no disk is woken for it.
    pub fn wait(&mut self, may_read: bool, at: Instant) {
        if self.due().is_some_and(|due| due <= at) {
            if !may_read {
                self.later = Some(at + AGAIN);
                return;
            }
            self.open(at);
            if self.shelf.is_some() {
                self.trouble = None;
            }
            self.is_told(true, at);
        }
    }

    /// Nothing comes after this.
    pub fn finish(&mut self, may_write: bool, at: Instant) {
        self.write(may_write, at);
    }

    /// Tells the window how it is, if that is something else than before. The originals are only looked for when the disk is
    /// awake or may be woken.
    fn is_told(&mut self, may_read: bool, at: Instant) {
        let rule = self.rule();
        let weighed = match &mut self.shelf {
            Some(shelf) => shelf.weigh(rule, USUAL),
            None => Ok(Weighed::default()),
        };
        let weighed = weighed.unwrap_or_else(|why| {
            self.is_shut(why, at);
            Weighed::default()
        });
        let place = match (&self.shelf, self.shut) {
            (Some(_), _) => Place::Ready,
            (None, None) => Place::Unread,
            (_, Some(Shut::Busy(why))) => Place::Busy(why),
            (_, Some(Shut::Locked(Unreadable::Broken))) => Place::Broken,
            (_, Some(Shut::Locked(Unreadable::Newer))) => Place::Newer,
        };
        let stop = match (self.plan.unwrap_or_default().on, self.shut, self.trouble) {
            (Some(false), ..) => Some(Stop::Off),
            (None, ..) => Some(Stop::Settings),
            (_, Some(Shut::Locked(_)), _) => Some(Stop::Locked),
            (_, Some(Shut::Busy(why)), _) => Some(Stop::Busy(why)),
            (.., Some(Trouble::Full)) => Some(Stop::Full),
            (.., Some(Trouble::Failed(why))) => Some(Stop::Failed(why)),
            // It is known before the next one comes.
            _ if weighed.is_full && self.held.is_none() => Some(Stop::Full),
            _ => None,
        };
        let is_other = self.listed != Some(self.version) || self.now.originals.is_none();
        let originals = match may_read && (is_other || self.is_seen) {
            true => {
                self.listed = Some(self.version);
                Aside(&self.folder).all().ok()
            }
            false => self.now.originals.clone(),
        };
        let now = Now {
            place,
            stop,
            all: self.shelf.as_ref().and_then(Shelf::all),
            waiting: self.waiting.len() as u32,
            weighed,
            originals,
            version: self.version,
        };
        if now != self.now {
            self.now = now.clone();
            (self.tell)(Told::Now(Box::new(now)));
        }
    }

    /// For a window that has heard nothing yet.
    pub fn tell_again(&self) {
        (self.tell)(Told::Now(Box::new(self.now.clone())));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::super::segment::{Segment, LONG};
    use super::super::shelf::{self, numbers};
    use super::super::{Cell, Part, Time};
    use super::*;
    use crate::disk::tests::Temp;
    use crate::disk::Content;
    use crate::metrics::outside::{Outside, SHORT};

    const ON: Plan = Plan {
        on: Some(true),
        keep: Some(100),
    };
    const OFF: Plan = Plan {
        on: Some(false),
        ..ON
    };

    struct Test {
        temp: Temp,
        keeper: Keeper,
        told: Arc<Mutex<Vec<Told>>>,
        at: Instant,
        /// The next minute of this run.
        next: u32,
        may_write: bool,
    }

    impl Test {
        fn new() -> Test {
            Test::of(Temp::new())
        }

        fn of(temp: Temp) -> Test {
            let told = Arc::new(Mutex::new(Vec::new()));
            let to = told.clone();
            Test {
                keeper: Keeper::new(Folder::new(&temp.0), move |t| to.lock().unwrap().push(t)),
                temp,
                told,
                at: Instant::now(),
                next: 0,
                may_write: true,
            }
        }

        fn again(self) -> Test {
            Test::of(self.temp)
        }

        fn ask(&mut self, ask: Ask) {
            self.keeper.ask(ask, self.may_write, self.at);
        }

        fn minute(&self, items: Vec<Part>) -> Minute {
            Minute {
                time: Time {
                    at: i64::from(self.next) * 60_000,
                    minute: self.next,
                    run: 0,
                    boot: 1,
                    seconds: 60,
                    before: None,
                },
                items,
                programs: Vec::new(),
                tops: Default::default(),
            }
        }

        fn put_with(&mut self, items: Vec<Part>) {
            let minute = self.minute(items);
            self.next += 1;
            self.at += Duration::from_secs(60);
            self.keeper.wait(self.may_write, self.at);
            let names = Names {
                computers: vec!["PC".into()],
                ..Names::default()
            };
            self.keeper
                .put(minute, Some(&names), self.may_write, self.at);
        }

        fn put(&mut self, count: usize) {
            for _ in 0..count {
                self.put_with(vec![part(Key::only(Kind::Processors), None)]);
            }
        }

        fn now(&self) -> &Now {
            &self.keeper.now
        }

        fn done(&self) -> Told {
            let told = self.told.lock().unwrap();
            let is = |t: &&Told| !matches!(t, Told::Now(_));
            told.iter().rev().find(is).unwrap().clone()
        }

        fn hold(&mut self, what: What) -> Held {
            self.ask(Ask::Hold(7, what));
            match self.done() {
                Told::Held(7, Ok(Some(held))) => held,
                other => panic!("{other:?}"),
            }
        }

        fn written(&self) -> Vec<Minute> {
            let folder = Folder::new(self.temp.0.join(FOLDER));
            let of = |n: u64| match folder.read(&shelf::name(n), 1 << 24) {
                Ok(Content::Bytes(bytes)) => Segment::read(&bytes).unwrap(),
                _ => panic!("not read"),
            };
            let all = numbers(&folder).unwrap().into_iter().map(of);
            all.flat_map(|s| (0..s.len()).map(|n| s.minute(n)).collect::<Vec<_>>())
                .collect()
        }

        fn times(&self) -> Vec<(u32, u32, Option<Gap>)> {
            let of = |m: Minute| (m.time.run, m.time.minute, m.time.before);
            self.written().into_iter().map(of).collect()
        }

        fn break_it(&self) {
            let first = self.temp.0.join(FOLDER).join(shelf::name(0));
            std::fs::write(first, b"").unwrap();
        }
    }

    fn part(key: Key, name: Option<&str>) -> Part {
        let cell = Cell::Value {
            average: 0.5,
            most: 0.5,
            seconds: 60,
        };
        Part {
            key,
            name: name.map(|n| Outside::of(n, SHORT).into()),
            cells: vec![cell; key.kind.lines()],
            more: 0,
        }
    }

    #[test]
    fn nothing_is_there_until_it_is_switched_on() {
        let mut test = Test::new();
        test.ask(Ask::Plan(OFF));
        test.ask(Ask::Look { again: false });
        assert_eq!(
            (test.now().place, test.now().stop),
            (Place::Ready, Some(Stop::Off))
        );
        assert!(!test.temp.0.join(FOLDER).exists());
        test.ask(Ask::Plan(ON));
        assert_eq!(test.now().stop, None);
        test.put(2);
        // It is known without asking whether there is any.
        assert_eq!(test.now().all.unwrap().count(), 2);
        test.ask(Ask::Plan(OFF));
        assert_eq!(
            (test.now().stop, test.written().len()),
            (Some(Stop::Off), 2)
        );
    }

    #[test]
    fn what_was_before_a_minute_is_said_with_it() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(2);
        // Asleep for longer than switched off.
        test.ask(Ask::Plan(OFF));
        test.at += Duration::from_secs(70);
        test.ask(Ask::Plan(ON));
        test.keeper.miss(1, Gap::Slept, 600);
        test.next += 12;
        test.put(1);
        test.next += 1;
        test.put(1);
        // The settings cannot be read.
        test.ask(Ask::Plan(Plan::default()));
        assert_eq!(test.now().stop, Some(Stop::Settings));
        test.at += Duration::from_secs(120);
        test.next += 2;
        test.ask(Ask::Plan(ON));
        test.put(1);
        let first = [
            (0, 0, None),
            (0, 1, None),
            (0, 14, Some(Gap::Slept)),
            (0, 16, Some(Gap::Unknown)),
            (0, 19, Some(Gap::Settings)),
        ];
        assert_eq!(test.times(), first);
        // Not running, and then not running after it was switched off.
        let mut test = test.again();
        test.ask(Ask::Plan(ON));
        test.put(1);
        test.ask(Ask::Plan(OFF));
        let mut test = test.again();
        test.ask(Ask::Plan(ON));
        test.put(1);
        let more = [(1, 0, Some(Gap::NotRunning)), (2, 0, Some(Gap::Off))];
        assert_eq!(test.times()[5..], more);
    }

    #[test]
    fn what_waits_for_the_disk_is_written_with_the_next_and_no_more_than_an_hour() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(1);
        test.may_write = false;
        test.put(61);
        assert_eq!((test.now().waiting, test.now().stop), (60, None));
        assert_eq!(test.written().len(), 1);
        test.may_write = true;
        test.put(1);
        // The oldest had no place to wait any more, and the next one takes none from those that are written with it.
        assert_eq!(
            test.times()[..2],
            [(0, 0, None), (0, 2, Some(Gap::NotSaved))]
        );
        assert_eq!((test.written().len(), test.now().waiting), (62, 0));
        // Or before there is a next one, and that is told as well.
        test.may_write = false;
        test.put(2);
        assert_eq!(test.now().waiting, 2);
        test.keeper.save(true, test.at);
        assert_eq!((test.written().len(), test.now().waiting), (64, 0));
    }

    /// Why there is nothing before one that waited has nothing to do with what came after it.
    #[test]
    fn what_came_later_is_no_reason_for_what_was_before() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(1);
        test.may_write = false;
        test.put(61);
        test.ask(Ask::Plan(OFF));
        test.at += Duration::from_secs(120);
        test.next += 2;
        test.ask(Ask::Plan(ON));
        test.may_write = true;
        test.put(1);
        let times = test.times();
        assert_eq!(times[1], (0, 2, Some(Gap::NotSaved)));
        assert_eq!(times[times.len() - 1], (0, 64, Some(Gap::Off)));
    }

    /// The list has 60 that wait, and as another comes the first of them is lost: as many wait then, and are not the same.
    #[test]
    fn those_that_were_not_listed_do_not_go_for_one_that_was_lost() {
        for is_written in [false, true] {
            let mut test = Test::new();
            test.ask(Ask::Plan(ON));
            test.put(1);
            test.may_write = false;
            test.put(60);
            assert_eq!(test.hold(What::All).stretch.count(), 61);
            test.put(1);
            test.keeper.save(is_written, test.at);
            test.ask(Ask::Delete(7, None));
            assert_eq!(test.done(), Told::Done(7, Err(Fault::Changed)));
            assert_eq!(test.written().len(), if is_written { 61 } else { 1 });
            // Asked again it is as it is now.
            assert_eq!(test.hold(What::All).stretch.count(), 61);
            test.ask(Ask::Delete(7, None));
            let deleted = Done::Deleted { gone: 61, stay: 0 };
            assert_eq!(test.done(), Told::Done(7, Ok(deleted)));
        }
    }

    #[test]
    fn names_are_changed_before_they_are_written_and_devices_have_numbers() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        let [a, b] = [1, 2].map(|n| test.keeper.key(Kind::Network, Is::Network(n)));
        assert_eq!(test.keeper.key(Kind::Network, Is::Network(1)), a);
        test.put_with(vec![part(a, Some("Net of PC")), part(b, None)]);
        let first = test.written().remove(0).items;
        assert_eq!(first[0].name.as_ref().unwrap().shown(), "Net of <电脑名称>");
        let own = Folder::new(test.temp.0.join(FOLDER));
        let salt = Shelf::open(own, [0; 16]).ok().unwrap().salt();
        let mut keys = Keys::new(salt);
        let key = |n, keys: &mut Keys| keys.of(Kind::Network, Is::Network(n)).unwrap();
        assert_eq!(
            [first[0].key, first[1].key],
            [key(1, &mut keys), key(2, &mut keys)]
        );
        // Without those names nothing is said to be a name.
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        let a = test.keeper.key(Kind::Network, Is::Network(1));
        let minute = test.minute(vec![part(a, Some("Net of PC"))]);
        test.keeper.put(minute, None, true, test.at);
        assert_eq!(test.written()[0].items[0].name, None);
    }

    #[test]
    fn nothing_goes_while_the_person_is_asked_and_then_only_what_was_listed() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(100);
        let held = test.hold(What::Over(40));
        assert_eq!(
            (held.stretch.first, held.stretch.end, held.stays),
            (0, 60, 40)
        );
        test.put(3);
        assert_eq!(test.written().len(), 103);
        test.ask(Ask::Release);
        test.ask(Ask::Delete(7, Some(40)));
        assert_eq!(test.done(), Told::Done(7, Err(Fault::Changed)));
        // It is over the range by a few, and those only go one by one with new ones.
        assert_eq!(test.written().len(), 103);
        test.put(1);
        assert_eq!(test.written().len(), 100);
        let held = test.hold(What::Over(40));
        assert_eq!(held.stretch.count(), 60);
        test.put(3);
        test.ask(Ask::Plan(Plan {
            keep: Some(40),
            ..ON
        }));
        test.ask(Ask::Delete(7, Some(40)));
        let deleted = Done::Deleted { gone: 60, stay: 43 };
        assert_eq!(test.done(), Told::Done(7, Ok(deleted)));
        assert_eq!(test.written()[0].time.minute, 64);
        // The three that came meanwhile go by themselves.
        assert_eq!(test.now().weighed.waits, None);
        test.put(1);
        assert_eq!(test.written().len(), 40);
    }

    #[test]
    fn all_of_it_goes_with_what_waits_and_what_comes_meanwhile_stays() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(70);
        test.may_write = false;
        test.put(2);
        let held = test.hold(What::All);
        assert_eq!((held.stretch.count(), held.stays), (72, 0));
        assert_eq!(held.stretch.to, 72 * 60_000);
        test.put(1);
        test.ask(Ask::Delete(7, None));
        assert_eq!(
            test.done(),
            Told::Done(7, Ok(Done::Deleted { gone: 72, stay: 1 }))
        );
        assert_eq!((test.written().len(), test.now().waiting), (0, 1));
        test.may_write = true;
        test.put(1);
        assert_eq!(test.times(), [(0, 72, None), (0, 73, None)]);
        // Those that waited are written before it is done.
        test.may_write = false;
        test.put(1);
        test.hold(What::All);
        test.may_write = true;
        test.put(2);
        test.ask(Ask::Delete(7, None));
        assert_eq!(test.times(), [(0, 75, None), (0, 76, None)]);
    }

    /// Nothing can be written for days: what is known of that gets no longer, and the sum is right.
    #[test]
    fn what_was_not_saved_is_summed_up_however_long_that_goes_on() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(1);
        test.keeper.miss(0, Gap::Slept, 40 * 60);
        let first = test.temp.0.join(FOLDER).join(shelf::name(0));
        let mut only = std::fs::OpenOptions::new();
        let held = only.read(true).share_mode(0).open(first).unwrap();
        for _ in 0..200 {
            test.put(1);
            assert!(test.keeper.lost.len() <= 4, "{:?}", test.keeper.lost);
        }
        drop(held);
        let sum: u64 = test.keeper.lost.iter().map(|l| l.2).sum();
        assert_eq!(sum, 40 * 60 + 200 * 60);
        test.at += AGAIN;
        test.put(1);
        assert_eq!(test.times()[1..], [(0, 201, Some(Gap::NotSaved))]);
    }

    /// Another history with as many of the same places is not the one that was listed.
    #[test]
    fn what_was_agreed_to_is_not_taken_from_another_history() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(70);
        test.hold(What::All);
        let mut other = Test::new();
        other.ask(Ask::Plan(ON));
        other.put(70);
        for number in [0, 60] {
            let of = |test: &Test| test.temp.0.join(FOLDER).join(shelf::name(number));
            std::fs::copy(of(&other), of(&test)).unwrap();
        }
        test.ask(Ask::Delete(7, None));
        assert_eq!(test.done(), Told::Done(7, Err(Fault::Changed)));
        assert_eq!(test.written().len(), 70);
    }

    /// A run that has written in one history begins anew in another, and says nothing of what it does not know.
    #[test]
    fn what_was_written_in_another_history_is_not_what_was_before() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(3);
        let mut other = Test::new();
        other.ask(Ask::Plan(ON));
        other.put(5);
        let of = |test: &Test| test.temp.0.join(FOLDER).join(shelf::name(0));
        std::fs::copy(of(&other), of(&test)).unwrap();
        test.ask(Ask::Look { again: true });
        test.next = 4;
        // Not at the first try, and it is not known any better for that.
        test.keeper.set_space(Some(0));
        test.put(1);
        assert_eq!(test.now().stop, Some(Stop::Full));
        assert_eq!(test.written().len(), 5);
        let shelf = test.keeper.shelf.as_mut().unwrap();
        shelf.set_space(1 << 20);
        test.next = 30;
        test.put(2);
        let after = test.times().split_off(5);
        assert_eq!(after, [(1, 30, Some(Gap::Unknown)), (1, 31, None)]);
    }

    /// Nothing could be written in the other one, and then the first is there again: it goes on as if that had not been.
    #[test]
    fn what_was_never_written_in_another_history_changes_nothing() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(3);
        let mut other = Test::new();
        other.ask(Ask::Plan(ON));
        other.put(5);
        let mut other = other.again();
        other.ask(Ask::Plan(ON));
        other.put(1);
        let of = |test: &Test| test.temp.0.join(FOLDER).join(shelf::name(0));
        let first = std::fs::read(of(&test)).unwrap();
        std::fs::copy(of(&other), of(&test)).unwrap();
        test.keeper.set_space(Some(0));
        test.ask(Ask::Look { again: true });
        test.put(1);
        assert_eq!(test.now().stop, Some(Stop::Full));
        std::fs::write(of(&test), first).unwrap();
        test.keeper.space = None;
        test.ask(Ask::Look { again: true });
        test.put(1);
        let after = test.times().split_off(2);
        assert_eq!(after, [(0, 2, None), (0, 4, Some(Gap::NotSaved))]);
    }

    /// It ran for ten minutes and was not to record, before there was a first one.
    #[test]
    fn what_was_before_the_first_of_a_run_counts() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(1);
        let mut test = test.again();
        for _ in 0..50 {
            test.ask(Ask::Plan(OFF));
            test.at += Duration::from_secs(12);
            test.ask(Ask::Plan(ON));
        }
        assert_eq!(test.keeper.lost, [(None, Gap::Off, 600)]);
        let mut first = test.minute(vec![part(Key::only(Kind::Processors), None)]);
        first.time.at = 12 * 60_000;
        test.keeper.put(first, None, true, test.at);
        assert_eq!(test.times()[1..], [(1, 0, Some(Gap::Off))]);
        assert!(test.keeper.lost.is_empty());
    }

    #[test]
    fn a_device_that_comes_again_and_again_is_not_kept_for_ever() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        let mut last = Key::only(Kind::Network);
        for n in 0..500 {
            last = test.keeper.key(Kind::Network, Is::Network(n));
            test.keeper.forget(|id| id == last.id);
            assert_eq!(
                (test.keeper.devices.len(), test.keeper.numbers.len()),
                (1, 1)
            );
        }
        // What waits has its number until it is written.
        test.may_write = false;
        test.put_with(vec![part(last, None)]);
        test.keeper.forget(|_| false);
        assert_eq!(test.keeper.key(Kind::Network, Is::Network(499)), last);
        let next = test.keeper.key(Kind::Network, Is::Network(500));
        assert_ne!(next, last);
        test.keeper.save(true, test.at);
        assert_eq!(test.written()[0].items.len(), 1);
        test.keeper.forget(|_| false);
        assert!(test.keeper.devices.is_empty() && test.keeper.numbers.is_empty());
    }

    /// SM-EDGE-1006: what was busy is not tried again while its disk sleeps, and at once when it is awake.
    #[test]
    fn a_disk_that_sleeps_is_not_woken_to_try_again() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(2);
        let first = test.temp.0.join(FOLDER).join(shelf::name(0));
        let mut only = std::fs::OpenOptions::new();
        let held = only.read(true).share_mode(0).open(first).unwrap();
        let mut test = test.again();
        test.ask(Ask::Plan(ON));
        assert_eq!(test.now().place, Place::Busy(Failure::InUse));
        drop(held);
        for _ in 0..5 {
            let due = test.keeper.due().unwrap();
            assert!(due > test.at, "it would never rest");
            test.at = due;
            test.keeper.wait(false, test.at);
            assert_eq!(test.now().place, Place::Busy(Failure::InUse));
        }
        // It is not as if it had only just been tried.
        test.may_write = true;
        test.put(1);
        assert_eq!((test.now().place, test.now().stop), (Place::Ready, None));
        assert_eq!(test.written().len(), 3);
    }

    /// SM-EDGE-1006.
    #[test]
    fn a_disk_that_sleeps_is_not_read_for_what_nobody_asked() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(2);
        let mut test = test.again();
        test.may_write = false;
        test.ask(Ask::Plan(ON));
        assert_eq!(test.now().place, Place::Unread);
        assert_eq!(test.now().originals, None);
        test.put(1);
        assert_eq!((test.now().place, test.now().waiting), (Place::Unread, 1));
        // The person looks, and what there is then is what is known while it sleeps again.
        test.ask(Ask::Look { again: false });
        assert_eq!(test.now().originals.as_deref(), Some(&[][..]));
        let original = test
            .temp
            .0
            .join(crate::originals::KEPT)
            .join("history-000001");
        std::fs::create_dir_all(&original).unwrap();
        std::fs::write(original.join(shelf::name(0)), b"x").unwrap();
        test.put(1);
        assert_eq!(test.now().originals.as_deref(), Some(&[][..]));
        test.may_write = true;
        test.put(1);
        assert_eq!(test.now().originals.as_ref().map(Vec::len), Some(1));
        assert_eq!(test.written().len(), 5);
    }

    #[test]
    fn a_locked_one_is_left_alone_until_it_is_put_aside() {
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        for n in 1..=4 {
            test.put(1);
            test.break_it();
            test.ask(Ask::Look { again: true });
            assert_eq!(
                (test.now().place, test.now().stop),
                (Place::Broken, Some(Stop::Locked))
            );
            test.put(1);
            test.ask(Ask::Hold(7, What::All));
            assert_eq!(test.done(), Told::Held(7, Err(Fault::Locked)));
            let agreed = match n {
                4 => {
                    test.ask(Ask::Restart(8, Vec::new()));
                    assert_eq!(test.done(), Told::Done(8, Err(Fault::Changed)));
                    assert_eq!(test.now().place, Place::Broken);
                    vec!["history-000001".to_owned()]
                }
                _ => Vec::new(),
            };
            test.ask(Ask::Restart(9, agreed));
            assert!(matches!(
                test.done(),
                Told::Done(9, Ok(Done::Restarted(_, None)))
            ));
            assert_eq!((test.now().place, test.now().stop), (Place::Ready, None));
        }
        let names = |test: &Test| -> Vec<String> {
            let all = test.now().originals.clone().unwrap();
            all.into_iter().map(|o| o.name).collect()
        };
        assert_eq!(
            names(&test),
            ["history-000002", "history-000003", "history-000004"]
        );
        test.put(1);
        test.ask(Ask::ClearOriginals(3));
        assert_eq!(test.done(), Told::Done(3, Ok(Done::Cleared)));
        assert!(names(&test).is_empty());
        assert_eq!(test.written().len(), 1);
    }

    /// Another program has the file for a while (SM-REQ-1038).
    #[test]
    fn one_that_is_busy_is_tried_again_and_nothing_takes_its_place() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(LONG);
        let first = test.temp.0.join(FOLDER).join(shelf::name(0));
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(first)
            .unwrap();
        let mut test = test.again();
        test.next = LONG as u32;
        test.ask(Ask::Plan(ON));
        assert_eq!(test.now().place, Place::Busy(Failure::InUse));
        test.put(2);
        assert_eq!(test.now().stop, Some(Stop::Busy(Failure::InUse)));
        drop(held);
        test.put(1);
        assert_eq!((test.now().place, test.now().stop), (Place::Ready, None));
        let after = test.times().split_off(LONG);
        assert_eq!(after, [(1, LONG as u32 + 2, Some(Gap::NotSaved))]);
    }

    /// It is not waited for the next time when somebody wants to know it now.
    #[test]
    fn whoever_looks_again_does_not_wait() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut test = Test::new();
        test.ask(Ask::Plan(ON));
        test.put(2);
        let first = test.temp.0.join(FOLDER).join(shelf::name(0));
        let mut only = std::fs::OpenOptions::new();
        let held = only.read(true).share_mode(0).open(first).unwrap();
        let mut test = test.again();
        test.ask(Ask::Plan(ON));
        assert_eq!(test.now().place, Place::Busy(Failure::InUse));
        drop(held);
        test.ask(Ask::Look { again: false });
        assert_eq!(test.now().place, Place::Busy(Failure::InUse));
        test.ask(Ask::Look { again: true });
        assert_eq!(test.now().place, Place::Ready);
        assert_eq!(test.keeper.due(), None);
    }

    #[test]
    fn without_room_it_stops_and_goes_on_after_the_person_has_made_some() {
        let mut test = Test::new();
        let forever = Plan {
            keep: Some(1_000_000),
            ..ON
        };
        test.ask(Ask::Plan(forever));
        test.put(3 * LONG);
        let bytes = test.now().all.unwrap().bytes;
        test.keeper.set_space(Some(bytes));
        test.ask(Ask::Release);
        // An hour has to go for one, which is as much as may.
        assert!(test.now().weighed.is_short && !test.now().weighed.is_full);
        test.ask(Ask::Hold(7, What::All));
        test.put(1);
        assert_eq!(test.now().stop, Some(Stop::Full));
        assert_eq!(test.written().len(), 3 * LONG);
        test.ask(Ask::Release);
        test.put(1);
        assert_eq!(test.now().stop, None);
        let last = test.times().pop();
        assert_eq!(last, Some((0, 181, Some(Gap::NotSaved))));
    }
}

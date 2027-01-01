//! Switching one of them off or on (SM-REQ-710 to 720, 731 to 733). Each step is written down before the next is taken, so
//! that whoever ends this program or cuts the power finds one of two things: it is on, or it is off and there is a record
//! of who did that (SM-EDGE-701). The switch is written once, and once more only to take that back.

use std::time::Duration;

use super::item::{self, Awake};
use super::records::{self, Book, Entry, NotBegun, Records};
use super::switch::{Saved, Switch};
use super::sys::{self, Held, Roots};
use super::{Key, What};
use crate::disk::Folder;
use crate::metrics::sys::file::NotRead;
use crate::originals::Failure;

/// How long somebody else who changes something is waited for (SM-REQ-717).
const WAIT: Duration = Duration::from_secs(5);

/// What was shown of it when the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub key: Key,
    pub what: What,
    pub saved: Saved,
}

/// What came of it (SM-REQ-718).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// It is as it was.
    Unchanged(Why),
    /// Nobody can say how it is now, or somebody else has settled it.
    Unsure(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Somebody else changes something, and has for as long as it was waited.
    Busy,
    Gone,
    /// It is not what was shown any more.
    Other,
    /// Its switch is not as it was shown any more.
    Switched,
    /// Its content cannot be read.
    NotRead(NotRead),
    /// The records cannot be read, so nothing is switched off.
    NoRecords,
    /// There was no record of it, or none that could be saved.
    NotSaved(Failure),
    /// It has to be asked about first.
    ToAsk(Ask),
    /// Windows did not do it, by its number.
    Refused(i32),
    /// Windows said that it was done, and it was not.
    NotTaken,
    /// It is not known that the switches are on the disk, so what they are may not outlast the power.
    NotOnDisk,
}

impl Outcome {
    /// Three of them, by numbers for the log, and Windows' own.
    pub fn code(self) -> (u32, i32) {
        let (kind, why) = match self {
            Outcome::Done => return (0, 0),
            Outcome::Unchanged(why) => (1, why),
            Outcome::Unsure(why) => (2, why),
        };
        let code = match why {
            Why::Refused(code) => code,
            Why::NotSaved(failure) => failure.code(),
            Why::Busy => -10,
            Why::Gone => -11,
            Why::Other => -12,
            Why::Switched => -13,
            Why::NotRead(_) => -14,
            Why::NoRecords => -15,
            Why::ToAsk(_) => -16,
            Why::NotTaken => -17,
            Why::NotOnDisk => -18,
        };
        (kind, code)
    }
}

/// What the person has to hear before it is switched on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// It is not what it was when it was switched off (SM-REQ-716).
    Changed,
    /// Nobody knows whether it is (SM-REQ-736, SM-EDGE-714).
    Unknown,
}

/// The moments at which a test may do something in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The record is saved, and the switch is as it was.
    Recorded,
    /// The switch is written, and nothing was read again.
    Written,
    /// It is as it is to be, and the record not yet.
    Settled,
}

/// What the steps are taken with.
pub trait World {
    type Held;
    fn hold(&mut self, wait: Duration) -> Result<Option<Self::Held>, i32>;
    /// What it is now. None when it is gone.
    fn what(&mut self, key: &Key) -> Result<Option<What>, NotRead>;
    fn saved(&mut self, key: &Key) -> Result<Saved, i32>;
    fn set(&mut self, key: &Key, to: &Saved) -> Result<(), i32>;
    /// The switches are on the disk.
    fn flush(&mut self, key: &Key) -> bool;
    fn records(&mut self) -> Records;
    fn save(&mut self, book: &Book) -> Result<(), Failure>;
    /// In tenths of microseconds since 1601.
    fn now(&mut self) -> u64;
    fn at(&mut self, _: Moment) {}
}

/// What has to be asked before this one is switched on.
pub fn ask(records: &Records, seen: &Seen) -> Option<Ask> {
    let Records::Known(book) = records else {
        return Some(Ask::Unknown);
    };
    match book.by_us(&seen.key, &seen.saved) {
        Some(entry) => match entry.is_same(&seen.what) {
            Some(true) => None,
            Some(false) => Some(Ask::Changed),
            None => Some(Ask::Unknown),
        },
        // It may be in the part of them that nobody here can read.
        None => book.has_unknown().then_some(Ask::Unknown),
    }
}

/// Whether it is still what was shown.
fn is_as_shown(world: &mut impl World, seen: &Seen) -> Result<(), Why> {
    match world.what(&seen.key) {
        Ok(None) => return Err(Why::Gone),
        Ok(Some(What::File(Err(why)))) | Err(why) => return Err(Why::NotRead(why)),
        Ok(Some(what)) if what != seen.what => return Err(Why::Other),
        Ok(Some(What::Unknown)) => return Err(Why::Other),
        Ok(Some(_)) => {}
    }
    match world.saved(&seen.key) {
        Ok(saved) if saved == seen.saved => Ok(()),
        Ok(_) => Err(Why::Switched),
        Err(code) => Err(Why::Refused(code)),
    }
}

/// Waits until nobody else changes anything.
fn hold<W: World>(world: &mut W) -> Result<W::Held, Outcome> {
    match world.hold(WAIT) {
        Ok(Some(held)) => Ok(held),
        Ok(None) => Err(Outcome::Unchanged(Why::Busy)),
        Err(code) => Err(Outcome::Unchanged(Why::Refused(code))),
    }
}

pub fn switch_off(world: &mut impl World, seen: &Seen) -> Outcome {
    let _held = match hold(world) {
        Ok(held) => held,
        Err(outcome) => return outcome,
    };
    let Records::Known(book) = world.records() else {
        return Outcome::Unchanged(Why::NoRecords);
    };
    // The record that is there may still be of the switch on the disk, whoever has switched it on since. It is written over
    // only once that is on the disk too.
    if book.find(&seen.key).is_some() && !world.flush(&seen.key) {
        return Outcome::Unchanged(Why::NotOnDisk);
    }
    if let Err(why) = is_as_shown(world, seen) {
        return Outcome::Unchanged(why);
    }
    if seen.saved.switch() != Switch::On {
        return Outcome::Unchanged(Why::Switched);
    }
    let at = world.now();
    let to = seen.saved.turned_off(at);
    let entry = Entry::new(
        seen.key.clone(),
        crate::time::since_1970(at),
        to.clone(),
        seen.saved.clone(),
        &seen.what,
    );
    let Some(entry) = entry else {
        return Outcome::Unchanged(Why::NotSaved(Failure::Other(0)));
    };
    if let Err(failure) = world.save(&book.with(entry)) {
        return Outcome::Unchanged(Why::NotSaved(failure));
    }
    world.at(Moment::Recorded);
    // Nothing else is waited for between this look and the writing.
    let outcome = match is_as_shown(world, seen) {
        Ok(()) => write(world, seen, &to),
        Err(why) => Outcome::Unchanged(why),
    };
    if let Outcome::Unchanged(_) = outcome {
        forget(world, &seen.key, &book);
    }
    outcome
}

/// `answered` is what the person was asked and said yes to.
pub fn switch_on(world: &mut impl World, seen: &Seen, answered: Option<Ask>) -> Outcome {
    let _held = match hold(world) {
        Ok(held) => held,
        Err(outcome) => return outcome,
    };
    let records = world.records();
    if seen.saved.switch() != Switch::Off {
        return Outcome::Unchanged(Why::Switched);
    }
    if let Some(ask) = ask(&records, seen).filter(|ask| answered != Some(*ask)) {
        return Outcome::Unchanged(Why::ToAsk(ask));
    }
    let own = records.book().and_then(|b| b.by_us(&seen.key, &seen.saved));
    let to = own.map_or_else(|| seen.saved.turned_on(), |entry| entry.before.clone());
    if let Err(why) = is_as_shown(world, seen) {
        return Outcome::Unchanged(why);
    }
    let outcome = write(world, seen, &to);
    if let (Outcome::Done, Some(book)) = (outcome, records.book()) {
        world.at(Moment::Settled);
        if book.find(&seen.key).is_some() {
            // The switch is on the disk already, or it would not be done. A record that cannot go does no harm.
            let _ = world.save(&book.without(&seen.key));
        }
    }
    outcome
}

/// Writes the switch and looks what came of it.
fn write(world: &mut impl World, seen: &Seen, to: &Saved) -> Outcome {
    let key = &seen.key;
    let done = world.set(key, to);
    world.at(Moment::Written);
    let not_done = match done {
        Ok(()) => Why::NotTaken,
        Err(code) => Why::Refused(code),
    };
    let what = world.what(key);
    let saved = match world.saved(key) {
        Ok(saved) => saved,
        Err(code) => return Outcome::Unsure(Why::Refused(code)),
    };
    let is_same = match &what {
        // That it cannot be read is not that it is another.
        Ok(Some(What::File(Err(why)))) | Err(why) => {
            return match saved == seen.saved {
                true => Outcome::Unchanged(not_done),
                false => Outcome::Unsure(Why::NotRead(*why)),
            }
        }
        Ok(Some(what)) => *what == seen.what,
        Ok(None) => false,
    };
    if saved == *to && is_same {
        // Windows would have it there in a while. Until then what the person is about to be told would not outlast the power.
        return match world.flush(key) {
            true => Outcome::Done,
            false => Outcome::Unsure(Why::NotOnDisk),
        };
    }
    let replaced = match what {
        Ok(None) => Why::Gone,
        _ => Why::Other,
    };
    if saved == seen.saved {
        return Outcome::Unchanged(if is_same { not_done } else { replaced });
    }
    if saved != *to {
        return Outcome::Unsure(Why::Switched);
    }
    // Something else has its name now, and is not to be switched by what was meant for the other (SM-REQ-719).
    if world.saved(key).as_ref() != Ok(to) {
        return Outcome::Unsure(Why::Switched);
    }
    let _ = world.set(key, &seen.saved);
    if world.saved(key).as_ref() != Ok(&seen.saved) {
        return Outcome::Unsure(replaced);
    }
    // What was written before may be on the disk already, and this not yet.
    match world.flush(key) {
        true => Outcome::Unchanged(replaced),
        false => Outcome::Unsure(Why::NotOnDisk),
    }
}

/// The record goes once the switch is on the disk: never the other way round. If it cannot go it does no harm, as its
/// switch tells that it is over.
fn forget(world: &mut impl World, key: &Key, book: &Book) -> bool {
    world.flush(key) && world.save(&book.without(key)).is_ok()
}

/// Those of the records that are over: the switch is there to be read, or gone, and is not what was written (SM-REQ-733).
/// Of several for the same one the last counts, and all of them go with it.
pub fn stale(book: &Book, mut saved: impl FnMut(&Key) -> Result<Saved, i32>) -> Vec<Key> {
    let is_over = |e: &&Entry| saved(&e.key).is_ok_and(|saved| saved != e.wrote);
    book.entries()
        .filter(|e| book.find(&e.key).is_some_and(|last| std::ptr::eq(last, *e)))
        .filter(is_over)
        .map(|e| e.key.clone())
        .collect()
}

/// Takes the records away that are over. Not while anybody changes something; then the next time is soon enough. Whether
/// that is done.
pub fn clean(world: &mut impl World) -> bool {
    let Ok(Some(_held)) = world.hold(Duration::ZERO) else {
        return false;
    };
    let Records::Known(book) = world.records() else {
        return false;
    };
    let over = stale(&book, |key| world.saved(key));
    let mut left = book;
    for key in &over {
        if !world.flush(key) {
            return false;
        }
        left = left.without(key);
    }
    over.is_empty() || world.save(&left).is_ok()
}

/// Windows and the files of this program.
pub struct Real<'a> {
    pub roots: &'a Roots,
    pub folder: &'a Folder,
    pub awake: &'a Awake,
}

impl World for Real<'_> {
    type Held = Held;

    fn hold(&mut self, wait: Duration) -> Result<Option<Held>, i32> {
        self.roots.hold(wait)
    }

    fn what(&mut self, key: &Key) -> Result<Option<What>, NotRead> {
        item::now(self.roots, self.awake, key)
    }

    fn saved(&mut self, key: &Key) -> Result<Saved, i32> {
        #[cfg(feature = "trial")]
        if let Some(code) = crate::trial::startup::unreadable() {
            return Err(code);
        }
        self.roots.saved(key)
    }

    fn set(&mut self, key: &Key, to: &Saved) -> Result<(), i32> {
        #[cfg(feature = "trial")]
        if let Some(done) = crate::trial::startup::instead_of_writing() {
            return done;
        }
        self.roots.set(key, to)
    }

    fn flush(&mut self, key: &Key) -> bool {
        self.roots.flush(key.origin)
    }

    fn records(&mut self) -> Records {
        Records::read(self.folder)
    }

    fn save(&mut self, book: &Book) -> Result<(), Failure> {
        book.save(self.folder)
    }

    fn now(&mut self) -> u64 {
        sys::now()
    }

    #[cfg(feature = "trial")]
    fn at(&mut self, moment: Moment) {
        crate::trial::startup::at(moment);
    }
}

/// The same for what is there for every account, by an administrator. There are no records of these (C9, C20): each is
/// switched as Windows' own settings do it, and back again in the same way.
pub struct ForAll<'a> {
    pub roots: &'a Roots,
}

impl ForAll<'_> {
    /// They are on the disk Windows is on, which never sleeps while it is asked.
    fn read(&self, key: &Key) -> Result<Option<What>, NotRead> {
        let awake: Awake = std::sync::Arc::new(|_| crate::metrics::sys::device::Power::On);
        item::now(self.roots, &awake, key)
    }
}

impl World for ForAll<'_> {
    type Held = Held;

    fn hold(&mut self, wait: Duration) -> Result<Option<Held>, i32> {
        self.roots.hold(wait)
    }

    fn what(&mut self, key: &Key) -> Result<Option<What>, NotRead> {
        self.read(key)
    }

    fn saved(&mut self, key: &Key) -> Result<Saved, i32> {
        self.roots.saved(key)
    }

    fn set(&mut self, key: &Key, to: &Saved) -> Result<(), i32> {
        self.roots.set_for_all(key, to)
    }

    fn flush(&mut self, key: &Key) -> bool {
        self.roots.flush(key.origin)
    }

    fn records(&mut self) -> Records {
        Records::Known(Book::default())
    }

    fn save(&mut self, _: &Book) -> Result<(), Failure> {
        Ok(())
    }

    fn now(&mut self) -> u64 {
        sys::now()
    }
}

/// `is_it` says whether it is still what was shown: what that was is not here.
pub fn switch_for_all(
    roots: &Roots,
    key: &Key,
    saved: Saved,
    to_off: bool,
    is_it: impl Fn(&What) -> bool,
) -> Outcome {
    let mut world = ForAll { roots };
    let what = match world.what(key) {
        Ok(Some(what)) if is_it(&what) => what,
        Ok(Some(_)) => return Outcome::Unchanged(Why::Other),
        Ok(None) => return Outcome::Unchanged(Why::Gone),
        Err(why) => return Outcome::Unchanged(Why::NotRead(why)),
    };
    let key = key.clone();
    let seen = Seen { key, what, saved };
    match to_off {
        true => switch_off(&mut world, &seen),
        false => switch_on(&mut world, &seen, None),
    }
}

/// Keeps the records that cannot be read, and begins anew. Not while anybody changes something.
pub fn begin_anew(roots: &Roots, folder: &Folder) -> Result<Option<String>, NotBegun> {
    match roots.hold(WAIT) {
        Ok(Some(_held)) => records::begin_anew(folder),
        Ok(None) => Err(NotBegun::NotKept(Failure::InUse)),
        Err(code) => Err(NotBegun::NotKept(Failure::Other(code))),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use super::super::records::tests::{entry, key, what};
    use super::super::switch::{off, LONG, ON};
    use super::*;
    use crate::settings::file::Unreadable;
    use crate::source::Lack;

    /// What stays when the program is ended. The switches on the disk may be older than those that are read.
    #[derive(Clone, Default, Debug)]
    struct Outside {
        items: BTreeMap<Key, What>,
        switches: BTreeMap<Key, Saved>,
        on_disk: BTreeMap<Key, Saved>,
        book: Book,
    }

    type Meddle = Box<dyn FnMut(&mut Outside, Moment)>;

    #[derive(Default)]
    struct Fake {
        of: Outside,
        is_busy: bool,
        broken: bool,
        full: bool,
        /// Windows does not bring the switches to the disk.
        stuck: bool,
        /// Windows says no, or says yes and does nothing.
        refuses: Option<Result<(), i32>>,
        meddle: Option<Meddle>,
        /// All that was ever there, one after the other.
        steps: Rc<RefCell<Vec<Outside>>>,
        writes: usize,
        clock: u64,
    }

    impl Fake {
        fn step(&self) {
            self.steps.borrow_mut().push(self.of.clone());
        }
    }

    impl World for Fake {
        type Held = ();

        fn hold(&mut self, _: Duration) -> Result<Option<()>, i32> {
            Ok((!self.is_busy).then_some(()))
        }

        fn what(&mut self, key: &Key) -> Result<Option<What>, NotRead> {
            Ok(self.of.items.get(key).cloned())
        }

        fn saved(&mut self, key: &Key) -> Result<Saved, i32> {
            Ok(self.of.switches.get(key).cloned().unwrap_or(Saved::None))
        }

        fn set(&mut self, key: &Key, to: &Saved) -> Result<(), i32> {
            self.writes += 1;
            if let Some(done) = self.refuses {
                return done;
            }
            match to {
                Saved::None => self.of.switches.remove(key),
                to => self.of.switches.insert(key.clone(), to.clone()),
            };
            self.step();
            Ok(())
        }

        fn flush(&mut self, _: &Key) -> bool {
            if self.stuck {
                return false;
            }
            self.of.on_disk = self.of.switches.clone();
            self.step();
            true
        }

        fn records(&mut self) -> Records {
            match self.broken {
                true => Records::Broken(Unreadable::Broken, None),
                false => Records::Known(self.of.book.clone()),
            }
        }

        fn save(&mut self, book: &Book) -> Result<(), Failure> {
            if self.full {
                return Err(Failure::Full);
            }
            self.of.book = book.clone();
            self.step();
            Ok(())
        }

        fn now(&mut self) -> u64 {
            self.clock += 1;
            self.clock
        }

        fn at(&mut self, moment: Moment) {
            if let Some(meddle) = &mut self.meddle {
                meddle(&mut self.of, moment);
                self.steps.borrow_mut().push(self.of.clone());
            }
        }
    }

    /// `a` as it is, and `b` beside it that nobody touches.
    fn with(saved: Saved) -> Fake {
        let mut fake = Fake::default();
        for name in ["a", "b"] {
            fake.of.items.insert(key(name), what("command"));
        }
        fake.of.switches.insert(key("b"), Saved::of(&off(77)));
        if saved != Saved::None {
            fake.of.switches.insert(key("a"), saved);
        }
        fake.of.on_disk = fake.of.switches.clone();
        fake
    }

    fn seen(fake: &mut Fake) -> Seen {
        let key = key("a");
        Seen {
            what: fake.of.items[&key].clone(),
            saved: fake.saved(&key).unwrap(),
            key,
        }
    }

    fn turn_off(fake: &mut Fake) -> Outcome {
        let seen = seen(fake);
        switch_off(fake, &seen)
    }

    fn turn_on(fake: &mut Fake, answered: Option<Ask>) -> Outcome {
        let seen = seen(fake);
        switch_on(fake, &seen, answered)
    }

    fn is_off(of: &BTreeMap<Key, Saved>) -> bool {
        of.get(&key("a")).is_some_and(|s| s.switch() == Switch::Off)
    }

    /// Whenever it ends, it is on, or off and by this program (SM-EDGE-701). Without power what is on the disk counts, or
    /// what is not there yet.
    fn check_every_step(fake: &Fake) {
        for of in fake.steps.borrow().iter() {
            for switches in [&of.switches, &of.on_disk] {
                let saved = switches.get(&key("a")).cloned().unwrap_or(Saved::None);
                let by_us = of.book.by_us(&key("a"), &saved).is_some();
                assert!(!is_off(switches) || by_us, "{of:?}");
            }
        }
    }

    #[test]
    fn off_and_on_again_leaves_nothing_behind() {
        let of = |first| Saved::of(&[&[first][..], &[0; LONG - 1]].concat());
        for before in [Saved::None, of(0), of(2), of(4), of(6)] {
            let mut fake = with(before.clone());
            let first = fake.of.clone();
            assert_eq!(turn_off(&mut fake), Outcome::Done);
            assert!(is_off(&fake.of.switches));
            // What it says is done outlasts the power.
            assert_eq!(fake.of.on_disk, fake.of.switches);
            let own = fake.of.switches[&key("a")].clone();
            assert!(fake.of.book.by_us(&key("a"), &own).is_some());
            assert_eq!(turn_on(&mut fake, None), Outcome::Done);
            assert_eq!(fake.of.switches, first.switches);
            assert_eq!(fake.of.items, first.items);
            assert_eq!(fake.of.book, Book::default());
            assert_eq!(fake.writes, 2);
            check_every_step(&fake);
        }
    }

    #[test]
    fn what_somebody_else_switched_off_is_switched_on_without_a_question() {
        let mut fake = with(Saved::of(&off(5)));
        assert_eq!(turn_on(&mut fake, None), Outcome::Done);
        assert_eq!(fake.of.switches[&key("a")], Saved::of(&ON));
        assert_eq!(fake.of.on_disk, fake.of.switches);
        assert_eq!(fake.of.book, Book::default());
    }

    #[test]
    fn nothing_is_written_when_it_is_not_what_was_shown() {
        let on = with(Saved::None).of;
        let change = |to: fn(&mut Outside)| {
            let mut fake = with(Saved::None);
            let seen = seen(&mut fake);
            to(&mut fake.of);
            let outcome = switch_off(&mut fake, &seen);
            assert_eq!(fake.writes, 0);
            assert_eq!(fake.of.book, Book::default());
            outcome
        };
        let gone = change(|o| drop(o.items.remove(&key("a"))));
        assert_eq!(gone, Outcome::Unchanged(Why::Gone));
        let other = change(|o| drop(o.items.insert(key("a"), what("other"))));
        assert_eq!(other, Outcome::Unchanged(Why::Other));
        let switched = change(|o| drop(o.switches.insert(key("a"), Saved::of(&ON))));
        assert_eq!(switched, Outcome::Unchanged(Why::Switched));

        for (busy, broken, full, why) in [
            (true, false, false, Why::Busy),
            (false, true, false, Why::NoRecords),
            (false, false, true, Why::NotSaved(Failure::Full)),
        ] {
            let mut fake = with(Saved::None);
            (fake.is_busy, fake.broken, fake.full) = (busy, broken, full);
            assert_eq!(turn_off(&mut fake), Outcome::Unchanged(why));
            assert_eq!(fake.writes, 0);
            assert_eq!(fake.of.switches, on.switches);
        }
    }

    /// Something happens at that moment.
    fn meddled(fake: &mut Fake, at: Moment, to: impl Fn(&mut Outside) + 'static) {
        fake.meddle = Some(Box::new(move |of, moment| {
            if moment == at {
                to(of);
            }
        }));
    }

    fn replace(of: &mut Outside) {
        of.items.insert(key("a"), what("another"));
    }

    #[test]
    fn what_comes_in_between_is_seen_and_not_switched() {
        // While the record is saved: then nothing is written at all.
        let mut fake = with(Saved::None);
        meddled(&mut fake, Moment::Recorded, replace);
        assert_eq!(turn_off(&mut fake), Outcome::Unchanged(Why::Other));
        assert_eq!((fake.writes, fake.of.book.entries().count()), (0, 0));

        // Right after it was written: it is taken back.
        let gone = |of: &mut Outside| drop(of.items.remove(&key("a")));
        for (to, why) in [(replace as fn(&mut Outside), Why::Other), (gone, Why::Gone)] {
            let mut fake = with(Saved::of(&ON));
            meddled(&mut fake, Moment::Written, to);
            assert_eq!(turn_off(&mut fake), Outcome::Unchanged(why));
            assert_eq!(fake.of.switches[&key("a")], Saved::of(&ON));
            assert_eq!(fake.of.book, Book::default());
            check_every_step(&fake);
        }

        // Somebody has switched it meanwhile: that is left alone, and the record too.
        let mut fake = with(Saved::None);
        meddled(&mut fake, Moment::Written, |of| {
            replace(of);
            of.switches.insert(key("a"), Saved::of(&off(1234)));
        });
        assert_eq!(turn_off(&mut fake), Outcome::Unsure(Why::Switched));
        assert_eq!(fake.of.switches[&key("a")], Saved::of(&off(1234)));
        assert_eq!((fake.writes, fake.of.book.entries().count()), (1, 1));
    }

    #[test]
    fn one_that_is_replaced_while_it_is_switched_on_is_off_as_before() {
        let mut fake = with(Saved::None);
        turn_off(&mut fake);
        let off = fake.of.clone();
        meddled(&mut fake, Moment::Written, replace);
        assert_eq!(turn_on(&mut fake, None), Outcome::Unchanged(Why::Other));
        assert_eq!(fake.of.switches, off.switches);
        assert_eq!(fake.of.book, off.book);
        check_every_step(&fake);
    }

    /// What was written for the other one may be on the disk already.
    #[test]
    fn one_that_is_replaced_is_as_before_on_the_disk_too() {
        let mut fake = with(Saved::None);
        turn_off(&mut fake);
        let off = fake.of.clone();
        meddled(&mut fake, Moment::Written, |of| {
            replace(of);
            of.on_disk = of.switches.clone();
        });
        assert_eq!(turn_on(&mut fake, None), Outcome::Unchanged(Why::Other));
        assert_eq!(fake.of.on_disk, off.switches);

        fake.of = off;
        fake.stuck = true;
        assert_eq!(turn_on(&mut fake, None), Outcome::Unsure(Why::NotOnDisk));
        assert_eq!(fake.of.book.entries().count(), 1);
    }

    #[test]
    fn one_that_cannot_be_read_afterwards_is_not_taken_for_another() {
        let mut fake = with(Saved::None);
        let why = NotRead::Lack(Lack::Unknown);
        meddled(&mut fake, Moment::Written, move |of| {
            of.items.insert(key("a"), What::File(Err(why)));
        });
        let unsure = Outcome::Unsure(Why::NotRead(why));
        assert_eq!(turn_off(&mut fake), unsure);
        assert!(is_off(&fake.of.switches));
        assert_eq!((fake.writes, fake.of.book.entries().count()), (1, 1));
    }

    #[test]
    fn a_refusal_is_told_and_leaves_no_record() {
        for (refuses, why) in [(Err(5), Why::Refused(5)), (Ok(()), Why::NotTaken)] {
            let mut fake = with(Saved::None);
            fake.refuses = Some(refuses);
            assert_eq!(turn_off(&mut fake), Outcome::Unchanged(why));
            assert_eq!(fake.writes, 1, "it is tried once");
            assert_eq!(fake.of.book, Book::default());
            let mut fake = with(Saved::of(&off(5)));
            fake.refuses = Some(refuses);
            assert_eq!(turn_on(&mut fake, None), Outcome::Unchanged(why));
        }
    }

    #[test]
    fn what_changed_since_is_asked_about() {
        let mut fake = with(Saved::None);
        turn_off(&mut fake);
        replace(&mut fake.of);
        let to_ask = |ask| Outcome::Unchanged(Why::ToAsk(ask));
        assert_eq!(turn_on(&mut fake, None), to_ask(Ask::Changed));
        assert_eq!(turn_on(&mut fake, Some(Ask::Unknown)), to_ask(Ask::Changed));
        assert_eq!(fake.writes, 1);
        assert_eq!(turn_on(&mut fake, Some(Ask::Changed)), Outcome::Done);
        assert_eq!(fake.of.switches.get(&key("a")), None);
    }

    #[test]
    fn without_records_it_can_be_switched_on_but_not_off() {
        let mut fake = with(Saved::None);
        turn_off(&mut fake);
        let book = fake.of.book.clone();
        fake.broken = true;
        let to_ask = Outcome::Unchanged(Why::ToAsk(Ask::Unknown));
        assert_eq!(turn_on(&mut fake, None), to_ask);
        assert_eq!(turn_on(&mut fake, Some(Ask::Unknown)), Outcome::Done);
        assert_eq!(fake.of.switches[&key("a")], Saved::of(&ON));
        assert_eq!(fake.of.book, book, "they are left as they are");
        assert_eq!(turn_off(&mut fake), Outcome::Unchanged(Why::NoRecords));
    }

    #[test]
    fn a_full_disk_does_not_keep_it_from_being_switched_on() {
        let mut fake = with(Saved::None);
        turn_off(&mut fake);
        fake.full = true;
        assert_eq!(turn_on(&mut fake, None), Outcome::Done);
        let entry = fake.of.book.entries().next().unwrap().clone();
        assert_eq!(fake.of.book.by_us(&entry.key, &Saved::None), None);
        fake.full = false;
        assert!(clean(&mut fake));
        assert_eq!(fake.of.book, Book::default());
        check_every_step(&fake);
    }

    /// Then it cannot be said that it is done, and the record stays for what may be found after the power is back.
    #[test]
    fn what_does_not_reach_the_disk_is_not_said_to_be_done() {
        let mut fake = with(Saved::None);
        fake.stuck = true;
        assert_eq!(turn_off(&mut fake), Outcome::Unsure(Why::NotOnDisk));
        assert_eq!(fake.of.book.entries().count(), 1);
        fake.stuck = false;
        assert!(fake.flush(&key("a")));
        fake.stuck = true;
        assert_eq!(turn_on(&mut fake, None), Outcome::Unsure(Why::NotOnDisk));
        assert_eq!(fake.of.book.entries().count(), 1);
        check_every_step(&fake);

        // It is on, and on the disk it is off by this program still. The record of that is not written over.
        assert!(is_off(&fake.of.on_disk) && !is_off(&fake.of.switches));
        let (book, writes) = (fake.of.book.clone(), fake.writes);
        assert_eq!(turn_off(&mut fake), Outcome::Unchanged(Why::NotOnDisk));
        assert_eq!((&fake.of.book, fake.writes), (&book, writes));
        fake.stuck = false;
        assert_eq!(turn_off(&mut fake), Outcome::Done);
        check_every_step(&fake);
    }

    #[test]
    fn records_go_when_they_are_over_and_not_before() {
        let mut fake = with(Saved::None);
        fake.of.book = ["on", "off", "gone", "other"]
            .into_iter()
            .fold(Book::default(), |book, name| book.with(entry(name, 9)));
        let wrote = Saved::of(&off(9));
        fake.of.switches.insert(key("on"), Saved::of(&ON));
        fake.of.switches.insert(key("off"), wrote.clone());
        fake.of.switches.insert(key("other"), Saved::of(&off(10)));
        // What nobody can read for now is not over.
        assert_eq!(stale(&fake.of.book, |_| Err(5)), []);
        fake.is_busy = true;
        assert!(!clean(&mut fake));
        fake.is_busy = false;
        assert!(clean(&mut fake));
        let left: Vec<_> = fake.of.book.entries().map(|e| e.key.clone()).collect();
        assert_eq!(left, [key("off")]);
        // It is gone, but its switch is still there, as it was written (SM-EDGE-702).
        assert!(fake.of.book.by_us(&key("off"), &wrote).is_some());
        assert_eq!(fake.writes, 0);
    }
}

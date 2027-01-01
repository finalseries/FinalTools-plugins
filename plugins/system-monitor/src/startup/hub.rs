//! Has all places read once in a while as long as somebody looks, each by itself: one that hangs holds up no other
//! (SM-EDGE-710). What is to be changed is done here too, one thing after the other, on a thread of its own.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::change::{self, Ask, Outcome, Real, Seen};
use super::item::{self, Awake, Found, Item, Program, State};
use super::records::{Book, NotBegun, Records};
use super::sys::Roots;
use super::{tasks, Key, Origin};
use crate::diagnostics::{note, Event};
use crate::disk::Folder;
use crate::metrics::details::{about, About, Worker};
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::sys::device::Power;
use crate::metrics::sys::file::Unread;
use crate::source::{Lack, Shown, Source};

/// Often enough for whatever another program does to be seen within ten seconds (SM-REQ-708).
pub const EVERY: Duration = Duration::from_secs(3);
/// Files that said something are looked at again after so many times.
const FILES: u64 = 20;
/// So long at first it is waited for whether a disk is at work, which is not known at once.
pub const PATIENCE: Duration = Duration::from_secs(3);
/// What could not be tidied up is tried again after that.
const TIDY: Duration = Duration::from_secs(60);

/// What was read of one place at once.
#[derive(Clone, Debug)]
struct Read {
    found: Result<Vec<Arc<Item>>, Unread>,
    /// Of the places this program can switch.
    records: Option<Records>,
    /// Some of them are over.
    is_stale: bool,
}

#[cfg(feature = "trial")]
impl crate::metrics::Counters for Read {
    fn counters(&mut self) -> Vec<&mut u64> {
        Vec::new()
    }
}

/// The records, as far as the person is told of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Known {
        /// Some of them were written by a later version.
        has_unknown: bool,
    },
    Busy,
    /// Which one of the originals goes when they are begun anew.
    Broken(Option<String>),
}

/// One of the list, with what is known of it from elsewhere.
#[derive(Clone, Debug)]
pub struct Row {
    pub item: Arc<Item>,
    /// When this program switched it off, if it was it and nobody has switched it since.
    pub by_us: Option<i64>,
    pub about: Shown<Arc<About>>,
    /// What would have to be asked before it is switched on.
    pub ask: Option<Ask>,
    /// Where it is written, as people write that.
    pub place: Arc<Outside>,
}

impl Row {
    pub fn seen(&self) -> Option<Seen> {
        Some(Seen {
            key: self.item.key.clone(),
            what: self.item.what.clone(),
            saved: self.item.saved.clone().ok()?,
        })
    }

    /// Its file is not there (SM-REQ-707).
    pub fn is_missing(&self) -> bool {
        matches!(&self.about, Shown::Value(about) if **about == About::Unavailable(Lack::NotProvided))
    }
}

/// All there is at one moment.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    /// How each place is, in the order of [`Origin::ALL`].
    pub places: Vec<(Origin, Shown<Result<(), Unread>>)>,
    pub records: Option<Told>,
}

pub enum Do {
    Off(Seen),
    On(Seen, Option<Ask>),
    BeginAnew,
    Tidy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Switched {
        seen: Seen,
        to_off: bool,
        outcome: Outcome,
    },
    Begun(Result<Option<String>, NotBegun>),
    Tidied(bool),
}

/// What everything here is read with, and written.
#[derive(Clone)]
pub struct With {
    pub roots: Arc<Roots>,
    pub folder: Folder,
    pub awake: Awake,
}

pub struct Hub {
    places: Vec<(Origin, Source<Read>)>,
    roots: Arc<Roots>,
    files: Worker<Vec<u16>, Arc<About>>,
    asks: Sender<Do>,
    done: Receiver<Did>,
    /// What was asked for and is not done, and since when.
    busy: Option<Instant>,
    /// What was switched, and when that was over, until it has been read again.
    switched: Vec<(Key, Instant)>,
    next: Option<Instant>,
    updates: u64,
    tidied: Option<Instant>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Hub {
    /// `wake` is called whenever there may be something new for [`Hub::tick`], on any thread.
    pub fn new(with: With, wake: impl Fn() + Send + Sync + 'static) -> Hub {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let to = || {
            let wake = wake.clone();
            move || wake()
        };
        let patient = patient(with.awake.clone(), Instant::now() + PATIENCE);
        let places = Origin::ALL.into_iter().map(|of| {
            let (with, mut read) = (with.clone(), reader(of));
            let patient = patient.clone();
            let read = move |_| {
                crate::metrics::read(name(of), "", || {
                    let found = read(&with.roots, &patient)?;
                    Ok(together(of, found, &with))
                })
            };
            (of, Source::new(read, to()))
        });
        let places = places.collect();
        let files = Worker::new(
            move |path: &Vec<u16>| Arc::new(about(path, |volume| patient(volume))),
            || Arc::new(About::Unavailable(Lack::Unknown)),
            to(),
        );
        let roots = with.roots.clone();
        let (asks, asked) = channel();
        let (tell, done) = channel();
        let woken = to();
        std::thread::spawn(move || {
            for what in asked {
                if tell.send(does(&with, what)).is_err() {
                    return;
                }
                woken();
            }
        });
        Hub {
            places,
            roots,
            files,
            asks,
            done,
            busy: None,
            switched: Vec::new(),
            next: None,
            updates: 0,
            tidied: None,
            wake,
        }
    }

    /// Nobody has looked for a while. What was read then is not shown as if it was of now.
    pub fn begin_again(&mut self, now: Instant) {
        self.places.iter_mut().for_each(|(_, s)| s.begin_again(now));
        self.next = None;
    }

    /// Has all of it read at once.
    pub fn hurry(&mut self) {
        self.next = None;
    }

    /// One at a time: whoever asks while something is done is told that it is not.
    pub fn ask(&mut self, what: Do, now: Instant) -> bool {
        if self.busy.is_some() {
            return false;
        }
        self.busy = Some(now);
        self.asks.send(what).is_ok()
    }

    /// Another program has switched that one just now: what is shown of it is from before.
    pub fn was_switched(&mut self, key: &Key) {
        self.switched.retain(|(of, _)| of != key);
        self.switched.push((key.clone(), Instant::now()));
        self.hurry();
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    /// What was done since the last time this was asked.
    pub fn done(&mut self) -> Vec<Did> {
        let all: Vec<Did> = self.done.try_iter().collect();
        if !all.is_empty() {
            self.busy = None;
            self.hurry();
        }
        for did in &all {
            if let Did::Switched { seen, .. } = did {
                self.switched.retain(|(of, _)| *of != seen.key);
                self.switched.push((seen.key.clone(), Instant::now()));
            }
        }
        all
    }

    /// What is shown of that one is still from before it was switched.
    pub fn is_behind(&self, key: &Key) -> bool {
        self.switched.iter().any(|(of, _)| of == key)
    }

    /// Has them read once more when the reading that was under way had begun before.
    fn catch_up(&mut self, now: Instant) {
        for (of, source) in &mut self.places {
            self.switched
                .retain(|(key, at)| key.origin != *of || source.read_at() <= *at);
            if self.switched.iter().any(|(key, _)| key.origin == *of) {
                source.ask(now, EVERY);
            }
        }
    }

    /// Takes in what has come, and asks anew when that is due. Whether anything else is to be shown now.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut is_new = false;
        for (of, source) in &mut self.places {
            let is_its = source.look(now);
            if is_its && matches!(source.shown(now), Shown::Unavailable(Lack::NoAnswer)) {
                note(Event::SourceSilent(20 + *of as u32));
            }
            is_new |= is_its;
        }
        if is_new {
            self.want_files(now);
        }
        is_new |= self.files.look(now);
        if self.next.is_none_or(|next| now >= next) {
            self.next = Some(now + EVERY);
            self.updates += 1;
            self.places.iter_mut().for_each(|(_, s)| s.ask(now, EVERY));
        }
        self.catch_up(now);
        let is_time = self.tidied.is_none_or(|at| now >= at + TIDY);
        let is_stale =
            |(_, s): &(Origin, Source<Read>)| s.shown(now).value().is_some_and(|r| r.is_stale);
        if is_time && self.busy.is_none() && self.places.iter().any(is_stale) {
            self.tidied = Some(now);
            self.ask(Do::Tidy, now);
        }
        is_new
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&self, now: Instant) -> Instant {
        let late = self.places.iter().filter_map(|(_, s)| s.changes_at());
        let all = late.chain(self.files.changes_at(now)).chain(self.next);
        all.min().unwrap_or(now)
    }

    fn want_files(&mut self, now: Instant) {
        let is_round = self.updates.is_multiple_of(FILES);
        let mut all: Vec<Vec<u16>> = Vec::new();
        for (_, source) in &self.places {
            if let Shown::Value(Read {
                found: Ok(items), ..
            }) = source.shown(now)
            {
                all.extend(items.iter().filter_map(|i| native(i)).cloned());
            }
        }
        let is_due = |about: &Arc<About>| match &**about {
            About::Said(_) => is_round,
            About::Left(why) => matches!(why, Unread::Asleep | Unread::SleepUnknown),
            About::Unavailable(_) => true,
        };
        self.files.want(all, is_due, now);
    }

    pub fn snapshot(&self, now: Instant) -> Snapshot {
        let mut rows = Vec::new();
        let mut places = Vec::new();
        let mut records = None;
        for (of, source) in &self.places {
            let shown = source.shown(now);
            places.push((
                *of,
                shown.map(|r| r.found.as_ref().map(|_| ()).map_err(|e| *e)),
            ));
            let Shown::Value(read) = shown else { continue };
            if let Some(all) = &read.records {
                records.get_or_insert_with(|| told(all));
            }
            let place = Arc::new(Outside::new(&self.roots.at(*of), LONG));
            for item in read.found.iter().flatten() {
                rows.push(self.row(item, place.clone(), read.records.as_ref(), now));
            }
        }
        Snapshot {
            rows,
            places,
            records,
        }
    }

    fn row(
        &self,
        item: &Arc<Item>,
        place: Arc<Outside>,
        records: Option<&Records>,
        now: Instant,
    ) -> Row {
        let about = match native(item) {
            Some(path) => self.files.shown(path, now).map(Arc::clone),
            None => Shown::Unavailable(Lack::Unknown),
        };
        let mut row = Row {
            by_us: None,
            about,
            ask: None,
            place,
            item: item.clone(),
        };
        if let (Some(records), Some(seen), State::Off) = (records, row.seen(), item.state) {
            let by_us = records.book().and_then(|b| b.by_us(&seen.key, &seen.saved));
            row.by_us = by_us.map(|e| e.at);
            row.ask = change::ask(records, &seen);
        }
        row
    }

    /// As [`Hub::new`] was given it.
    pub fn wake(&self) {
        (self.wake)();
    }
}

fn native(item: &Item) -> Option<&Vec<u16>> {
    match &item.program {
        Program::Known { native, .. } => native.as_ref(),
        Program::Unsure => None,
    }
}

fn told(of: &Records) -> Told {
    match of {
        Records::Known(book) => Told::Known {
            has_unknown: book.has_unknown(),
        },
        Records::Busy => Told::Busy,
        Records::Broken(_, will_drop) => Told::Broken(will_drop.clone()),
    }
}

/// For a test to have it fail.
fn name(of: Origin) -> &'static str {
    match of {
        Origin::UserRun => "startup-user-run",
        Origin::UserFolder => "startup-user-folder",
        Origin::MachineRun => "startup-machine-run",
        Origin::MachineRun32 => "startup-machine-run-32",
        Origin::MachineFolder => "startup-machine-folder",
        Origin::Tasks => "startup-package",
    }
}

type Reads = Box<dyn FnMut(&Roots, &Awake) -> Result<Found, Lack> + Send>;

fn reader(of: Origin) -> Reads {
    if of == Origin::Tasks {
        let mut reader = tasks::Reader::default();
        return Box::new(move |roots, awake| reader.read(roots, awake).map(Ok));
    }
    let mut reader = item::Reader::new(of);
    Box::new(move |roots, awake| reader.read(roots, awake))
}

/// All there is now, for whoever does not look for longer. What cannot be read is left out.
pub fn once(awake: &Awake) -> Vec<Item> {
    let roots = Roots::of_windows();
    let patient = patient(awake.clone(), Instant::now() + PATIENCE);
    let of = |of| reader(of)(&roots, &patient).ok()?.ok();
    Origin::ALL.into_iter().filter_map(of).flatten().collect()
}

/// The records are read after the switches: of one that is switched off meanwhile the record is there before.
fn together(of: Origin, found: Found, with: &With) -> Read {
    let records = of.is_own().then(|| Records::read(&with.folder));
    let is_stale = match &records {
        Some(Records::Known(book)) => {
            let own = |book: &Book| book.entries().any(|e| e.key.origin == of);
            own(book)
                && change::stale(book, |key| match key.origin == of {
                    true => with.roots.saved(key),
                    false => Err(0),
                })
                .iter()
                .any(|key| key.origin == of)
        }
        _ => false,
    };
    Read {
        found: found.map(|all| all.into_iter().map(Arc::new).collect()),
        records,
        is_stale,
    }
}

/// Waits a little for an answer that is still to come, until then.
pub fn patient(awake: Awake, until: Instant) -> Awake {
    Arc::new(move |volume| loop {
        match awake(volume) {
            Power::Unknown if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(50));
            }
            power => return power,
        }
    })
}

fn does(with: &With, what: Do) -> Did {
    let mut world = Real {
        roots: &with.roots,
        folder: &with.folder,
        awake: &with.awake,
    };
    let (seen, outcome, to_off) = match what {
        Do::Off(seen) => {
            let outcome = change::switch_off(&mut world, &seen);
            (seen, outcome, true)
        }
        Do::On(seen, answered) => {
            let outcome = change::switch_on(&mut world, &seen, answered);
            (seen, outcome, false)
        }
        Do::BeginAnew => {
            let begun = change::begin_anew(&with.roots, &with.folder);
            note(Event::RecordsBegun(
                begun.as_ref().err().map_or(0, |e| e.code()),
            ));
            return Did::Begun(begun);
        }
        Do::Tidy => return Did::Tidied(change::clean(&mut world)),
    };
    let (kind, code) = outcome.code();
    note(Event::Switched(to_off, seen.key.origin as u32, kind, code));
    Did::Switched {
        seen,
        to_off,
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::super::records;
    use super::super::sys::TEXT;
    use super::*;
    use crate::disk::tests::Temp;

    fn with(temp: &Temp) -> With {
        With {
            roots: Arc::new(Roots::apart(&temp.0)),
            folder: Folder::new(temp.0.join("data")),
            awake: Arc::new(|_| Power::On),
        }
    }

    fn key(name: &str) -> Key {
        Key::new(Origin::UserRun, &name.encode_utf16().collect::<Vec<_>>())
    }

    /// Goes on until that is so.
    fn until<T>(hub: &mut Hub, is: impl Fn(&mut Hub) -> Option<T>) -> T {
        let begin = Instant::now();
        loop {
            hub.tick(Instant::now());
            if let Some(is) = is(hub) {
                return is;
            }
            assert!(
                begin.elapsed() < Duration::from_secs(20),
                "it takes too long"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn state(hub: &Hub) -> Option<(State, bool)> {
        let snapshot = hub.snapshot(Instant::now());
        let row = snapshot.rows.iter().find(|r| r.item.key == key("a"))?;
        Some((row.item.state, row.by_us.is_some()))
    }

    #[test]
    fn one_is_switched_off_and_on_and_all_is_as_before() {
        let temp = Temp::new();
        let with = with(&temp);
        std::fs::create_dir(temp.0.join("data")).unwrap();
        with.roots.plant(&key("a"), Some((TEXT, &[b'x', 0, 0, 0])));
        let mut hub = Hub::new(with.clone(), || ());
        until(&mut hub, |h| state(h).filter(|s| *s == (State::On, false)));
        let row = hub.snapshot(Instant::now()).rows[0].clone();
        let now = Instant::now();
        assert!(hub.ask(Do::Off(row.seen().unwrap()), now));
        assert!(!hub.ask(Do::Tidy, now), "one at a time");
        let did = until(&mut hub, |h| h.done().pop());
        assert!(matches!(
            did,
            Did::Switched {
                outcome: Outcome::Done,
                to_off: true,
                ..
            }
        ));
        // What is shown until it has been read again is from before, and known to be.
        assert!(hub.is_behind(&key("a")));
        until(&mut hub, |h| {
            assert_eq!(h.is_behind(&key("a")), state(h) != Some((State::Off, true)));
            (!h.is_behind(&key("a"))).then_some(())
        });
        let row = hub.snapshot(Instant::now()).rows[0].clone();
        assert_eq!(row.ask, None);
        assert!(hub.ask(Do::On(row.seen().unwrap(), None), Instant::now()));
        let did = until(&mut hub, |h| h.done().pop());
        assert!(matches!(
            did,
            Did::Switched {
                outcome: Outcome::Done,
                to_off: false,
                ..
            }
        ));
        until(&mut hub, |h| state(h).filter(|s| *s == (State::On, false)));
        assert_eq!(
            with.roots.saved(&key("a")),
            Ok(super::super::switch::Saved::None)
        );
    }

    #[test]
    fn of_two_switched_one_after_the_other_both_are_behind() {
        let temp = Temp::new();
        let with = with(&temp);
        std::fs::create_dir(temp.0.join("data")).unwrap();
        for name in ["a", "b"] {
            with.roots.plant(&key(name), Some((TEXT, &[b'x', 0, 0, 0])));
        }
        let mut hub = Hub::new(with, || ());
        let seen = until(&mut hub, |h| {
            let rows = h.snapshot(Instant::now()).rows;
            let of = |name| rows.iter().find(|r| r.item.key == key(name))?.seen();
            Some([of("a")?, of("b")?])
        });
        // Nothing is taken in between the two, so that what is shown stays from before both.
        for seen in seen {
            assert!(hub.ask(Do::Off(seen), Instant::now()));
            let begin = Instant::now();
            while hub.done().is_empty() {
                assert!(begin.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(hub.is_behind(&key("a")) && hub.is_behind(&key("b")));
        until(&mut hub, |h| {
            let rows = h.snapshot(Instant::now()).rows;
            for row in &rows {
                let is_new = row.item.state == State::Off && row.by_us.is_some();
                assert!(is_new || h.is_behind(&row.item.key));
            }
            let is_over = !h.is_behind(&key("a")) && !h.is_behind(&key("b"));
            is_over.then_some(())
        });
    }

    #[test]
    fn a_record_that_is_over_goes_by_itself() {
        let temp = Temp::new();
        let with = with(&temp);
        std::fs::create_dir(temp.0.join("data")).unwrap();
        let book = Book::default().with(records::tests::entry("a", 9));
        book.save(&with.folder).unwrap();
        let mut hub = Hub::new(with.clone(), || ());
        until(&mut hub, |_| {
            let is_gone = Records::read(&with.folder) == Records::Known(Book::default());
            is_gone.then_some(())
        });
    }
}

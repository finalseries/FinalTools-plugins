//! Keeps what is counted, on a thread of its own: a disk that is slow holds nothing else up, and what comes meanwhile waits.
//! [`Book`] decides when something is saved, when a copy is made, and what there is to be told of it; the clock and the folder
//! are given to it, so that all of it can be tried.
//!
//! What is counted here is in [`News`] until it is saved, and goes from there only then (AS-REQ-211). All times by which
//! something is due are those of the clock that nobody can set.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use crate::disk::Folder;
use crate::stats::code::{Bad, VERSION};
use crate::stats::copy::Why;
use crate::stats::day::{Count, Day, Minutes, Names, News, Of, Totals};
use crate::stats::place::{self, Place};
use crate::stats::set::{Found, Meta, Refused, Set};
use crate::stats::when::{minute, Clocks, Watch, When};
use crate::status::{Choice, Copied, Problem, Since, Span, Stats, Today};
use crate::store::Failure;

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
/// So long after something was counted it is saved (AS-REQ-205 has 60 seconds).
const TOTALS: i64 = 45 * SECOND;
/// The single keys are saved no sooner than that after the last time (AS-REQ-206).
pub const KEYS: i64 = 60 * MINUTE;
/// Between two tries to save what could not be saved (AS-REQ-211).
const RETRY: i64 = 15 * SECOND;
/// Another program may have a file for so long before the person is told (AS-EDGE-204).
const PATIENCE: i64 = MINUTE;
/// How often it is looked what time it is, while it records.
const TICK: i64 = 5 * SECOND;
/// How often it is looked whether what was saved is there (AS-EDGE-207).
const LOOK: i64 = 30 * SECOND;
/// Between two looks at what could not be used, which may be there again.
const REOPEN: i64 = MINUTE;
/// Between two tries to make a copy.
const COPY: i64 = 10 * MINUTE;
/// On so many days there may be no copy before the person is told (AS-REQ-223).
const WITHOUT: usize = 3;
/// Of so many days it is known here in which minutes it recorded.
const DAYS_KNOWN: usize = 3;
/// On so many days something has to be recorded before the copy of an earlier version goes (AS-REQ-221).
const CONVERTED: usize = 30;

fn totals() -> i64 {
    #[cfg(feature = "trial")]
    if crate::trial::is_quick() {
        return SECOND / 5;
    }
    TOTALS
}

/// What time it is, by all clocks there are, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub clocks: Clocks,
    /// How long the computer has been on, without the time it slept.
    pub awake: i64,
}

pub trait Time {
    fn now(&self) -> Times;
    /// The same moment as the clock of the person's place shows it.
    fn local(&self, at: i64) -> i64;
}

/// What is asked of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Whether it records from now on.
    Records(bool),
    /// What was counted, by the numbers the names have that are saved.
    News(Box<News>),
    /// Whether anybody wants to know what was counted today.
    Today(bool),
    /// The person has that copy, or nothing, put in the place of what cannot be used.
    Choose(Option<u64>),
    ClockIsRight,
    /// The person has read where the old ones are.
    ReadKept,
    /// The program is about to end: all of it is to be saved, and it is to be said what was not.
    Finish,
    /// It does not end after all: the single keys wait for their time again.
    GoesOn,
}

/// What is said by it.
#[derive(Debug, PartialEq)]
pub enum Say {
    Stats(Box<Stats>, Since),
    Today(Option<Box<Today>>),
    /// From when to when something is not saved.
    Finished(Option<Span>),
}

enum Is {
    /// It is not known what there is: another program has it. The next look is then.
    Waits {
        since: i64,
        next: i64,
    },
    /// There never was anything.
    Nothing,
    Open(Box<Set>),
    /// There is something that cannot be used. The next look is then.
    Bad(Problem, i64),
}

struct Fails {
    since: i64,
    next: i64,
    why: Failure,
}

pub struct Book<T> {
    folder: Folder,
    time: T,
    /// Something was recorded before (AS-EDGE-208).
    had: bool,
    place: Option<Place>,
    is: Is,
    /// Somebody else removed or changed what there was while this runs, and what was counted since is only here.
    changed: bool,
    records: bool,
    /// When it last stopped, in milliseconds since the computer is on.
    stopped: Option<i64>,
    /// When it was last looked what time it is, while it recorded.
    last: Option<Times>,
    watch: Option<Watch>,
    /// In which minutes it recorded of the last days, and what was in doubt: of those that are saved as well.
    known: BTreeMap<Day, Totals>,
    news: News,
    /// When the first was counted that is not saved, by what the computer shows: of all but the keys, and of those.
    since: Option<i64>,
    since_keys: Option<i64>,
    /// The first of these by the other clock.
    dirty: Option<i64>,
    /// When the single keys were last saved, or this began.
    keys_at: i64,
    fails: Option<Fails>,
    looked: i64,
    /// On which day something was last saved, and a copy made.
    saved_on: Option<Day>,
    copied_on: Option<Day>,
    copy_at: i64,
    without: BTreeSet<Day>,
    has_saved: bool,
    choice: Option<Choice>,
    kept: Option<String>,
    shows_today: bool,
}

impl<T: Time> Book<T> {
    /// `had` is whether it is known that something was recorded before.
    pub fn new(folder: Folder, time: T, had: bool) -> Book<T> {
        let now = time.now().clocks.on;
        let mut book = Book {
            folder,
            time,
            had,
            place: None,
            is: Is::Waits {
                since: now,
                next: now,
            },
            changed: false,
            records: false,
            stopped: None,
            last: None,
            watch: None,
            known: BTreeMap::new(),
            news: News::default(),
            since: None,
            since_keys: None,
            dirty: None,
            keys_at: now,
            fails: None,
            looked: now,
            saved_on: None,
            copied_on: None,
            copy_at: now,
            without: BTreeSet::new(),
            has_saved: false,
            choice: None,
            kept: None,
            shows_today: false,
        };
        book.open();
        book
    }

    fn on(&self) -> i64 {
        self.time.now().clocks.on
    }

    fn today(&self) -> Option<Day> {
        let now = self.time.now().clocks.shown;
        When::of(now, |at| self.time.local(at)).map(|w| w.day)
    }

    /// How long until [`Book::goes_on`] is to be called, if nothing happens before.
    pub fn due(&self) -> Option<Duration> {
        let mut all = Vec::new();
        match &self.is {
            Is::Waits { next, .. } | Is::Bad(_, next) => all.push(*next),
            Is::Nothing => {}
            Is::Open(_) => {
                all.push(self.looked + LOOK);
                all.extend(self.copy_due());
            }
        }
        if let Some(last) = self.last {
            all.push(last.clocks.on + TICK);
        }
        all.extend(self.save_at());
        let due = all.into_iter().min()?;
        Some(Duration::from_millis((due - self.on()).max(0) as u64))
    }

    /// When something is to be saved. What nobody can save now waits for what the person says.
    fn save_at(&self) -> Option<i64> {
        if self.changed || !matches!(self.is, Is::Open(_) | Is::Nothing) {
            return None;
        }
        if let Some(fails) = &self.fails {
            return Some(fails.next);
        }
        let keys = (!self.news.keys.is_empty()).then_some(self.keys_at + KEYS);
        let totals = self.dirty.map(|at| at + totals());
        keys.into_iter().chain(totals).min()
    }

    /// Does all that is due.
    pub fn goes_on(&mut self) {
        let now = self.time.now();
        let on = now.clocks.on;
        if matches!(self.is, Is::Waits { next, .. } | Is::Bad(_, next) if next <= on) {
            self.open();
        }
        self.looks_at_the_clock(now, false);
        if matches!(self.is, Is::Open(_)) && self.looked + LOOK <= on {
            self.looks_after_it();
        }
        if self.save_at().is_some_and(|at| at <= on) {
            self.save(false);
        }
        self.makes_a_copy();
    }

    /// What was asked `at` that moment: it may be heard only later, as the disk takes its time.
    pub fn hear(&mut self, ask: Ask, at: Times) -> Option<Say> {
        match ask {
            Ask::Records(is) => {
                // Until then it was as before.
                self.looks_at_the_clock(at, true);
                if self.records && !is {
                    self.stopped = Some(at.clocks.on);
                }
                self.records = is;
                self.last = None;
                self.looks_at_the_clock(at, true);
            }
            Ask::News(news) => {
                // What was counted while it recorded may be heard of only after that.
                let was_then = self.stopped.is_some_and(|on| at.clocks.on <= on);
                if (self.records || was_then) && !self.is_bad() {
                    self.adds(&news, at.clocks);
                }
            }
            Ask::Choose(copy) => self.chooses(copy, at),
            Ask::ClockIsRight => {
                let now = self.time.now().clocks;
                if let Some(watch) = &mut self.watch {
                    watch.is_right(now);
                    self.is_to_be_noted();
                }
            }
            Ask::ReadKept => self.kept = None,
            Ask::Today(is) => self.shows_today = is,
            Ask::Finish => return Some(Say::Finished(self.finish(at))),
            Ask::GoesOn => {
                // What failed was only what is not due yet.
                if self.dirty.is_none() && !self.keys_are_due() {
                    self.fails = None;
                }
            }
        }
        None
    }

    fn is_bad(&self) -> bool {
        matches!(self.is, Is::Bad(..))
    }

    fn keys_are_due(&self) -> bool {
        !self.news.keys.is_empty() && self.on() >= self.keys_at + KEYS
    }

    /// What is written beside what was counted has changed, and the next start is to know of it.
    fn is_to_be_noted(&mut self) {
        self.dirty.get_or_insert(self.time.now().clocks.on - TOTALS);
    }

    fn adds(&mut self, news: &News, now: Clocks) {
        if !news.days.is_empty() || !news.names.is_empty() {
            self.since.get_or_insert(now.shown);
            self.dirty.get_or_insert(now.on);
        }
        if !news.keys.is_empty() {
            self.since_keys.get_or_insert(now.shown);
        }
        self.news.add(news);
    }

    /// Notes the minutes in which it recorded, and whether the clock can be believed. Only now and then, if it is not to be
    /// known `at_once`.
    fn looks_at_the_clock(&mut self, now: Times, at_once: bool) {
        let is_doubtful = self.watch.as_mut().is_some_and(|w| w.look(now.clocks));
        if !self.records || self.is_bad() {
            self.last = None;
            return;
        }
        let is_early = |l: Times| now.clocks.on < l.clocks.on + TICK;
        if !at_once && self.last.is_some_and(is_early) {
            return;
        }
        if self.last.is_some_and(|l| now.clocks.on < l.clocks.on) {
            return;
        }
        let from = match self.last {
            Some(last) if went_on(last, now) => last.clocks.shown,
            _ => now.clocks.shown,
        };
        self.last = Some(now);
        let mut news = News::default();
        let mut at = from;
        loop {
            if let Some(when) = When::of(at, |at| self.time.local(at)) {
                let day = news.days.entry(when.day).or_default();
                let all = [Of::Recorded, Of::Keys, Of::Doubtful];
                for of in &all[..2 + usize::from(is_doubtful)] {
                    day.of_mut(*of).add(when.minute, when.minute + 1);
                }
            }
            if at >= now.clocks.shown {
                break;
            }
            at = (at + MINUTE).min(now.clocks.shown);
        }
        // What is known already is nothing new.
        news.days.retain(|day, more| {
            let known = self.known.entry(*day).or_default();
            let before = known.clone();
            known.add(more);
            *known != before
        });
        while self.known.len() > DAYS_KNOWN {
            // The one furthest from now, which is not always the first: the clock may have been set back.
            let Some(today) = self.today() else { break };
            let days = self.known.keys().copied();
            let Some(far) = days.max_by_key(|d| d.0.abs_diff(today.0)) else {
                break;
            };
            self.known.remove(&far);
        }
        if !news.days.is_empty() {
            self.adds(&news, now.clocks);
        }
    }

    fn waits(&mut self) {
        let now = self.on();
        let since = match self.is {
            Is::Waits { since, .. } => since,
            _ => now,
        };
        let next = now + TICK;
        self.is = Is::Waits { since, next };
    }

    fn bad(&mut self, problem: Problem) {
        // Nothing more is recorded before the person has said what is to become of it (AS-REQ-218). What was counted until now
        // stays here for what there is then.
        self.renumbers(&Names::default());
        (self.fails, self.choice) = (None, None);
        if matches!(problem, Problem::StatsDamaged | Problem::StatsMissing) {
            self.offers();
        }
        self.is = Is::Bad(problem, self.on() + REOPEN);
    }

    /// What waits has the numbers of the content there was until now, and gets those of another one.
    fn renumbers(&mut self, to: &Names) {
        let none = Names::default();
        let from = match &self.is {
            Is::Open(before) => before.names(),
            _ => &none,
        };
        self.news.rebase(from, to);
    }

    fn open(&mut self) {
        if self.place.is_none() {
            match Place::new(self.folder.clone()) {
                Ok(Some(place)) => self.place = Some(place),
                // Another process has it, or the disk does not answer.
                Ok(None) | Err(_) => return self.waits(),
            }
        }
        let Some(place) = &self.place else { return };
        match place.open() {
            Found::Set(set) => self.takes(set),
            Found::Nothing if self.had || self.has_left_something() => {
                self.bad(Problem::StatsMissing)
            }
            Found::Nothing => {
                self.choice = None;
                let now = self.time.now().clocks;
                self.watch
                    .get_or_insert_with(|| Watch::new(now, None, None));
                self.is = Is::Nothing;
            }
            Found::Bad(Bad::Later) => self.bad(Problem::StatsLater),
            Found::Bad(Bad::Damaged) => self.bad(Problem::StatsDamaged),
            Found::Failed(_) => self.waits(),
        }
    }

    /// There is a copy, or something that was put aside: so there was something. Also where nobody can say.
    fn has_left_something(&self) -> bool {
        let is_one = |name: &String| {
            let is_own = place::files_of(name);
            let names = self.folder.inner(name).names();
            name != place::STATS
                && is_own.is_some_and(|is| names.map_or(true, |all| all.iter().any(|n| is(n))))
        };
        let all = self.folder.everything();
        all.map_or(true, |all| all.iter().flatten().any(is_one))
    }

    /// Goes on with that content.
    fn takes(&mut self, mut set: Box<Set>) {
        let now = self.time.now().clocks;
        if set.version() < VERSION {
            let today = self.today().unwrap_or(Day::FIRST);
            let place = self.place.as_ref().expect("it is from there");
            if place.convert(&mut set, minute(now.shown), today).is_err() {
                return self.bad(Problem::StatsNotConverted);
            }
        }
        self.renumbers(set.names());
        let meta = set.meta();
        self.watch
            .get_or_insert_with(|| Watch::new(now, meta.saved, meta.doubt));
        self.without = meta.without_copy.clone();
        self.is = Is::Open(set);
        (self.had, self.changed, self.choice) = (true, false, None);
        self.looked = now.on;
    }

    /// What can be done about one that cannot be used.
    fn offers(&mut self) {
        let Some(place) = &self.place else { return };
        let copies = place.copies();
        let mut all = Vec::new();
        for (number, _) in copies.all().unwrap_or_default().into_iter().rev() {
            let Ok((head, _, sum)) = copies.look(number) else {
                continue;
            };
            let count = |of: &[Count]| {
                let many: u128 = of.iter().map(|c| sum.counts[*c as usize]).sum();
                u64::try_from(many).unwrap_or(u64::MAX)
            };
            all.push(Copied {
                number,
                made: i64::try_from(head.made).unwrap_or(0).saturating_mul(MINUTE),
                days: sum.days,
                keys: count(&[Count::Keys]),
                clicks: count(&[
                    Count::Left,
                    Count::Right,
                    Count::Middle,
                    Count::Back,
                    Count::Forward,
                ]),
                used: count(&[Count::Used]),
            });
        }
        self.choice = Some(Choice {
            copies: all,
            failed: false,
        });
    }

    fn chooses(&mut self, copy: Option<u64>, at: Times) {
        let offered = self.choice.as_ref().is_some_and(|c| {
            copy.is_none_or(|number| c.copies.iter().any(|of| of.number == number))
        });
        let can_be = self.changed
            || matches!(
                self.is,
                Is::Bad(Problem::StatsDamaged | Problem::StatsMissing, _)
            );
        let (true, Some(place)) = (offered && can_be, &self.place) else {
            return;
        };
        let now = self.time.now().clocks;
        let doubt = self.watch.as_ref().and_then(|w| w.doubt(now));
        match place.replace(copy, |meta| meta.doubt = doubt) {
            Ok((set, kept)) => {
                self.kept = kept;
                (self.fails, self.looked) = (None, now.on);
                self.takes(set);
                // It records from then on, as the person has wanted all the time.
                self.last = None;
                self.known.clear();
                self.looks_at_the_clock(at, true);
            }
            Err(_) => {
                // All is as it was, and the person can choose once more.
                self.kept = None;
                if let Some(choice) = &mut self.choice {
                    let copies = place.copies();
                    choice.copies.retain(|of| copies.look(of.number).is_ok());
                    choice.failed = true;
                }
            }
        }
    }

    /// Whether what was saved is there as it was left.
    fn looks_after_it(&mut self) {
        self.looked = self.on();
        let Is::Open(set) = &mut self.is else { return };
        match set.is_as_left().map(drop) {
            Ok(()) => (self.changed, self.choice) = (false, None),
            Err(Refused::Changed) => self.is_changed(),
            // That it cannot be saved is known when it is.
            Err(Refused::Failed(_)) => {}
        }
    }

    fn is_changed(&mut self) {
        if !std::mem::replace(&mut self.changed, true) {
            self.fails = None;
            self.offers();
        }
    }

    /// Saves what there is, the single keys only when it is time for that, or at the end. Whether all of that is saved.
    fn save(&mut self, all: bool) -> bool {
        let now = self.time.now().clocks;
        let with_keys = !self.news.keys.is_empty() && (all || now.on >= self.keys_at + KEYS);
        if self.dirty.is_none() && !with_keys {
            // What failed were the single keys, before it was time for them: somebody wanted to end it and may still want that.
            if let Some(fails) = &mut self.fails {
                fails.next = now.on + RETRY;
            }
            return true;
        }
        if matches!(self.is, Is::Nothing) {
            if let Err(why) = self.begins() {
                return self.failed(why, now.on);
            }
        }
        if self.changed {
            return false;
        }
        let Is::Open(set) = &mut self.is else {
            return false;
        };
        let doubt = self.watch.as_ref().and_then(|w| w.doubt(now));
        let (news, without) = (&self.news, &self.without);
        let done = set.save(news, with_keys, |meta| {
            change(meta, news, now.shown, with_keys, without);
            meta.doubt = doubt;
            if doubt.is_none() {
                meta.saved = Some(minute(now.shown));
            }
        });
        match done {
            Ok(()) => {}
            Err(Refused::Changed) => {
                self.is_changed();
                return false;
            }
            Err(Refused::Failed(e)) => return self.failed(e.into(), now.on),
        }
        if !self.news.days.is_empty() {
            self.saved_on = self.today();
        }
        self.news.days.clear();
        self.news.names = Default::default();
        (self.since, self.dirty, self.fails) = (None, None, None);
        if with_keys {
            self.news.keys.clear();
            (self.since_keys, self.keys_at) = (None, now.on);
        }
        self.has_saved = true;
        self.looked = now.on;
        self.lets_go_of_the_earlier(doubt.is_some());
        true
    }

    fn failed(&mut self, why: Failure, on: i64) -> bool {
        let since = self.fails.as_ref().map_or(on, |f| f.since);
        let next = on + RETRY;
        self.fails = Some(Fails { since, next, why });
        false
    }

    /// Makes the first content there ever was, if there is still none: somebody may have put back what was there once.
    fn begins(&mut self) -> Result<(), Failure> {
        let place = self.place.as_ref().ok_or(Failure::Busy)?;
        match place.open() {
            Found::Nothing => {}
            Found::Set(set) => {
                // What was saved then says more of what time it can be, if nothing is known to be wrong.
                self.watch = self.watch.take().filter(Watch::is_doubtful);
                self.takes(set);
                return Ok(());
            }
            Found::Bad(Bad::Later) => {
                self.bad(Problem::StatsLater);
                return Ok(());
            }
            Found::Bad(Bad::Damaged) => {
                self.bad(Problem::StatsDamaged);
                return Ok(());
            }
            Found::Failed(e) => return Err(e.into()),
        }
        let (set, kept) = place.replace(None, |_| {}).map_err(|e| match e {
            crate::stats::copy::Failed::Io(e) => Failure::from(e),
            crate::stats::copy::Failed::Bad(_) => Failure::Other(-1),
        })?;
        // Something may have come there in the last moment.
        self.kept = kept;
        self.takes(set);
        Ok(())
    }

    /// The copy of what an earlier version wrote goes once there is enough of this one (AS-REQ-221).
    fn lets_go_of_the_earlier(&mut self, is_doubtful: bool) {
        let (Is::Open(set), Some(place)) = (&mut self.is, &self.place) else {
            return;
        };
        let done = set.meta().converted.as_ref();
        let Some(of) = done.filter(|c| c.days.len() >= CONVERTED && !is_doubtful) else {
            return;
        };
        if place.copies().remove(of.copy).is_ok() {
            // What fails is tried again after the next save.
            let _ = set.save(&News::default(), false, |meta| meta.converted = None);
        }
    }

    /// When a copy is to be made: one on each day on which something was saved, and none while the clock may be wrong
    /// (AS-REQ-222).
    fn copy_due(&self) -> Option<i64> {
        let is_doubtful = self.watch.as_ref().is_none_or(|w| w.is_doubtful());
        let day = self.saved_on.filter(|day| self.copied_on != Some(*day))?;
        let is_due = self.today() == Some(day) && !is_doubtful && !self.changed;
        is_due.then_some(self.copy_at)
    }

    fn makes_a_copy(&mut self) {
        let on = self.on();
        if self.copy_due().is_none_or(|at| at > on) {
            return;
        }
        let (Is::Open(set), Some(place), Some(today)) = (&self.is, &self.place, self.saved_on)
        else {
            return;
        };
        let copies = place.copies();
        let made = minute(self.time.now().clocks.shown);
        let is_there = copies.all().is_ok_and(|all| {
            let mut heads = all.iter().filter_map(|(_, head)| *head);
            heads.any(|h| h.why == Why::Daily && h.day == today && copies.look(h.number).is_ok())
        });
        if is_there || copies.make(set.folder(), Why::Daily, made, today).is_ok() {
            self.copied_on = Some(today);
            if !std::mem::take(&mut self.without).is_empty() {
                self.is_to_be_noted();
            }
            // What does not go now goes tomorrow.
            let _ = copies.thin_out();
        } else {
            self.copy_at = on + COPY;
            if self.without.insert(today) {
                self.is_to_be_noted();
            }
        }
    }

    /// Saves all of it. From when to when something is not saved, if that is so.
    pub fn finish(&mut self, at: Times) -> Option<Span> {
        self.looks_at_the_clock(at, true);
        if self.save(true) {
            return None;
        }
        // The clock may have been set back since.
        let (since, now) = (self.since().any?, self.time.now().clocks.shown);
        Some((floor(since.min(now)), floor(since.max(now))))
    }

    /// How it is, for the person.
    pub fn stats(&self) -> Stats {
        let mut problems = Vec::new();
        match self.is {
            // It may be the one before this that is about to end.
            Is::Waits { since, .. } if self.on() < since + PATIENCE => {}
            Is::Waits { .. } => problems.push(Problem::StatsBusy),
            Is::Bad(problem, _) => problems.push(problem),
            Is::Nothing | Is::Open(_) => {}
        }
        if self.changed {
            problems.push(Problem::StatsChanged);
        }
        let fails = self.fails.as_ref();
        // Another program may have had it only for a moment.
        let is_told = |f: &&Fails| f.why != Failure::Busy || self.on() >= f.since + PATIENCE;
        let waits = self.fails.is_some()
            || self.changed
            || matches!(self.is, Is::Waits { .. } | Is::Bad(..));
        let unsaved = self.since().any.filter(|_| waits).map(floor);
        if unsaved.is_some() && fails.filter(is_told).is_some() {
            problems.push(Problem::StatsNotSaved);
        }
        if self.watch.as_ref().is_some_and(|w| w.is_doubtful()) {
            problems.push(Problem::ClockDoubt);
        }
        if self.without.len() >= WITHOUT {
            problems.push(Problem::NoCopies);
        }
        Stats {
            problems,
            had: self.had,
            saved: self.has_saved,
            unsaved,
            why: fails.map(|f| f.why),
            choice: self.choice.clone(),
            kept: self.kept.clone(),
        }
    }

    /// What was counted today, if anybody wants to know and it can be known.
    pub fn of_today(&self) -> Option<Today> {
        let day = self.today().filter(|_| self.shows_today)?;
        let saved = match &self.is {
            Is::Waits { .. } | Is::Bad(..) => return None,
            Is::Nothing => None,
            Is::Open(set) => set.recent(day),
        };
        let mut today = Today::default();
        let (mut keyboard, mut mouse) = (Minutes::default(), Minutes::default());
        for of in saved.into_iter().chain(self.news.days.get(&day)) {
            today.counts.add(&of.whole());
            keyboard.add_all(of.of(Of::NoKeyboard));
            mouse.add_all(of.of(Of::NoMouse));
        }
        (today.no_keyboard, today.no_mouse) = (keyboard.many(), mouse.many());
        Some(today)
    }

    pub fn since(&self) -> Since {
        Since {
            totals: self.since,
            any: [self.since, self.since_keys].into_iter().flatten().min(),
        }
    }
}

fn floor(at: i64) -> i64 {
    at.div_euclid(MINUTE) * MINUTE
}

/// Whether the computer was on all the time between the two, and the clock went as it should.
fn went_on(last: Times, now: Times) -> bool {
    let on = now.clocks.on - last.clocks.on;
    let (awake, shown) = (now.awake - last.awake, now.clocks.shown - last.clocks.shown);
    shown >= 0 && (on - awake).abs() < 2 * SECOND && (on - shown).abs() < MINUTE
}

/// What is written of a save beside what was counted.
fn change(meta: &mut Meta, news: &News, shown: i64, with_keys: bool, without: &BTreeSet<Day>) {
    if with_keys {
        meta.keys_until = Some(minute(shown));
    }
    meta.without_copy.clone_from(without);
    if let Some(of) = &mut meta.converted {
        // Only where something was recorded, and the clock was believed.
        let days = news.days.iter().filter(|(_, d)| {
            !d.of(Of::Recorded).ranges().is_empty() && d.of(Of::Doubtful).ranges().is_empty()
        });
        for (day, _) in days {
            if of.days.len() < CONVERTED {
                of.days.insert(*day);
            }
        }
    }
}

enum Letter {
    Ask(Ask, Times),
    /// The same as [`Ask::Finish`], for somebody who waits for it.
    Last(Sender<Option<Span>>, Times),
}

/// The way to the thread. What is sent has the time with it.
#[derive(Clone)]
pub struct Books(Sender<Letter>, Arc<dyn Fn() -> Times + Send + Sync>);

impl Books {
    pub fn start<T: Time + Clone + Send + Sync + 'static>(
        folder: Folder,
        time: T,
        had: bool,
        tell: impl Fn(Say) + Send + 'static,
    ) -> Books {
        let (to, letters) = channel();
        let clock = time.clone();
        std::thread::spawn(move || work(Book::new(folder, time, had), &letters, tell));
        Books(to, Arc::new(move || clock.now()))
    }

    pub fn ask(&self, ask: Ask) {
        self.ask_of(ask, (self.1)());
    }

    /// The same of what was `at` that moment.
    pub fn ask_of(&self, ask: Ask, at: Times) {
        let _ = self.0.send(Letter::Ask(ask, at));
    }

    /// Saves all, and waits for that no longer than `limit`. What was not saved by then, as far as is known: None when nobody
    /// has said.
    pub fn finish(&self, limit: Duration) -> Option<Option<Span>> {
        let (to, done) = channel();
        self.0.send(Letter::Last(to, (self.1)())).ok()?;
        done.recv_timeout(limit).ok()
    }
}

fn work<T: Time>(mut book: Book<T>, letters: &Receiver<Letter>, tell: impl Fn(Say)) {
    let (mut told, mut told_of_today) = (None, None);
    loop {
        let now = (book.stats(), book.since());
        if told.as_ref() != Some(&now) {
            tell(Say::Stats(Box::new(now.0.clone()), now.1));
            told = Some(now);
        }
        let today = book.of_today();
        if told_of_today != today {
            tell(Say::Today(today.map(Box::new)));
            told_of_today = today;
        }
        let first = match book.due() {
            Some(due) => letters.recv_timeout(due),
            None => letters.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(letter) => Some(letter),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        for letter in first.into_iter().chain(letters.try_iter()) {
            match letter {
                Letter::Ask(ask, at) => {
                    if let Some(say) = book.hear(ask, at) {
                        tell(say);
                    }
                }
                Letter::Last(to, at) => drop(to.send(book.finish(at))),
            }
        }
        book.goes_on();
    }
}

#[cfg(test)]
mod tests;

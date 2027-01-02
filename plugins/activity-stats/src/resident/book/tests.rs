//! Hours and days in a moment: the clocks are given, and so is what the disk does not do.

use std::io::Error;
use std::sync::{Arc, Mutex};

use super::*;
use crate::disk::tests::Temp;
use crate::disk::Step;
use crate::stats::day::{Counts, Keys, Program, Totals};
use crate::stats::place::tests::as_earlier;
use crate::stats::place::{COPIES, LOCK, STATS};
use crate::stats::set;

const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// 2027-01-02 08:00.
const START: i64 = 1_798_876_800_000;
const TODAY: Day = Day(20_820);

impl Time for Arc<Mutex<Times>> {
    fn now(&self) -> Times {
        *self.lock().unwrap()
    }
    fn local(&self, at: i64) -> i64 {
        at
    }
}

type Fails = Arc<Mutex<Option<(Step, &'static str, i32)>>>;

struct Trial {
    temp: Temp,
    time: Arc<Mutex<Times>>,
    /// What does not work, in which folder's files, and why.
    fails: Fails,
    book: Option<Book<Arc<Mutex<Times>>>>,
}

fn is_of(name: &str, folder: &str) -> bool {
    place::files_of(folder).is_some_and(|is| is(name))
}

impl Trial {
    fn new() -> Trial {
        let clocks = Clocks {
            shown: START,
            on: HOUR,
        };
        let mut trial = Trial {
            temp: Temp::new(),
            time: Arc::new(Mutex::new(Times {
                clocks,
                awake: HOUR,
            })),
            fails: Arc::default(),
            book: None,
        };
        trial.starts(false);
        trial
    }

    /// One that records.
    fn recording() -> Trial {
        let mut trial = Trial::new();
        trial.hear(Ask::Records(true));
        trial
    }

    fn folder(&self) -> Folder {
        let fails = self.fails.clone();
        Folder::with_fault(self.temp.0.join("data"), move |step, name| {
            let fails = fails.lock().unwrap();
            let (of, folder, code) = (*fails)?;
            (of == step && is_of(name, folder)).then(|| Error::from_raw_os_error(code))
        })
    }

    /// Once more, whatever became of the one before.
    fn starts(&mut self, had: bool) {
        self.book = None;
        self.book = Some(Book::new(self.folder(), self.time.clone(), had));
    }

    fn book(&mut self) -> &mut Book<Arc<Mutex<Times>>> {
        self.book.as_mut().unwrap()
    }

    fn hear(&mut self, ask: Ask) -> Option<Say> {
        let now = self.time.now();
        let said = self.book().hear(ask, now);
        self.book().goes_on();
        said
    }

    fn fails(&self, with: Option<(Step, &'static str, i32)>) {
        *self.fails.lock().unwrap() = with;
    }

    /// Time passes, and what is due is done as the thread does it.
    fn passes(&mut self, time: i64) {
        let end = self.time.now().clocks.on + time;
        loop {
            let now = self.time.now().clocks.on;
            let due = self
                .book()
                .due()
                .map_or(end, |d| now + d.as_millis() as i64);
            // One that wants to go on at once, again and again, would leave the thread no rest.
            let next = due.max(now + 1).min(end);
            self.moves(next - now, next - now, next - now);
            self.book().goes_on();
            if next == end {
                return;
            }
        }
    }

    fn moves(&self, shown: i64, on: i64, awake: i64) {
        let mut time = self.time.lock().unwrap();
        time.clocks.shown += shown;
        time.clocks.on += on;
        time.awake += awake;
    }

    /// So many days, each with nothing recorded but a few minutes.
    fn days(&mut self, many: i64) {
        for _ in 0..many {
            self.hear(Ask::Records(false));
            let time = DAY - 2 * MINUTE;
            self.moves(time, time, time);
            self.hear(Ask::Records(true));
            self.passes(2 * MINUTE);
        }
    }

    fn stats(&mut self) -> Stats {
        self.book().stats()
    }

    fn problems(&mut self) -> Vec<Problem> {
        self.stats().problems
    }

    /// What is there, as whoever comes next finds it.
    fn there(&self) -> Option<set::Whole> {
        let folder = Folder::new(self.temp.0.join("data").join(STATS));
        set::look_in(&folder).unwrap().map(|(whole, _)| whole)
    }

    fn there_of(&self, count: Count) -> u128 {
        self.there().map_or(0, |w| w.sum.counts[count as usize])
    }

    fn keys_there(&self) -> u64 {
        let keys = self.there().map(|w| w.recent_keys).unwrap_or_default();
        keys.values().flat_map(|k| k.values()).sum()
    }

    fn path(&self, folder: &str) -> std::path::PathBuf {
        self.temp.0.join("data").join(folder)
    }

    fn files(&self, folder: &str) -> Vec<(String, Vec<u8>)> {
        let Ok(all) = std::fs::read_dir(self.path(folder)) else {
            return Vec::new();
        };
        let all = all.map(|e| e.unwrap());
        let mut all: Vec<_> = all
            .map(|e| {
                let bytes = std::fs::read(e.path()).unwrap();
                (e.file_name().into_string().unwrap(), bytes)
            })
            .collect();
        all.sort();
        all
    }

    /// One press of a key, now.
    fn presses(&mut self) {
        self.hear(Ask::News(Box::new(press(self.time.now().clocks.shown))));
    }

    /// Something is there, all of it saved, with a copy of it.
    fn filled() -> Trial {
        let mut trial = Trial::recording();
        (0..3).for_each(|_| trial.presses());
        trial.passes(MINUTE);
        assert_eq!(trial.there_of(Count::Keys), 3);
        assert_eq!(trial.files(COPIES).len(), 1);
        trial
    }

    fn damages(&self) {
        let (name, mut bytes) = self.files(STATS).pop().unwrap();
        let last = bytes.len() / 2;
        bytes[last] ^= 1;
        std::fs::write(self.path(STATS).join(name), bytes).unwrap();
    }
}

fn press(at: i64) -> News {
    let when = When::of(at, |at| at).unwrap();
    let mut totals = Totals::default();
    totals
        .hours
        .entry(when.hour())
        .or_default()
        .more(Count::Keys, 1);
    let mut news = News::default();
    news.days.insert(when.day, totals);
    news.keys.insert(when.day, Keys::from([(30, 1)]));
    news
}

/// AS-REQ-205, 206: what was counted is saved within a minute, and the single keys not sooner than after an hour. AS-REQ-211:
/// each is there once.
#[test]
fn it_is_saved_within_a_minute_and_the_keys_within_an_hour() {
    let mut trial = Trial::recording();
    let began = trial.time.now().clocks.on;
    let (mut pressed, mut keys) = (0, Vec::new());
    let mut waits = Vec::new();
    for _ in 0..130 * 12 {
        trial.presses();
        pressed += 1;
        let now = trial.time.now().clocks.on;
        waits.push((now, pressed));
        trial.passes(5 * SECOND);
        let now = trial.time.now().clocks.on;
        let there = trial.there_of(Count::Keys);
        waits.retain(|(_, n)| *n > there);
        assert!(waits.iter().all(|(at, _)| now - at <= 60 * SECOND));
        if keys.last().is_none_or(|(_, n)| *n != trial.keys_there()) {
            keys.push((now - began, trial.keys_there()));
        }
    }
    assert_eq!(keys.len(), 3, "{keys:?}");
    assert_eq!(keys[0].1, 0);
    assert!(keys[1].0 >= KEYS && keys[2].0 - keys[1].0 >= KEYS - 5 * SECOND);
    assert!(keys[1].0 < KEYS + MINUTE);
    // At the end all of it is.
    assert_eq!(trial.hear(Ask::Finish), Some(Say::Finished(None)));
    assert_eq!(trial.there_of(Count::Keys), pressed);
    assert_eq!(u128::from(trial.keys_there()), pressed);
}

/// Whoever did not agree, or has paused it, has nothing written at all (AS-SAFE-08).
#[test]
fn what_is_not_recorded_is_not_written() {
    let mut trial = Trial::new();
    trial.presses();
    trial.passes(3 * HOUR);
    assert_eq!(trial.hear(Ask::Finish), Some(Say::Finished(None)));
    assert!(!trial.path(STATS).exists() && !trial.path(COPIES).exists());
    assert_eq!(trial.stats(), Stats::default());

    let mut trial = Trial::filled();
    trial.hear(Ask::Records(false));
    trial.passes(2 * MINUTE);
    let before = trial.files(STATS);
    trial.presses();
    trial.passes(50 * MINUTE);
    assert_eq!(trial.files(STATS), before);
}

/// In which minutes it recorded is known, and none of them is made up: not of a pause, and not of the time it slept.
#[test]
fn the_minutes_in_which_it_recorded_are_kept() {
    let mut trial = Trial::recording();
    trial.passes(10 * MINUTE);
    trial.hear(Ask::Records(false));
    trial.passes(10 * MINUTE);
    trial.hear(Ask::Records(true));
    trial.passes(10 * MINUTE);
    // It sleeps.
    trial.moves(HOUR, HOUR, 0);
    trial.passes(5 * MINUTE);
    trial.hear(Ask::Finish);
    let there = trial.there().unwrap().recent;
    let recorded = there[&TODAY].of(Of::Recorded).ranges();
    assert_eq!(
        recorded,
        [(480, 491), (500, 511), (570, 576)],
        "{recorded:?}"
    );
    assert!(there[&TODAY].of(Of::Doubtful).ranges().is_empty());
}

/// What a broken-off program may lose is no more than what there is to be told of it (AS-REQ-205, AS-REQ-129).
#[test]
fn what_is_not_saved_is_known_all_the_time() {
    let mut trial = Trial::recording();
    for n in 0..300 {
        trial.presses();
        let since = trial.book().since().totals;
        let since = since.expect("it was just counted");
        let now = trial.time.now().clocks.shown;
        assert!(now - since <= 60 * SECOND);
        let missing = n + 1 - trial.there_of(Count::Keys);
        let seconds = (now - since) / SECOND;
        assert!(missing as i64 <= seconds / 7 + 1, "{missing} in {seconds}");
        trial.passes(7 * SECOND);
    }
    // All that is missing then are single keys, and that is known as well.
    trial.hear(Ask::Records(false));
    trial.passes(MINUTE);
    let since = trial.book().since();
    assert_eq!((since.totals, since.any), (None, Some(START)));
}

/// A disk that is slow holds it up, and what was asked meanwhile is heard only after that.
#[test]
fn what_is_heard_late_was_then() {
    let mut trial = Trial::filled();
    // Nothing waits.
    trial.hear(Ask::Finish);
    let passes = |trial: &Trial, time| trial.moves(time, time, time);
    let pauses = trial.time.now();
    passes(&trial, 20 * MINUTE);
    let goes_on = trial.time.now();
    passes(&trial, 3 * MINUTE);
    let counted = trial.time.now();
    passes(&trial, 7 * MINUTE);
    trial.book().hear(Ask::Records(false), pauses);
    trial.book().hear(Ask::Records(true), goes_on);
    let news = press(counted.clocks.shown);
    trial.book().hear(Ask::News(Box::new(news)), counted);
    let since = trial.book().since();
    assert_eq!(since.totals, Some(goes_on.clocks.shown));
    trial.hear(Ask::Finish);
    let recorded = trial.there().unwrap().recent[&TODAY].clone();
    let recorded = recorded.of(Of::Recorded).ranges();
    assert_eq!(recorded, [(480, 482), (501, 512)], "{recorded:?}");
}

/// What was counted before the person stopped it is recorded however late it comes, and nothing that was after that
/// (AS-SAFE-08).
#[test]
fn what_was_counted_before_it_stopped_is_kept() {
    let mut trial = Trial::recording();
    trial.passes(MINUTE);
    let keys = |trial: &mut Trial| {
        trial.hear(Ask::Finish);
        trial.there_of(Count::Keys)
    };
    let before = keys(&mut trial);
    let stopped = trial.time.now();
    trial.hear(Ask::Records(false));
    trial.passes(100);
    let later = trial.time.now();
    let news = || Ask::News(Box::new(press(stopped.clocks.shown)));
    trial.book().hear(news(), stopped);
    let one = keys(&mut trial);
    assert!(one > before);
    trial.book().hear(news(), later);
    assert_eq!(keys(&mut trial), one);
}

/// AS-REQ-211, 212, AS-EDGE-201, 202: nothing is lost as long as it runs, and it is tried again.
#[test]
fn what_cannot_be_saved_waits_and_is_told() {
    for (step, code, why) in [
        (Step::Write, 112, Failure::Full),
        (Step::Write, 39, Failure::Full),
        (Step::Write, 5, Failure::Denied),
    ] {
        let mut trial = Trial::filled();
        let before = trial.files(STATS);
        trial.fails(Some((step, STATS, code)));
        let from = trial.time.now().clocks.shown;
        trial.presses();
        trial.passes(50 * SECOND);
        let stats = trial.stats();
        assert_eq!(stats.problems, [Problem::StatsNotSaved]);
        assert_eq!(stats.why, Some(why));
        let unsaved = stats.unsaved.unwrap();
        assert!(unsaved <= from && from - unsaved < 2 * MINUTE);
        (0..20).for_each(|_| {
            trial.presses();
            trial.passes(20 * SECOND);
        });
        assert_eq!(trial.files(STATS), before, "all is as it was");
        // It is known what would be lost, and that it is not when it can be saved after all.
        let now = trial.time.now().clocks.shown;
        let lost = trial.hear(Ask::Finish);
        assert_eq!(lost, Some(Say::Finished(Some((unsaved, floor(now))))));
        trial.fails(None);
        trial.passes(RETRY + SECOND);
        assert_eq!(trial.problems(), []);
        assert_eq!(trial.there_of(Count::Keys), 24);
        assert_eq!(trial.hear(Ask::Finish), Some(Say::Finished(None)));
        assert_eq!(trial.keys_there(), 24);
    }
}

/// AS-EDGE-204.
#[test]
fn another_program_may_have_a_file_for_a_moment() {
    let mut trial = Trial::filled();
    trial.presses();
    trial.fails(Some((Step::Write, STATS, 32)));
    trial.passes(50 * SECOND);
    assert_eq!(trial.problems(), [], "it is only for a moment");
    trial.passes(MINUTE + RETRY);
    assert_eq!(trial.problems(), [Problem::StatsNotSaved]);
    assert_eq!(trial.stats().why, Some(Failure::Busy));
    trial.fails(None);

    // The one that has the index open lets nobody put another in its place.
    trial.passes(MINUTE);
    assert_eq!(trial.problems(), []);
    let index = std::fs::File::open(trial.path(STATS).join(set::INDEX)).unwrap();
    trial.presses();
    trial.passes(50 * SECOND);
    let fails = trial.stats().why;
    drop(index);
    trial.passes(MINUTE);
    assert_eq!(trial.there_of(Count::Keys), 5);
    assert!(matches!(fails, None | Some(Failure::Busy)), "{fails:?}");
}

/// The one before may be about to end, and what is counted until then is kept.
#[test]
fn it_waits_for_the_one_that_has_it() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Finish);
    let other = {
        trial.book = None;
        Place::new(trial.folder()).unwrap().unwrap()
    };
    trial.starts(true);
    trial.hear(Ask::Records(true));
    trial.presses();
    assert_eq!(trial.problems(), []);
    trial.passes(50 * SECOND);
    assert_eq!(trial.problems(), []);
    trial.passes(20 * SECOND);
    assert_eq!(trial.problems(), [Problem::StatsBusy]);
    let Some(Say::Finished(Some(_))) = trial.hear(Ask::Finish) else {
        panic!("it is lost if it ends now");
    };
    drop(other);
    trial.passes(MINUTE);
    assert_eq!(trial.problems(), []);
    assert_eq!(trial.there_of(Count::Keys), 4);
}

/// AS-REQ-218, 219, 220: nothing is written before the person has said what is to be used, and what was there stays as it is.
#[test]
fn what_is_damaged_is_used_no_more_and_the_person_chooses() {
    for copy in [true, false] {
        let mut trial = Trial::filled();
        // A later day, which the copy does not have.
        trial.passes(MINUTE);
        trial.presses();
        trial.hear(Ask::Finish);
        trial.damages();
        let before = trial.files(STATS);
        trial.starts(true);
        trial.hear(Ask::Records(true));
        trial.presses();
        trial.passes(10 * MINUTE);
        let stats = trial.stats();
        assert_eq!(stats.problems, [Problem::StatsDamaged]);
        assert_eq!(trial.files(STATS), before);
        let choice = stats.choice.unwrap();
        let [of] = choice.copies[..] else { panic!() };
        assert_eq!((of.days, of.keys, of.clicks, of.used), (1, 3, 0, 0));
        assert!((of.made - START).abs() <= MINUTE);
        // One that is not there is not taken.
        trial.hear(Ask::Choose(Some(77)));
        assert_eq!(trial.files(STATS), before);

        trial.fails(Some((Step::Write, STATS, 112)));
        trial.hear(Ask::Choose(copy.then_some(of.number)));
        let stats = trial.stats();
        assert_eq!(stats.problems, [Problem::StatsDamaged]);
        assert!(stats.choice.unwrap().failed);
        assert_eq!(trial.files(STATS), before, "all is as it was");

        trial.fails(None);
        trial.hear(Ask::Choose(copy.then_some(of.number)));
        let stats = trial.stats();
        assert_eq!((stats.problems, stats.choice), (vec![], None));
        assert_eq!(stats.kept.as_deref(), Some("kept-1"));
        assert_eq!(trial.files("kept-1"), before);
        trial.hear(Ask::ReadKept);
        assert_eq!(trial.stats().kept, None);
        trial.presses();
        trial.passes(MINUTE);
        let keys = if copy { 4 } else { 1 };
        assert_eq!(trial.there_of(Count::Keys), keys);
    }
}

/// AS-EDGE-208: that what was there is gone is not the first start. It goes on with it when it is there again.
#[test]
fn what_is_missing_is_no_first_start() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Finish);
    trial.book = None;
    let (from, to) = (trial.path(STATS), trial.temp.0.join("elsewhere"));
    std::fs::rename(&from, &to).unwrap();
    // With nothing but the copies left it is known as well.
    for had in [true, false] {
        trial.starts(had);
        trial.hear(Ask::Records(true));
        trial.presses();
        trial.passes(2 * MINUTE);
        assert_eq!(trial.problems(), [Problem::StatsMissing], "{had}");
        assert_eq!(trial.stats().choice.unwrap().copies.len(), 1);
        assert!(!from.exists());
    }
    std::fs::rename(&to, &from).unwrap();
    trial.passes(2 * REOPEN);
    assert_eq!(trial.problems(), []);
    assert_eq!(trial.there_of(Count::Keys), 3);

    // Without any copy there is only to begin anew (AS-EDGE-209).
    let mut trial = Trial::new();
    trial.starts(true);
    trial.hear(Ask::Records(true));
    assert_eq!(trial.problems(), [Problem::StatsMissing]);
    assert_eq!(trial.stats().choice, Some(Choice::default()));
    trial.hear(Ask::Choose(None));
    trial.presses();
    trial.passes(MINUTE);
    assert_eq!((trial.problems(), trial.stats().kept), (vec![], None));
    assert_eq!(trial.there_of(Count::Keys), 1);
}

/// AS-EDGE-206.
#[test]
fn what_a_later_version_wrote_is_left_alone() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Finish);
    trial.book = None;
    let index = trial.path(STATS).join(set::INDEX);
    let mut of = set::Index::read(&std::fs::read(&index).unwrap()).unwrap();
    of.version = VERSION + 1;
    std::fs::write(&index, of.bytes()).unwrap();
    let before = trial.files(STATS);
    trial.starts(true);
    trial.hear(Ask::Records(true));
    trial.presses();
    trial.passes(5 * MINUTE);
    trial.hear(Ask::Choose(None));
    trial.hear(Ask::Finish);
    let stats = trial.stats();
    assert_eq!(stats.problems, [Problem::StatsLater]);
    assert_eq!(stats.choice, None, "only a later version can help");
    assert_eq!(trial.files(STATS), before);
}

/// AS-EDGE-207: what somebody took away while it runs is not written anew, and what was counted since stays here.
#[test]
fn what_is_taken_away_while_it_runs_is_told() {
    for back in [true, false] {
        let mut trial = Trial::filled();
        let (from, to) = (trial.path(STATS), trial.temp.0.join("elsewhere"));
        std::fs::rename(&from, &to).unwrap();
        trial.passes(LOOK + SECOND);
        assert_eq!(trial.problems(), [Problem::StatsChanged]);
        (0..4).for_each(|_| {
            trial.presses();
            trial.passes(MINUTE);
        });
        assert!(!from.exists());
        let stats = trial.stats();
        assert_eq!(stats.problems, [Problem::StatsChanged]);
        assert!(stats.unsaved.is_some());
        let copy = stats.choice.unwrap().copies[0].number;
        if back {
            std::fs::rename(&to, &from).unwrap();
            trial.passes(LOOK + MINUTE);
        } else {
            trial.hear(Ask::Choose(Some(copy)));
            trial.passes(MINUTE);
        }
        assert_eq!(trial.problems(), [], "{back}");
        assert_eq!(trial.there_of(Count::Keys), 7, "{back}");
    }
}

/// One that cannot be used may become one that only a later version can, and nothing of that is moved away.
#[test]
fn what_was_offered_is_not_for_what_is_there_now() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Finish);
    trial.book = None;
    let index = trial.path(STATS).join(set::INDEX);
    let mut later = set::Index::read(&std::fs::read(&index).unwrap()).unwrap();
    later.version = VERSION + 1;
    trial.damages();
    trial.starts(true);
    trial.hear(Ask::Records(true));
    let copy = trial.stats().choice.unwrap().copies[0].number;
    std::fs::write(&index, later.bytes()).unwrap();
    trial.passes(2 * REOPEN);
    let before = trial.files(STATS);
    let stats = trial.stats();
    assert_eq!(stats.problems, [Problem::StatsLater]);
    assert_eq!(stats.choice, None);
    for choice in [Some(copy), None] {
        // Not even where the window still had the question.
        trial.hear(Ask::Choose(choice));
        assert_eq!(trial.files(STATS), before);
    }
    assert!(!trial.path("kept-1").exists());
}

/// Before the first save somebody may put back what was there once.
#[test]
fn what_is_put_back_before_the_first_save_is_gone_on_with() {
    for damaged in [false, true] {
        let mut old = Trial::filled();
        old.hear(Ask::Finish);
        if damaged {
            old.damages();
        }
        old.book = None;
        let mut trial = Trial::recording();
        trial.presses();
        trial.passes(20 * SECOND);
        std::fs::rename(old.path(STATS), trial.path(STATS)).unwrap();
        let before = trial.files(STATS);
        trial.passes(MINUTE);
        if !damaged {
            assert_eq!(trial.problems(), []);
            assert_eq!(trial.there_of(Count::Keys), 4);
            assert!(!trial.path("kept-1").exists());
            continue;
        }
        assert_eq!(trial.problems(), [Problem::StatsDamaged]);
        assert_eq!(trial.files(STATS), before);
        // What was counted before that is not lost without a word, and nothing is counted any more.
        trial.presses();
        trial.passes(5 * MINUTE);
        assert_eq!(trial.stats().unsaved, Some(START));
        let Some(Say::Finished(Some((from, _)))) = trial.hear(Ask::Finish) else {
            panic!("it is not saved");
        };
        assert_eq!(from, START);
        assert_eq!(trial.files(STATS), before);
        trial.hear(Ask::Choose(None));
        trial.passes(MINUTE);
        assert_eq!(trial.files("kept-1"), before);
        assert_eq!(trial.there_of(Count::Keys), 1);
        assert_eq!(trial.hear(Ask::Finish), Some(Say::Finished(None)));
        let recorded = trial.there().unwrap().recent[&TODAY].clone();
        let recorded = recorded.of(Of::Recorded).ranges();
        assert!(recorded.len() == 2, "not while nothing was: {recorded:?}");
    }
}

/// What was counted before it was known what there is has the numbers of no content, and gets those of the one it goes to.
#[test]
fn what_waited_gets_the_numbers_of_what_is_there() {
    let of = |id, path: &str, trial: &Trial| {
        let when = When::of(trial.time.now().clocks.shown, |at| at).unwrap();
        let mut counts = Counts::default();
        counts.more(Count::Keys, 1);
        let mut news = News::default();
        let day = news.days.entry(when.day).or_default();
        day.programs.insert(id, counts);
        let program = Program {
            name: path.into(),
            ..Program::default()
        };
        news.names.programs.insert(id, program);
        Ask::News(Box::new(news))
    };
    for damaged in [false, true] {
        let mut trial = Trial::filled();
        trial.hear(of(3, "a", &trial));
        trial.hear(Ask::Finish);
        let good = trial.files(STATS);
        if damaged {
            trial.damages();
        }
        let other = {
            trial.book = None;
            Place::new(trial.folder()).unwrap().unwrap()
        };
        trial.starts(true);
        trial.hear(Ask::Records(true));
        trial.hear(of(3, "b", &trial));
        trial.hear(of(5, "a", &trial));
        drop(other);
        trial.passes(MINUTE);
        if damaged {
            assert_eq!(trial.problems(), [Problem::StatsDamaged]);
            for (name, bytes) in good {
                std::fs::write(trial.path(STATS).join(name), bytes).unwrap();
            }
            trial.passes(2 * REOPEN);
        }
        assert_eq!(trial.problems(), []);
        let there = trial.there().unwrap();
        let counts = &there.recent[&TODAY].programs;
        let all: Vec<_> = there.names.programs.iter().collect();
        let all: Vec<_> = all
            .iter()
            .map(|(id, p)| {
                (
                    p.name.to_str().unwrap().to_owned(),
                    counts[id].get(Count::Keys),
                )
            })
            .collect();
        assert_eq!(all, [("a".to_owned(), 2), ("b".to_owned(), 1)]);
    }
}

/// What the person wanted to end and then did not leaves nothing that is done again and again.
#[test]
fn single_keys_that_failed_wait_for_their_time_again() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Records(false));
    trial.passes(MINUTE);
    trial.fails(Some((Step::Write, STATS, 112)));
    let Some(Say::Finished(Some(_))) = trial.hear(Ask::Finish) else {
        panic!("the single keys are not saved");
    };
    assert_eq!(trial.problems(), [Problem::StatsNotSaved]);
    for _ in 0..8 {
        let due = trial.book().due().unwrap();
        assert!(due > Duration::ZERO, "the thread has no rest");
        trial.passes(RETRY);
    }
    trial.fails(None);
    trial.hear(Ask::GoesOn);
    assert_eq!(trial.problems(), []);
    trial.passes(50 * MINUTE);
    assert_eq!(trial.keys_there(), 0, "it is not time for them");
    trial.passes(10 * MINUTE);
    assert_eq!(trial.keys_there(), 3);

    // What is due is still tried again.
    trial.hear(Ask::Records(true));
    trial.presses();
    trial.fails(Some((Step::Write, STATS, 112)));
    trial.hear(Ask::Finish);
    trial.hear(Ask::GoesOn);
    assert_eq!(trial.problems(), [Problem::StatsNotSaved]);
    trial.fails(None);
    trial.passes(MINUTE);
    assert_eq!((trial.problems(), trial.keys_there()), (vec![], 3));
}

/// The minute that was saved already is nothing new, whatever day the computer shows.
#[test]
fn a_minute_is_saved_once() {
    let mut trial = Trial::filled();
    for to in [0, -10 * DAY, 20 * DAY] {
        trial.moves(to, 0, 0);
        trial.passes(6 * SECOND);
        let mut times = BTreeSet::new();
        for _ in 0..10 * 60 {
            trial.passes(SECOND);
            times.insert(trial.there().unwrap().index.generation);
        }
        assert!((8..=12).contains(&times.len()), "{} times", times.len());
    }
}

/// AS-REQ-216, before anything was ever saved.
#[test]
fn a_clock_that_is_set_before_the_first_save_is_known() {
    for records in [true, false] {
        let mut trial = Trial::new();
        trial.hear(Ask::Records(records));
        trial.passes(10 * SECOND);
        trial.moves(365 * DAY, 0, 0);
        trial.hear(Ask::Records(true));
        trial.presses();
        trial.passes(MINUTE);
        assert_eq!(trial.problems(), [Problem::ClockDoubt], "{records}");
        let of = trial.there().unwrap().recent[&Day(TODAY.0 + 365)].clone();
        assert_eq!(of.of(Of::Doubtful), of.of(Of::Recorded));
    }
}

/// What is told of lost time has its beginning first.
#[test]
fn what_is_lost_is_from_then_to_then_when_the_clock_is_set_back() {
    let mut trial = Trial::filled();
    trial.fails(Some((Step::Write, STATS, 112)));
    trial.presses();
    trial.moves(-2 * DAY, 0, 0);
    let Some(Say::Finished(Some((from, to)))) = trial.hear(Ask::Finish) else {
        panic!("it is not saved");
    };
    assert!(from < to && to - from <= 2 * DAY, "{from} {to}");
}

/// AS-REQ-216: it is recorded on, and said of each minute that nobody knows when it was.
#[test]
fn a_clock_that_is_wrong_is_known_and_told() {
    let mut trial = Trial::filled();
    trial.passes(10 * MINUTE);
    let year = 365 * DAY;
    trial.moves(year, 0, 0);
    trial.passes(5 * MINUTE);
    assert_eq!(trial.problems(), [Problem::ClockDoubt]);
    trial.presses();
    trial.hear(Ask::Finish);
    // The next start still knows, and no copy is of a day that may not be one.
    trial.starts(true);
    trial.hear(Ask::Records(true));
    trial.passes(5 * MINUTE);
    assert_eq!(trial.problems(), [Problem::ClockDoubt]);
    assert_eq!(trial.files(COPIES).len(), 1);
    let later = Day(TODAY.0 + 365);
    let of = trial.there().unwrap().recent[&later].clone();
    assert_eq!(of.of(Of::Doubtful), of.of(Of::Recorded));
    // Set right again it is over.
    trial.moves(-year, 0, 0);
    trial.passes(2 * MINUTE);
    assert_eq!(trial.problems(), []);

    // Or the person says that it is.
    trial.moves(year, 0, 0);
    trial.passes(MINUTE);
    assert_eq!(trial.problems(), [Problem::ClockDoubt]);
    trial.hear(Ask::ClockIsRight);
    assert_eq!(trial.problems(), []);
    trial.passes(MINUTE);
    trial.starts(true);
    trial.hear(Ask::Records(true));
    trial.passes(2 * MINUTE);
    assert_eq!(trial.problems(), []);
    assert_eq!(trial.files(COPIES).len(), 2, "of this day there is one now");
}

/// AS-REQ-222, 223.
#[test]
fn there_is_a_copy_of_each_day_and_it_is_told_when_there_is_none() {
    let mut trial = Trial::filled();
    for day in 1..6 {
        trial.days(1);
        let there = trial.files(COPIES).len();
        assert_eq!(there, (day + 1).min(3), "after {day}");
    }
    trial.fails(Some((Step::Write, COPIES, 5)));
    let before = trial.files(COPIES);
    trial.days(1);
    assert_eq!(trial.problems(), []);
    // That it was so on the days before is known after a start as well.
    trial.hear(Ask::Finish);
    trial.starts(true);
    trial.hear(Ask::Records(true));
    trial.days(1);
    assert_eq!(trial.problems(), []);
    trial.days(1);
    trial.passes(MINUTE);
    assert_eq!(trial.problems(), [Problem::NoCopies]);
    assert_eq!(trial.files(COPIES), before, "none goes");
    // It is known without anything more that is counted, and by one that is only broken off.
    trial.hear(Ask::Records(false));
    trial.passes(MINUTE);
    trial.starts(true);
    assert_eq!(trial.problems(), [Problem::NoCopies]);
    trial.hear(Ask::Records(true));
    trial.fails(None);
    trial.passes(COPY + MINUTE);
    assert_eq!(trial.problems(), []);
    trial.hear(Ask::Records(false));
    trial.passes(MINUTE);
    trial.starts(true);
    assert_eq!(trial.problems(), []);
}

/// AS-REQ-221: the copy of what an earlier version wrote goes after 30 days on which something was recorded.
#[test]
fn the_earlier_version_is_kept_for_a_month() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Finish);
    trial.book = None;
    as_earlier(&Place::new(trial.folder()).unwrap().unwrap());
    let before = trial.files(STATS);
    trial.fails(Some((Step::Write, COPIES, 112)));
    trial.starts(true);
    assert_eq!(trial.problems(), [Problem::StatsNotConverted]);
    assert_eq!(trial.files(STATS), before);
    trial.fails(None);
    trial.hear(Ask::Records(true));
    trial.passes(2 * REOPEN);
    assert_eq!(trial.problems(), []);
    assert_eq!(trial.there_of(Count::Keys), 3);
    let copy = trial.there().unwrap().index.meta.converted.unwrap().copy;
    let is_there = |trial: &Trial| {
        let copies = trial.book.as_ref().unwrap().place.as_ref().unwrap();
        copies.copies().look(copy).is_ok()
    };
    trial.days(28);
    assert!(is_there(&trial));
    trial.days(2);
    assert!(!is_there(&trial));
    assert_eq!(trial.there().unwrap().index.meta.converted, None);
}

/// AS-REQ-315, 320: what was counted today is known at once, whether it is saved or not, and only to who wants to.
#[test]
fn what_was_counted_today_is_known() {
    let mut trial = Trial::recording();
    trial.hear(Ask::News(Box::new(press(START))));
    assert_eq!(trial.book().of_today(), None);
    trial.hear(Ask::Today(true));
    let keys = |trial: &mut Trial| trial.book().of_today().unwrap().counts.get(Count::Keys);
    assert_eq!(keys(&mut trial), 1);
    trial.passes(MINUTE);
    assert_eq!(trial.there_of(Count::Keys), 1);
    assert_eq!(keys(&mut trial), 1, "once, though it is saved");
    trial.hear(Ask::News(Box::new(press(START))));
    assert_eq!(keys(&mut trial), 2);
    // The same minute may be told of before and after it was saved.
    let mut missing = News::default();
    let day = missing.days.entry(TODAY).or_default();
    day.of_mut(Of::NoKeyboard).add(480, 482);
    trial.hear(Ask::News(Box::new(missing.clone())));
    trial.passes(MINUTE);
    trial.hear(Ask::News(Box::new(missing)));
    let today = trial.book().of_today().unwrap();
    assert_eq!((today.no_keyboard, today.no_mouse), (2, 0));
    // The next day begins with nothing, without anything being done.
    trial.moves(16 * HOUR, 16 * HOUR, 16 * HOUR);
    trial.book().goes_on();
    assert_eq!(trial.book().of_today(), Some(Today::default()));
    // What cannot be used has no numbers.
    trial.hear(Ask::Finish);
    trial.starts(true);
    trial.hear(Ask::Today(true));
    assert_eq!(trial.book().of_today(), Some(Today::default()));
    trial.fails(Some((Step::Read, STATS, 32)));
    trial.starts(true);
    trial.hear(Ask::Today(true));
    assert_eq!(trial.book().of_today(), None);
}

/// AS-REQ-204: as long as nothing happens hardly anything is written.
#[test]
fn the_thread_rests() {
    let mut trial = Trial::filled();
    trial.hear(Ask::Records(false));
    trial.passes(HOUR);
    let due = trial.book().due().unwrap();
    assert!(due >= Duration::from_secs(20), "{due:?}");
    let mut trial = Trial::new();
    assert_eq!(
        trial.book().due(),
        None,
        "with nothing there is nothing to do"
    );
}

#[test]
fn the_thread_says_how_it_is_and_ends_in_time() {
    let trial = Trial::new();
    let Trial {
        temp, time, book, ..
    } = trial;
    drop(book);
    let (to, said) = channel();
    let folder = Folder::new(temp.0.join("data"));
    let books = Books::start(folder, time, false, move |say| {
        let _ = to.send(say);
    });
    assert!(
        matches!(said.recv().unwrap(), Say::Stats(stats, since) if (&*stats, since) == (&Stats::default(), Since::default()))
    );
    books.ask(Ask::Records(true));
    books.ask(Ask::News(Box::new(press(START))));
    assert_eq!(books.finish(Duration::from_secs(30)), Some(None));
    let there = set::look_in(&Folder::new(temp.0.join("data").join(STATS)));
    let there = there.unwrap().unwrap().0;
    assert_eq!(there.sum.counts[Count::Keys as usize], 1);
    drop(books);
    while said.recv().is_ok() {}
    // It lets go of the folder only after it has said the last.
    let is_there = || temp.0.join("data").join(LOCK).exists();
    for _ in 0..1000 {
        if !is_there() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!is_there());
}

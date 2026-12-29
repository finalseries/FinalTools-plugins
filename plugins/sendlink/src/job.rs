//! One send on its way: which file is asked about next, which part goes next, how much is there, and when to try again after
//! something went wrong. Nothing here waits or talks to anybody: [`crate::hub`]'s threads take [`Task`]s and bring back what came
//! of them.
//!
//! The site is the one that knows what arrived. Whatever happens to a part, the file is asked about again, and only what is
//! missing is sent; that is also how an upload goes on after the connection, the program or the computer was gone.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::files::Item;
use crate::site::{No, Part, Parts, AT_ONCE};

/// What is kept on the disk until it is through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub id: String,
    pub link: String,
    pub title: String,
    pub days: u32,
    pub items: Vec<Item>,
    /// The files that are all there.
    pub done: Vec<bool>,
}

#[derive(Debug)]
enum Turn {
    Ask,
    Asking,
    Parts { left: VecDeque<Part>, out: usize },
    Done,
}

#[derive(Clone, Debug)]
pub enum Task {
    /// Where the missing parts of this file go.
    Ask(usize),
    Put(usize, Part),
}

#[derive(Debug)]
pub enum Next {
    Do(Task),
    /// The others are at the last of it.
    Wait,
}

/// Why it does not go on just now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// No connection.
    Net,
    /// The site or the place behind it does not do it now.
    Site,
    /// Too fast: nothing to say.
    Slow,
    /// Until midnight UTC.
    Today,
    /// FinalTools gives no pass: the person signed out, or took their leave back.
    Pass,
    /// This file is not there, or cannot be read.
    File(String),
    /// Another program has this one open for writing.
    InUse(String),
}

#[derive(Debug)]
struct Hold {
    why: Why,
    /// Tried again then. `None`: only when the person or FinalTools says so.
    until: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum After {
    GoesOn,
    /// The link works.
    Ready,
    /// The site has it no more.
    Gone,
    /// This file is not what it was: what is there and what is missing are not of one file.
    Changed(String),
}

#[derive(Debug)]
pub struct Job {
    pub kept: Kept,
    /// Tells its threads from those of the one before.
    pub serial: u64,
    turns: Vec<Turn>,
    there: Vec<u64>,
    /// Bytes of parts that are on their way.
    live: u64,
    hold: Option<Hold>,
    fails: usize,
    samples: VecDeque<(Instant, u64)>,
}

/// The site's parts are 8 MB, and each is held in memory while it goes.
const LARGEST: u64 = 64 << 20;
/// How long until it is tried again, longer each time.
const AGAIN: [u64; 6] = [2, 5, 10, 20, 30, 60];
const WINDOW: Duration = Duration::from_secs(10);

impl Job {
    pub fn new(kept: Kept, serial: u64) -> Job {
        let done = |i: usize| kept.done.get(i).copied().unwrap_or(false);
        let turn = |i| if done(i) { Turn::Done } else { Turn::Ask };
        let there = |(i, item): (usize, &Item)| if done(i) { item.bytes } else { 0 };
        let mut job = Job {
            turns: (0..kept.items.len()).map(turn).collect(),
            there: kept.items.iter().enumerate().map(there).collect(),
            kept,
            serial,
            live: 0,
            hold: None,
            fails: 0,
            samples: VecDeque::new(),
        };
        job.ask_all_if_done();
        job
    }

    /// Nothing is left to do here, and the site did not say that it is ready: all files are asked about again.
    fn ask_all_if_done(&mut self) -> bool {
        let all = self.turns.iter().all(|t| matches!(t, Turn::Done));
        if all {
            self.turns.iter_mut().for_each(|t| *t = Turn::Ask);
        }
        all
    }

    pub fn total(&self) -> u64 {
        self.kept.items.iter().map(|i| i.bytes).sum()
    }

    pub fn sent(&self) -> u64 {
        (self.there.iter().sum::<u64>() + self.live).min(self.total())
    }

    /// 0 to 1.
    pub fn part(&self) -> f32 {
        match self.total() {
            0 => 0.0,
            total => (self.sent() as f64 / total as f64) as f32,
        }
    }

    pub fn why(&self) -> Option<&Why> {
        self.hold
            .as_ref()
            .map(|h| &h.why)
            .filter(|w| **w != Why::Slow)
    }

    /// How long nothing is to be done, if so.
    pub fn waits(&self, now: Instant) -> Option<Duration> {
        match self.hold.as_ref()?.until {
            None => Some(Duration::from_secs(60)),
            Some(until) => (until > now).then(|| until - now),
        }
    }

    pub fn next(&mut self) -> Next {
        for (n, turn) in self.turns.iter_mut().enumerate() {
            if let Turn::Parts { left, out } = turn {
                if let Some(part) = left.pop_front() {
                    *out += 1;
                    return Next::Do(Task::Put(n, part));
                }
            }
        }
        match self.turns.iter().position(|t| matches!(t, Turn::Ask)) {
            Some(n) => {
                self.turns[n] = Turn::Asking;
                Next::Do(Task::Ask(n))
            }
            None => Next::Wait,
        }
    }

    /// Bytes of a part went.
    pub fn went(&mut self, bytes: u64) {
        self.live += bytes;
    }

    /// The site answered about file `n`.
    pub fn told(&mut self, n: usize, parts: Result<Parts, No>, now: Instant) -> After {
        let parts = match parts {
            Ok(parts) => parts,
            Err(no) => {
                self.turns[n] = Turn::Ask;
                return self.fail(no, n, now);
            }
        };
        if parts.ready {
            return After::Ready;
        }
        let bytes = self.kept.items[n].bytes;
        if parts.done {
            self.turns[n] = Turn::Done;
            self.there[n] = bytes;
            self.kept.done[n] = true;
            self.well(now);
            if self.ask_all_if_done() {
                self.pause(Why::Site, now);
            }
            return After::GoesOn;
        }
        let fits = |p: &Part| {
            (1..=LARGEST).contains(&p.bytes)
                && p.from.checked_add(p.bytes).is_some_and(|e| e <= bytes)
        };
        if parts.parts.is_empty() || !parts.parts.iter().all(fits) {
            self.turns[n] = Turn::Ask;
            return self.fail(No::Broken, n, now);
        }
        // They are named in order, so with a full number of them nothing after the last is there yet.
        let missing: u64 = parts.parts.iter().map(|p| p.bytes).sum();
        let last = parts.parts.iter().map(|p| p.from + p.bytes).max();
        let after = last
            .filter(|_| parts.parts.len() >= AT_ONCE)
            .map_or(0, |end| bytes - end);
        self.there[n] = bytes.saturating_sub(missing + after);
        self.turns[n] = Turn::Parts {
            left: parts.parts.into(),
            out: 0,
        };
        self.well(now);
        After::GoesOn
    }

    /// A part of file `n` is through, or not. `went` of it had been told.
    pub fn put(
        &mut self,
        n: usize,
        part: &Part,
        went: u64,
        done: Result<(), No>,
        now: Instant,
    ) -> After {
        self.live = self.live.saturating_sub(went);
        if let Turn::Parts { left, out } = &mut self.turns[n] {
            *out -= 1;
            if done.is_err() {
                left.clear();
            }
            if left.is_empty() && *out == 0 {
                self.turns[n] = Turn::Ask;
            }
        }
        match done {
            Ok(()) => {
                self.there[n] += part.bytes;
                self.well(now);
                After::GoesOn
            }
            Err(no) => self.fail(no, n, now),
        }
    }

    fn well(&mut self, now: Instant) {
        // What the others found out meanwhile stands as long as it is waited for: a file that cannot be read, a day that is
        // used up.
        let lasts = |h: &Hold| {
            !matches!(h.why, Why::Net | Why::Site | Why::Slow) && h.until.is_none_or(|u| u > now)
        };
        if !self.hold.as_ref().is_some_and(lasts) {
            self.hold = None;
            self.fails = 0;
        }
    }

    fn fail(&mut self, no: No, n: usize, now: Instant) -> After {
        let why = match no {
            // Too many tries is too many for good.
            No::Gone | No::TooMany => return After::Gone,
            // The one who asked sees to another.
            No::Pass | No::Stopped => return After::GoesOn,
            No::Unreachable => Why::Net,
            No::Slow => Why::Slow,
            No::Today => Why::Today,
            No::Changed => return After::Changed(self.kept.items[n].name.clone()),
            No::File => Why::File(self.kept.items[n].name.clone()),
            No::InUse => Why::InUse(self.kept.items[n].name.clone()),
            No::Busy | No::Full | No::TooBig | No::Broken => Why::Site,
        };
        self.pause(why, now);
        After::GoesOn
    }

    pub fn pause(&mut self, why: Why, now: Instant) {
        let waits = |h: &Hold| h.until.is_none_or(|u| u > now);
        let first = matches!(why, Why::File(_) | Why::Pass);
        if self.hold.as_ref().is_some_and(waits) && !first {
            // Of the parts that went at the same time only the first counts, but for what only the person can change.
            return;
        }
        let secs = match why {
            Why::Pass | Why::File(_) => None,
            Why::Slow => Some(5),
            Why::InUse(_) => Some(10),
            Why::Today => Some(to_midnight(unix_now())),
            Why::Net | Why::Site => Some(AGAIN[self.fails.min(AGAIN.len() - 1)]),
        };
        self.fails += 1;
        let until = secs.map(|s| now + Duration::from_secs(s));
        self.hold = Some(Hold { why, until });
        self.samples.clear();
    }

    /// It is to go on now, whatever it waited for.
    pub fn go_on(&mut self) {
        self.hold = None;
    }

    /// There is a pass again.
    pub fn has_pass(&mut self) {
        if self.why() == Some(&Why::Pass) {
            self.go_on();
        }
    }

    /// Notes how far it is, for [`Job::eta`].
    pub fn sample(&mut self, now: Instant) {
        self.samples.push_back((now, self.sent()));
        while self
            .samples
            .front()
            .is_some_and(|(at, _)| now - *at > WINDOW)
        {
            self.samples.pop_front();
        }
    }

    /// Seconds that are left at the speed of the last ones.
    pub fn eta(&self) -> Option<u64> {
        let ((from, had), (to, has)) = (self.samples.front()?, self.samples.back()?);
        let took = (*to - *from).as_secs_f64();
        let speed = has.saturating_sub(*had) as f64 / took;
        let left = (self.total() - self.sent()) as f64;
        (took >= 2.0 && speed >= 1.0).then(|| (left / speed).ceil() as u64)
    }
}

pub fn unix_now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

/// Seconds, and a few more.
fn to_midnight(now: i64) -> u64 {
    (86_400 - now.rem_euclid(86_400)) as u64 + 30
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: u64 = 8 << 20;

    fn job(files: &[u64]) -> Job {
        let item = |(i, bytes): (usize, &u64)| Item {
            path: format!("{i}").into(),
            name: format!("{i}"),
            bytes: *bytes,
            changed: 1,
        };
        let kept = Kept {
            id: "x".into(),
            link: "https://x/s/x".into(),
            title: "x".into(),
            days: 3,
            items: files.iter().enumerate().map(item).collect(),
            done: vec![false; files.len()],
        };
        Job::new(kept, 1)
    }

    fn parts(from: u64, count: u64, bytes: u64) -> Parts {
        let part = |i| Part {
            from: from + i * PART,
            bytes: PART.min(bytes - from - i * PART),
            url: "https://x/".into(),
        };
        Parts {
            done: false,
            ready: false,
            parts: (0..count).map(part).collect(),
        }
    }

    fn done(ready: bool) -> Parts {
        Parts {
            done: true,
            ready,
            parts: vec![],
        }
    }

    fn task(job: &mut Job, now: Instant) -> Task {
        match (job.waits(now), job.next()) {
            (None, Next::Do(task)) => task,
            other => panic!("{other:?}"),
        }
    }

    fn waits(job: &mut Job, now: Instant) -> u64 {
        match job.waits(now).map(|d| d.as_secs()) {
            Some(secs) => secs,
            None => match job.next() {
                Next::Wait => 0,
                Next::Do(task) => panic!("{task:?}"),
            },
        }
    }

    #[test]
    fn a_file_is_asked_about_sent_and_asked_about_again() {
        let now = Instant::now();
        let mut j = job(&[PART + 5, 0]);
        assert!(matches!(task(&mut j, now), Task::Ask(0)));
        // Another thread has the next file meanwhile.
        assert!(matches!(task(&mut j, now), Task::Ask(1)));
        assert_eq!(j.told(1, Ok(done(false)), now), After::GoesOn);
        assert_eq!(j.told(0, Ok(parts(0, 2, PART + 5)), now), After::GoesOn);
        let (Task::Put(0, a), Task::Put(0, b)) = (task(&mut j, now), task(&mut j, now)) else {
            panic!()
        };
        assert_eq!((a.bytes, b.bytes, waits(&mut j, now)), (PART, 5, 0));
        j.went(5);
        assert_eq!(j.sent(), 5);
        j.put(0, &b, 5, Ok(()), now);
        assert_eq!(
            (j.sent(), waits(&mut j, now)),
            (5, 0),
            "the other is still out"
        );
        j.went(PART);
        j.put(0, &a, PART, Ok(()), now);
        assert_eq!((j.sent(), j.part()), (PART + 5, 1.0));
        assert!(matches!(task(&mut j, now), Task::Ask(0)));
        assert_eq!(j.told(0, Ok(done(true)), now), After::Ready);
    }

    #[test]
    fn after_a_break_only_what_is_missing_counts_as_missing() {
        let now = Instant::now();
        let bytes = 100 * PART + 7;
        let mut j = job(&[bytes]);
        task(&mut j, now);
        j.told(0, Ok(parts(40 * PART, 32, bytes)), now);
        assert_eq!(
            j.sent(),
            40 * PART,
            "32 are named, and the 29 after them are not there either"
        );
        let mut j = job(&[bytes]);
        task(&mut j, now);
        j.told(0, Ok(parts(98 * PART, 3, bytes)), now);
        assert_eq!(j.sent(), 98 * PART);
    }

    #[test]
    fn a_lost_connection_waits_longer_each_time_and_is_over_with_the_first_answer() {
        let mut now = Instant::now();
        let mut j = job(&[3 * PART]);
        task(&mut j, now);
        j.told(0, Ok(parts(0, 3, 3 * PART)), now);
        let put = |j: &mut Job, now| match task(j, now) {
            Task::Put(0, p) => p,
            other => panic!("{other:?}"),
        };
        let (a, b) = (put(&mut j, now), put(&mut j, now));
        j.went(10);
        j.put(0, &a, 10, Err(No::Unreachable), now);
        assert_eq!((j.why(), j.sent()), (Some(&Why::Net), 0));
        assert_eq!(waits(&mut j, now), 2);
        // The one beside it, of the same moment, does not make it longer.
        j.put(0, &b, 0, Err(No::Unreachable), now);
        for more in [2, 5, 10, 20, 30, 60, 60] {
            assert_eq!(waits(&mut j, now), more);
            now += Duration::from_secs(more);
            assert!(
                matches!(task(&mut j, now), Task::Ask(0)),
                "asked again, nothing sent blindly"
            );
            assert_eq!(j.why(), Some(&Why::Net), "said until it is over");
            j.told(0, Err(No::Unreachable), now);
        }
        j.go_on();
        assert!(matches!(task(&mut j, now), Task::Ask(0)));
        j.told(0, Ok(parts(0, 3, 3 * PART)), now);
        assert_eq!((j.why(), j.fails), (None, 0));
    }

    #[test]
    fn what_only_the_person_can_change_is_waited_for() {
        let now = Instant::now();
        let mut j = job(&[2 * PART]);
        task(&mut j, now);
        j.told(0, Ok(parts(0, 2, 2 * PART)), now);
        let (Task::Put(_, a), Task::Put(_, b)) = (task(&mut j, now), task(&mut j, now)) else {
            panic!()
        };
        j.put(0, &a, 0, Err(No::File), now);
        j.put(0, &b, 0, Ok(()), now);
        assert_eq!(
            j.why(),
            Some(&Why::File("0".into())),
            "the part beside it changes nothing"
        );
        assert_eq!(waits(&mut j, now + Duration::from_secs(9_999)), 60);
        j.has_pass();
        assert!(j.why().is_some());
        j.go_on();
        j.pause(Why::Today, now);
        let next = now + Duration::from_secs(90_000);
        assert!(j.waits(next).is_none());
        j.well(next);
        assert_eq!(j.why(), None, "the day is over, and so is what was said");
        j.pause(Why::Site, now);
        j.pause(Why::Pass, now);
        j.pause(Why::Net, now);
        assert_eq!(waits(&mut j, now + Duration::from_secs(9_999)), 60);
        j.has_pass();
        assert!(matches!(task(&mut j, now), Task::Ask(0)));
        assert_eq!(j.told(0, Err(No::Gone), now), After::Gone);
    }

    #[test]
    fn an_answer_that_leads_nowhere_is_not_asked_for_at_once() {
        let now = Instant::now();
        let mut j = job(&[5]);
        for odd in [parts(0, 0, 5), parts(0, 1, 9)] {
            task(&mut j, now);
            j.told(0, Ok(odd), now);
            assert_eq!(j.why(), Some(&Why::Site));
            j.go_on();
        }
        // All is there, and it is not ready.
        task(&mut j, now);
        j.told(0, Ok(done(false)), now);
        assert!(waits(&mut j, now) >= 2);
    }

    #[test]
    fn what_was_through_is_not_asked_about_after_a_restart() {
        let now = Instant::now();
        let mut j = job(&[5, 6]);
        task(&mut j, now);
        j.told(0, Ok(done(false)), now);
        let mut again = Job::new(j.kept.clone(), 2);
        assert_eq!(again.sent(), 5);
        assert!(matches!(task(&mut again, now), Task::Ask(1)));
    }

    #[test]
    fn the_time_left_is_that_of_the_last_seconds() {
        let start = Instant::now();
        let mut j = job(&[1_000]);
        task(&mut j, start);
        for s in 0..=4 {
            j.sample(start + Duration::from_secs(s));
            j.went(100);
        }
        assert_eq!(j.eta(), Some(5), "400 in 4 seconds, 500 left");
        assert_eq!(to_midnight(86_400 * 5 + 86_390), 40);
    }
}

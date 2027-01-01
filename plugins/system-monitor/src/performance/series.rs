//! What was read of one item in the last ten minutes, and what that says about each moment: a reading stands for the time
//! since the one before it, and where there is none there is a gap with its reason (SM-REQ-619 to 621, 626, 627). Nothing of
//! it is ever written anywhere (SM-REQ-630).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::source::{Lack, Read};

/// How much is kept, which is also the longest that is shown.
pub const KEPT: Duration = Duration::from_secs(600);
/// What Windows says of the time asleep moves by a few 100 ns with nothing having happened.
const SLEPT: u64 = 10_000;

/// Why there is no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    Reading,
    Lack(Lack),
    /// It was unplugged, or is not connected.
    Gone,
    /// Of the sum: there is no hardware that is connected.
    NoHardware,
    Slept,
    /// More time lies between two readings than one can stand for (SM-EDGE-303).
    Apart,
}

pub type Point = Result<f64, Why>;

#[derive(Clone)]
struct Reading {
    at: Instant,
    slept: u64,
    /// What lies between it and the one before, if they do not belong together.
    broken: Option<Why>,
    /// It is no reading: up to then it was not there, because of this.
    is_back: Option<Why>,
    /// Of each line.
    points: Box<[Point]>,
    /// So many parts are not in the sums.
    missing: u32,
}

#[derive(Clone)]
pub struct Series {
    /// It was looked for since then. Before that there is no gap: there was nobody to see one.
    since: Instant,
    all: VecDeque<Reading>,
}

/// A stretch of time, and the reading that stands for it or why there is none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: Instant,
    /// Of one with a value this is when it was read.
    pub to: Instant,
    pub what: Result<Value, Why>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    pub value: f64,
    pub missing: u32,
}

/// Whether nothing of that time is shown when that begins at `start`.
fn is_out(from: Instant, to: Instant, start: Instant) -> bool {
    to < start || (to == start && from < to)
}

/// What there is at that moment: what was read at it, or what goes on over it.
pub fn find(stretches: &[Stretch], of: Instant) -> Option<&Stretch> {
    let read = stretches
        .iter()
        .rev()
        .find(|s| s.to == of && s.what.is_ok());
    let over = |s: &&Stretch| s.from <= of && of <= s.to;
    read.or_else(|| stretches.iter().find(over))
}

/// What two lines of one item are together, such as both directions of a network. Where there is nothing of one of them there
/// is no sum: what is left would be taken for all of it (SM-EDGE-308). Both are in the order of time.
pub fn together(a: Vec<Stretch>, b: &[Stretch]) -> Vec<Stretch> {
    let mut rest = b;
    let with = |mut one: Stretch| {
        // One gap of the other may go on over several of these, and end at the moment something was read again.
        let is_same = |o: &Stretch| (o.from, o.to) == (one.from, one.to);
        while rest.len() > 1 && (rest[0].to < one.to || is_same(&rest[1])) {
            rest = &rest[1..];
        }
        let other = rest
            .first()
            .filter(|o| o.from <= one.from && one.to <= o.to);
        one.what = match (one.what, other.map(|o| o.what)) {
            (Ok(value), Some(Ok(more))) => Ok(Value {
                value: value.value + more.value,
                missing: value.missing.max(more.missing),
            }),
            (Ok(_), Some(Err(why))) => Err(why),
            (Ok(_), None) => Err(Why::Reading),
            (why, _) => why,
        };
        one
    };
    a.into_iter().map(with).collect()
}

/// What one line says in words (SM-REQ-626).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// The least and the most.
    pub range: Option<(f64, f64)>,
    pub gaps: Duration,
    /// Since when there is anything, if that is not as long as what is shown.
    pub recorded: Option<Duration>,
    /// A sum somewhere in it is without some of its parts.
    pub is_partial: bool,
}

impl Series {
    pub fn new(since: Instant) -> Series {
        Series {
            since,
            all: VecDeque::new(),
        }
    }

    /// When the last one was made.
    pub fn last(&self) -> Option<Instant> {
        self.all.back().map(|r| r.at)
    }

    pub fn push(&mut self, read: Read, mut points: Vec<Point>, missing: u32) {
        if self.all.is_empty() {
            // It was asked in the background, and answered before anybody here knew of it.
            self.since = self.since.min(read.at);
        }
        // The same if it was back before that was noticed: it was away up to this reading, and not up to a moment after it.
        let is_after = |r: &&Reading| r.is_back.is_some() && read.at <= r.at;
        let back = self.all.back().filter(is_after).and_then(|r| r.is_back);
        if back.is_some() {
            self.all.pop_back();
        }
        let broken = self.all.back().and_then(|before| {
            if back.is_some() {
                back
            } else if read.slept.saturating_sub(before.slept) > SLEPT {
                Some(Why::Slept)
            } else if read.at.saturating_duration_since(before.at) > read.gap {
                Some(Why::Apart)
            } else {
                None
            }
        });
        if let Some(broken) = broken {
            // It begins again because of that.
            let again = points.iter_mut().filter(|p| **p == Err(Why::Reading));
            again.for_each(|p| *p = Err(broken));
        }
        self.all.push_back(Reading {
            at: self.last().map_or(read.at, |last| last.max(read.at)),
            slept: read.slept,
            broken,
            is_back: None,
            points: points.into(),
            missing,
        });
        let at = read.at;
        while (self.all.front()).is_some_and(|r| at.saturating_duration_since(r.at) > KEPT) {
            // What it stood for is before all that is kept.
            let gone = self.all.pop_front();
            self.since = gone.map_or(self.since, |r| r.at);
        }
    }

    /// Nothing older than ten minutes is kept, also when nothing new comes (SM-REQ-630).
    pub fn forget(&mut self, now: Instant) {
        let is_old = |r: &Reading| now.saturating_duration_since(r.at) > KEPT;
        while self.all.len() > 1 && self.all.front().is_some_and(is_old) {
            let gone = self.all.pop_front();
            self.since = gone.map_or(self.since, |r| r.at);
        }
        // When the last one was is still needed, for what comes after it, but not what it said.
        if let Some(last) = self.all.front_mut().filter(|r| is_old(r)) {
            last.points.fill(Err(Why::Reading));
            last.missing = 0;
        }
    }

    /// Where the last `range` before `at` begins. Windows' own count of time begins with the start of the computer, and nothing
    /// was read before that.
    fn start(&self, range: Duration, at: Instant) -> Instant {
        at.checked_sub(range).unwrap_or(self.since)
    }

    /// It was not there up to `at`, and there are to be values of it again.
    pub fn was_gone(&mut self, at: Instant, why: Why) {
        if let Some(last) = self.all.back() {
            let points = vec![Err(why); last.points.len()];
            let read = Read {
                at,
                slept: last.slept,
                gap: KEPT,
            };
            self.push(read, points, 0);
            if let Some(last) = self.all.back_mut() {
                last.is_back = Some(why);
            }
        }
    }

    /// The time of the last `range` before `at`, of one line. `now` is what there is of it at `at`: if that is nothing, there is a gap up
    /// to then.
    pub fn stretches(
        &self,
        line: usize,
        range: Duration,
        at: Instant,
        now: Option<Why>,
    ) -> Vec<Stretch> {
        let start = self.start(range, at);
        let mut out: Vec<Stretch> = Vec::new();
        let mut add = |from: Instant, to: Instant, what: Result<Value, Why>| {
            if is_out(from, to, start) {
                return;
            }
            let from = from.max(start);
            match out.last_mut() {
                Some(last) if what.is_err() && last.what == what && last.to == from => last.to = to,
                _ => out.push(Stretch { from, to, what }),
            }
        };
        let mut before = self.since;
        for reading in self.all.iter().take_while(|r| r.at <= at) {
            let to = reading.at;
            let point = reading.points.get(line).copied();
            match point.unwrap_or(Err(Why::Reading)) {
                Err(why) => add(before, to, Err(why)),
                Ok(value) => {
                    let value = Value {
                        value,
                        missing: reading.missing,
                    };
                    // What is broken is not known up to the very moment it was read again.
                    let from = match reading.broken {
                        Some(why) => {
                            add(before, to, Err(why));
                            to
                        }
                        None => before,
                    };
                    add(from, to, Ok(value));
                }
            }
            before = to;
        }
        if let Some(why) = now {
            if before < at {
                add(before, at, Err(why));
            }
        }
        out
    }

    /// When each reading of that time was, a moment in each gap between two of them, and `at` if there is a gap up to then.
    pub fn steps(&self, range: Duration, at: Instant, is_gap: bool) -> Vec<Instant> {
        let start = self.start(range, at);
        let mut steps = Vec::new();
        let mut before = self.since;
        for reading in self.all.iter().take_while(|r| r.at <= at) {
            let from = std::mem::replace(&mut before, reading.at);
            // A value after what is broken stands for no time before it, and is there also at the very left.
            let is_value = reading.points.iter().any(Result::is_ok);
            let stands_from = match reading.broken.is_some() && is_value {
                true => reading.at,
                false => from,
            };
            if is_out(stands_from, reading.at, start) {
                continue;
            }
            let from = from.max(start);
            if reading.broken.is_some() && reading.at > from {
                steps.push(from + (reading.at - from) / 2);
            }
            steps.push(reading.at);
        }
        if is_gap && before < at {
            steps.push(at);
        }
        steps
    }

    /// Of the same time.
    pub fn summary(&self, stretches: &[Stretch], range: Duration, at: Instant) -> Summary {
        let recorded = at.saturating_duration_since(self.since);
        let mut summary = Summary {
            range: None,
            gaps: Duration::ZERO,
            recorded: (recorded < range).then_some(recorded),
            is_partial: false,
        };
        for stretch in stretches {
            match stretch.what {
                Ok(Value { value, missing }) => {
                    let (low, high) = summary.range.unwrap_or((value, value));
                    summary.range = Some((low.min(value), high.max(value)));
                    summary.is_partial |= missing > 0;
                }
                Err(_) => summary.gaps += stretch.to - stretch.from,
            }
        }
        summary
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const SECOND: Duration = Duration::from_secs(1);
    const NONE: Point = Err(Why::Lack(Lack::Unknown));

    pub fn read(at: Instant) -> Read {
        Read {
            at,
            slept: 0,
            gap: SECOND * 6,
        }
    }

    /// Readings of one line at these seconds.
    fn series(of: &[(u32, Point)]) -> (Series, Instant) {
        let began = Instant::now();
        let mut series = Series::new(began);
        for (at, point) in of {
            series.push(read(began + SECOND * *at), vec![*point], 0);
        }
        (series, began)
    }

    /// In seconds.
    fn told(
        series: &Series,
        began: Instant,
        from: u32,
        to: u32,
        now: Option<Why>,
    ) -> Vec<(u32, u32, Point)> {
        let at = |n: u32| began + SECOND * n;
        let all = series
            .stretches(0, SECOND * (to - from), at(to), now)
            .into_iter();
        let seconds = |at: Instant| at.duration_since(began).as_secs() as u32;
        all.map(|s| (seconds(s.from), seconds(s.to), s.what.map(|v| v.value)))
            .collect()
    }

    #[test]
    fn a_reading_stands_for_the_time_since_the_one_before() {
        let (series, began) = series(&[(0, Ok(1.)), (1, Ok(2.)), (4, Ok(0.)), (5, Ok(3.))]);
        let all = [
            (0, 0, Ok(1.)),
            (0, 1, Ok(2.)),
            (1, 4, Ok(0.)),
            (4, 5, Ok(3.)),
        ];
        // The questions that were missed in between are no gap.
        assert_eq!(told(&series, began, 0, 7, None), all);
        assert_eq!(told(&series, began, 2, 7, None), [(2, 4, Ok(0.)), all[3]]);
        assert_eq!(
            told(&series, began, 0, 4, None),
            all[..3],
            "what came later is not shown yet"
        );
    }

    #[test]
    fn a_gap_goes_from_the_last_value_to_the_last_reading_without_one() {
        let of = [(0, Ok(1.)), (1, NONE), (2, NONE), (3, Ok(5.)), (4, NONE)];
        let (series, began) = series(&of);
        let why = NONE.unwrap_err();
        let all = [(0, 0, Ok(1.)), (0, 2, NONE), (2, 3, Ok(5.)), (3, 4, NONE)];
        assert_eq!(told(&series, began, 0, 4, Some(why)), all);
        // Nothing has come since, and there is still no value.
        let last = (3, 9, NONE);
        assert_eq!(
            told(&series, began, 0, 9, Some(why)),
            [all[0], all[1], all[2], last]
        );
        let (range, at) = (SECOND * 9, began + SECOND * 9);
        let summary = series.summary(&series.stretches(0, range, at, Some(why)), range, at);
        assert_eq!(summary.range, Some((1., 5.)));
        assert_eq!((summary.gaps, summary.recorded), (SECOND * 8, None));
    }

    #[test]
    fn sleep_and_what_is_too_far_apart_are_gaps_up_to_the_next_reading() {
        let (mut series, began) = series(&[(0, Ok(1.)), (1, Ok(1.))]);
        series.push(read(began + SECOND * 8), vec![Ok(2.)], 0);
        let slept = |at: u32, slept| Read {
            slept,
            ..read(began + SECOND * at)
        };
        series.push(slept(9, 20_000_000), vec![Ok(3.)], 0);
        series.push(slept(10, 20_000_100), vec![Ok(4.)], 0);
        series.push(slept(11, 40_000_000), vec![Err(Why::Reading)], 0);
        series.push(slept(12, 40_000_000), vec![Ok(5.)], 0);
        let (apart, asleep) = (Err(Why::Apart), Err(Why::Slept));
        let all = [
            (0, 0, Ok(1.)),
            (0, 1, Ok(1.)),
            (1, 8, apart),
            (8, 8, Ok(2.)),
            (8, 9, asleep),
            (9, 9, Ok(3.)),
            (9, 10, Ok(4.)),
            // A rate begins again, and it is said because of what.
            (10, 11, asleep),
            (11, 12, Ok(5.)),
        ];
        assert_eq!(told(&series, began, 0, 12, None), all);
    }

    #[test]
    fn one_that_was_gone_goes_on_after_a_gap() {
        let (mut series, began) = series(&[(0, Ok(1.)), (1, Ok(1.))]);
        series.was_gone(began + SECOND * 60, Why::Gone);
        series.push(read(began + SECOND * 61), vec![Err(Why::Reading)], 0);
        series.push(read(began + SECOND * 62), vec![Ok(2.)], 0);
        let all = told(&series, began, 0, 62, None);
        let gaps = [(1, 60, Err(Why::Gone)), (60, 61, Err(Why::Reading))];
        assert_eq!(all[2..4], gaps);
        assert_eq!(all[4], (61, 62, Ok(2.)));
    }

    #[test]
    fn no_more_than_ten_minutes_are_kept_and_the_time_before_the_first_is_no_gap() {
        let began = Instant::now();
        let mut series = Series::new(began);
        for n in 0..700 {
            series.push(read(began + SECOND * n), vec![Ok(f64::from(n))], 0);
        }
        assert_eq!(series.all.len(), 601);
        let at = began + SECOND * 699;
        let all = series.stretches(0, KEPT, at, None);
        // What the first of them stands for is before all that is shown.
        assert_eq!(all.len(), 600);
        let summary = series.summary(&all, KEPT, at);
        assert_eq!(
            (summary.range, summary.recorded),
            (Some((100., 699.)), None)
        );

        let (series, began) = self::series(&[(3, Ok(1.)), (4, Ok(1.))]);
        let (range, at) = (SECOND * 60, began + SECOND * 10);
        let summary = series.summary(&series.stretches(0, range, at, None), range, at);
        assert_eq!(
            (summary.gaps, summary.recorded),
            (Duration::ZERO, Some(SECOND * 10))
        );
    }

    #[test]
    fn with_nothing_but_gaps_there_is_no_least_or_most() {
        let (series, began) = series(&[(0, NONE), (1, NONE)]);
        let at = began + SECOND * 5;
        let all = series.stretches(0, SECOND * 5, at, Some(Why::Lack(Lack::Unknown)));
        let summary = series.summary(&all, SECOND * 5, at);
        assert_eq!((summary.range, summary.gaps), (None, SECOND * 5));
    }

    /// It is asked in the background, so that the answer is from before what is done with it here.
    #[test]
    fn the_first_answer_may_be_from_before_the_curve() {
        let began = Instant::now();
        let mut series = Series::new(began + SECOND * 2);
        series.push(read(began + SECOND), vec![NONE], 0);
        series.push(read(began + SECOND * 3), vec![Ok(1.)], 0);
        let all = [(1, 1, NONE), (1, 3, Ok(1.))];
        assert_eq!(told(&series, began, 0, 4, None), all);
        let shown = series.stretches(0, SECOND * 4, began + SECOND * 4, None);
        let first = find(&shown, began + SECOND).unwrap();
        assert!(first.what.is_err(), "{first:?}");
    }

    #[test]
    fn the_keyboard_comes_to_the_gap_of_one_that_was_gone() {
        let (mut series, began) = series(&[(0, Ok(1.)), (1, Ok(1.))]);
        // It answered at 9, which was noticed at 10.
        series.was_gone(began + SECOND * 10, Why::Gone);
        series.push(read(began + SECOND * 9), vec![Ok(2.)], 0);
        series.push(read(began + SECOND * 11), vec![Ok(3.)], 0);
        let all = told(&series, began, 0, 11, None);
        let gone = (1, 9, Err(Why::Gone));
        assert_eq!(all[2..], [gone, (9, 9, Ok(2.)), (9, 11, Ok(3.))]);
        let at = began + SECOND * 11;
        let steps = series.steps(SECOND * 11, at, false);
        assert!(steps.windows(2).all(|two| two[0] < two[1]), "{steps:?}");
        let shown = series.stretches(0, SECOND * 11, at, None);
        let what = steps.iter().map(|s| find(&shown, *s).unwrap().what);
        let what: Vec<_> = what.map(|w| w.map(|v| v.value)).collect();
        assert_eq!(what, [Ok(1.), Ok(1.), gone.2, Ok(2.), Ok(3.)]);
    }

    /// The first moment there is in Windows' own count, which is when the computer was started.
    pub fn earliest() -> Instant {
        let mut of = Instant::now();
        let mut step = SECOND * (1 << 30);
        while step > Duration::from_millis(1) {
            match of.checked_sub(step) {
                Some(before) => of = before,
                None => step /= 2,
            }
        }
        of
    }

    /// SM-REQ-619: a computer that was started a minute ago has a curve as long as any other.
    #[test]
    fn soon_after_the_start_of_the_computer_the_curve_is_as_long_as_ever() {
        let began = earliest();
        assert_eq!(began.checked_sub(SECOND), None);
        let mut series = Series::new(began);
        (0..=60).for_each(|n| series.push(read(began + SECOND * n), vec![Ok(1.)], 0));
        let at = began + SECOND * 60;
        let all = series.stretches(0, KEPT, at, None);
        assert_eq!(all.len(), 61);
        assert_eq!(series.steps(KEPT, at, false).len(), 61);
        let summary = series.summary(&all, KEPT, at);
        assert_eq!(summary.recorded, Some(SECOND * 60));
        let share = |of| super::super::plot::share(of, KEPT, at);
        assert_eq!((share(began), share(at)), (0.9, 1.));
    }

    #[test]
    fn the_keyboard_goes_only_to_what_is_shown() {
        let of = [
            (0, Ok(1.)),
            (1, Ok(2.)),
            (2, NONE),
            (3, Ok(3.)),
            (4, Ok(4.)),
        ];
        let (mut series, began) = series(&of);
        series.push(read(began + SECOND * 20), vec![Ok(5.)], 0);
        series.push(read(began + SECOND * 21), vec![Ok(6.)], 0);
        for second in 0..=20 {
            let (range, at) = (SECOND * (21 - second), began + SECOND * 21);
            let all = series.stretches(0, range, at, None);
            let steps = series.steps(range, at, false);
            assert!(!steps.is_empty());
            for step in &steps {
                assert!(find(&all, *step).is_some(), "{second}");
            }
            // And to every value that is.
            for value in all.iter().filter(|s| s.what.is_ok()) {
                assert!(steps.contains(&value.to), "{second}");
            }
            // What was read at the very left stands for the time before that, but not if it is the first after a break.
            let is_alone = second == 0 || second == 20;
            assert_eq!(steps.contains(&(at - range)), is_alone, "{second}");
        }
    }

    /// SM-REQ-630: also of what is gone, and of a source that says nothing any more.
    #[test]
    fn what_is_older_than_ten_minutes_goes_also_when_nothing_new_comes() {
        let (mut series, began) = series(&[(0, Ok(1.)), (1, Ok(2.)), (2, Ok(3.))]);
        let values = |series: &Series| {
            let all = series.all.iter();
            all.filter_map(|r| r.points[0].ok()).collect::<Vec<_>>()
        };
        series.forget(began + KEPT + SECOND);
        assert_eq!(values(&series), [2., 3.]);
        series.forget(began + KEPT + SECOND * 3);
        assert!(values(&series).is_empty());
        // The very same comes back: there was nothing up to then.
        let back = began + KEPT + SECOND * 9;
        series.was_gone(back, Why::Gone);
        series.push(read(back + SECOND), vec![Ok(4.)], 0);
        let all = series.stretches(0, SECOND * 5, back + SECOND, None);
        let what: Vec<_> = all.iter().map(|s| s.what.map(|v| v.value)).collect();
        assert_eq!(what, [Err(Why::Gone), Ok(4.)]);
    }

    #[test]
    fn a_sum_has_a_gap_where_one_of_the_two_has_one() {
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_secs(n);
        let mut both = Series::new(start);
        let lost = Err(Why::Lack(crate::source::Lack::NoAnswer));
        let all = [
            (1, Ok(1.), Ok(10.)),
            (2, Ok(2.), lost),
            (3, Ok(3.), lost),
            (4, Ok(4.), Ok(40.)),
            (5, lost, Ok(50.)),
            // So late that it does not belong to the one before.
            (30, Ok(6.), Ok(60.)),
        ];
        for (n, a, b) in all {
            let read = Read {
                at: at(n),
                slept: 0,
                gap: Duration::from_secs(3),
            };
            both.push(read, vec![a, b], 0);
        }
        let line = |n| both.stretches(n, Duration::from_secs(60), at(30), None);
        let sum = together(line(0), &line(1));
        let said: Vec<_> = sum.iter().map(|s| s.what.ok().map(|v| v.value)).collect();
        assert_eq!(
            said,
            [Some(11.), None, None, Some(44.), None, None, Some(66.)]
        );
    }
}

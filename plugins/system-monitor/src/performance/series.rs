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

struct Reading {
    at: Instant,
    slept: u64,
    /// What lies between it and the one before, if they do not belong together.
    broken: Option<Why>,
    /// Of each line.
    points: Box<[Point]>,
    /// So many parts are not in the sums.
    missing: u32,
}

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

/// What there is at that moment: what was read at it, or what goes on over it.
pub fn find(stretches: &[Stretch], of: Instant) -> Option<&Stretch> {
    let read = stretches
        .iter()
        .rev()
        .find(|s| s.to == of && s.what.is_ok());
    let over = |s: &&Stretch| s.from <= of && of <= s.to;
    read.or_else(|| stretches.iter().find(over))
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
        let broken = self.all.back().and_then(|before| {
            if read.slept.saturating_sub(before.slept) > SLEPT {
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
        }
    }

    /// The time from `start` to `at`, of one line. `now` is what there is of it at `at`: if that is nothing, there is a gap up
    /// to then.
    pub fn stretches(
        &self,
        line: usize,
        start: Instant,
        at: Instant,
        now: Option<Why>,
    ) -> Vec<Stretch> {
        let mut out: Vec<Stretch> = Vec::new();
        let mut add = |from: Instant, to: Instant, what: Result<Value, Why>| {
            if to < start || (to == start && from < to) {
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
    pub fn steps(&self, start: Instant, at: Instant, is_gap: bool) -> Vec<Instant> {
        let mut steps = Vec::new();
        let mut before = self.since.max(start);
        for reading in self.all.iter().take_while(|r| r.at <= at) {
            if reading.at < start {
                continue;
            }
            if reading.broken.is_some() && reading.at > before {
                steps.push(before + (reading.at - before) / 2);
            }
            steps.push(reading.at);
            before = reading.at;
        }
        if is_gap && before < at {
            steps.push(at);
        }
        steps
    }

    /// Of the same time.
    pub fn summary(&self, stretches: &[Stretch], start: Instant, at: Instant) -> Summary {
        let mut summary = Summary {
            range: None,
            gaps: Duration::ZERO,
            recorded: (self.since > start).then(|| at.saturating_duration_since(self.since)),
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
        let all = series.stretches(0, at(from), at(to), now).into_iter();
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
        let start = began;
        let at = began + SECOND * 9;
        let summary = series.summary(&series.stretches(0, start, at, Some(why)), start, at);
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
        let all = series.stretches(0, at - KEPT, at, None);
        // What the first of them stands for is before all that is shown.
        assert_eq!(all.len(), 600);
        let summary = series.summary(&all, at - KEPT, at);
        assert_eq!(
            (summary.range, summary.recorded),
            (Some((100., 699.)), None)
        );

        let (series, began) = self::series(&[(3, Ok(1.)), (4, Ok(1.))]);
        let (start, at) = (began - SECOND * 50, began + SECOND * 10);
        let summary = series.summary(&series.stretches(0, start, at, None), start, at);
        assert_eq!(
            (summary.gaps, summary.recorded),
            (Duration::ZERO, Some(SECOND * 10))
        );
    }

    #[test]
    fn with_nothing_but_gaps_there_is_no_least_or_most() {
        let (series, began) = series(&[(0, NONE), (1, NONE)]);
        let at = began + SECOND * 5;
        let all = series.stretches(0, began, at, Some(Why::Lack(Lack::Unknown)));
        let summary = series.summary(&all, began, at);
        assert_eq!((summary.range, summary.gaps), (None, SECOND * 5));
    }
}

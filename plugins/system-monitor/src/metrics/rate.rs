//! What two readings of a counter say about the time between them, and how values that are missing add up and sort.

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use crate::source::{Lack, Shown};

/// A point in time that the computer's clock has no say in.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub at: Instant,
    /// How long the computer has been asleep up to then, in 100 ns.
    pub slept: u64,
}

/// When something was read: at some point between the two.
#[derive(Clone, Copy, Debug)]
pub struct Taken {
    pub from: Moment,
    pub to: Moment,
}

/// The time between two readings, in seconds: what is most likely, and what it is at least and at most.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub least: f64,
    pub likely: f64,
    pub most: f64,
}

impl Taken {
    /// None when too much lies in between for one value, and it starts over (SM-EDGE-303).
    pub fn since(&self, before: &Taken, gap: Duration) -> Option<Span> {
        let most = self.to.at.checked_duration_since(before.from.at)?;
        let least = self.from.at.checked_duration_since(before.to.at)?;
        // What Windows says of the time asleep moves by a few 100 ns with nothing having happened.
        let slept = self.to.slept.saturating_sub(before.from.slept) > 10_000;
        if most > gap || least.is_zero() || slept {
            return None;
        }
        Some(Span {
            least: least.as_secs_f64(),
            likely: (least + most).as_secs_f64() / 2.,
            most: most.as_secs_f64(),
        })
    }
}

/// A share over the whole by no more than this is one by rounding (SM-EDGE-304).
const ROUNDING: f64 = 0.01;

/// Bytes a second that no disk, network or memory of a computer comes near: ten terabytes.
const FASTEST: f64 = 1e13;

/// How much a counter that only grows did so in a second.
pub fn per_second(before: u64, now: u64, span: Span) -> Shown<f64> {
    match now.checked_sub(before) {
        Some(more) if more as f64 / span.likely < FASTEST => {
            Shown::Value(more as f64 / span.likely)
        }
        _ => Shown::Unavailable(Lack::Unreasonable),
    }
}

/// How much of the time, from 0 to 1, went into a counter of 100 ns.
pub fn share(before: u64, now: u64, span: Span) -> Shown<f64> {
    let Some(more) = now.checked_sub(before) else {
        return Shown::Unavailable(Lack::Unreasonable);
    };
    let busy = more as f64 / 1e7;
    // What the two readings themselves took is not held against it.
    if busy / span.most > 1. + ROUNDING {
        return Shown::Unavailable(Lack::Unreasonable);
    }
    Shown::Value((busy / span.likely).min(1.))
}

/// The time that is not in a counter of idle time.
pub fn share_busy(before: u64, now: u64, span: Span) -> Shown<f64> {
    share(before, now, span).map(|idle| 1. - idle)
}

/// A sum, and how many of its parts are missing in it (SM-REQ-326).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sum {
    pub sum: Shown<f64>,
    pub missing: usize,
}

pub fn sum(parts: impl IntoIterator<Item = Shown<f64>>) -> Sum {
    let (mut sum, mut missing, mut why, mut any, mut reading) = (0., 0, None, false, false);
    for part in parts {
        match part {
            Shown::Value(value) => {
                sum += value;
                any = true;
            }
            Shown::Reading => {
                missing += 1;
                reading = true;
            }
            Shown::Unavailable(lack) => {
                missing += 1;
                why = match why {
                    None => Some(lack),
                    Some(other) if other == lack => Some(lack),
                    // There is no one reason.
                    Some(_) => Some(Lack::Unknown),
                };
            }
        }
    }
    let sum = match why {
        _ if any => Shown::Value(sum),
        _ if reading => Shown::Reading,
        // Of nothing at all there is no sum either.
        why => Shown::Unavailable(why.unwrap_or(Lack::NotProvided)),
    };
    Sum { sum, missing }
}

/// The order by a value, with all that have none at the end either way (SM-REQ-326).
pub fn order<T>(
    a: &Shown<T>,
    b: &Shown<T>,
    falling: bool,
    by: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Shown::Value(a), Shown::Value(b)) if falling => by(b, a),
        (Shown::Value(a), Shown::Value(b)) => by(a, b),
        (Shown::Value(_), _) => Ordering::Less,
        (_, Shown::Value(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const GAP: Duration = Duration::from_secs(6);

    /// Readings at so many milliseconds, that take no time.
    pub struct Clock(Instant);

    impl Clock {
        pub fn start() -> Clock {
            Clock(Instant::now())
        }

        pub fn at(&self, milliseconds: u64) -> Taken {
            self.within(milliseconds, milliseconds, 0)
        }

        fn within(&self, from: u64, to: u64, slept: u64) -> Taken {
            let of = |at| Moment {
                at: self.0 + Duration::from_millis(at),
                slept,
            };
            Taken {
                from: of(from),
                to: of(to),
            }
        }
    }

    fn span(seconds: f64) -> Span {
        Span {
            least: seconds,
            likely: seconds,
            most: seconds,
        }
    }

    const ODD: Shown<f64> = Shown::Unavailable(Lack::Unreasonable);

    #[test]
    fn the_time_that_passed_counts_and_not_the_one_that_was_set() {
        let clock = Clock::start();
        let late = clock.at(2000).since(&clock.at(0), GAP).unwrap();
        assert_eq!(late, span(2.));
        assert_eq!(per_second(100, 300, late), Shown::Value(100.));
        assert_eq!(per_second(300, 300, late), Shown::Value(0.));
        assert_eq!(share(0, 10_000_000, late), Shown::Value(0.5));
    }

    #[test]
    fn what_is_too_far_apart_or_slept_through_starts_over() {
        let clock = Clock::start();
        let first = clock.at(0);
        assert!(clock.at(6000).since(&first, GAP).is_some());
        assert_eq!(clock.at(6001).since(&first, GAP), None);
        assert_eq!(clock.at(0).since(&first, GAP), None);
        let slept = clock.within(1000, 1000, 20_000_000);
        assert_eq!(
            slept.since(&first, GAP),
            None,
            "however short the sleep was"
        );
        // A reading that hung is no beginning for the next.
        let hung = clock.within(0, 60_000, 0);
        assert_eq!(clock.at(61_000).since(&hung, GAP), None);
    }

    #[test]
    fn what_goes_back_or_over_the_whole_is_unreasonable() {
        assert_eq!(per_second(5, 4, span(1.)), ODD);
        assert_eq!(share(5, 0, span(1.)), ODD);
        assert_eq!(share(0, 10_500_000, span(1.)), ODD);
        assert_eq!(share(0, 10_050_000, span(1.)), Shown::Value(1.));
        assert_eq!(share_busy(0, 10_050_000, span(1.)), Shown::Value(0.));
        assert_eq!(share(0, 0, span(1.)), Shown::Value(0.));
        // What the readings took is not the counter's fault.
        let slow = Span {
            least: 0.9,
            likely: 1.,
            most: 1.1,
        };
        assert_eq!(share(0, 10_900_000, slow), Shown::Value(1.));
    }

    #[test]
    fn a_sum_says_what_is_missing_in_it() {
        let (none, reading) = (Shown::Unavailable(Lack::Asleep), Shown::Reading);
        let of = |parts: &[Shown<f64>]| {
            let of = sum(parts.iter().copied());
            (of.sum, of.missing)
        };
        assert_eq!(of(&[Shown::Value(1.), none]), (Shown::Value(1.), 1));
        assert_eq!(of(&[Shown::Value(0.), reading]), (Shown::Value(0.), 1));
        assert_eq!(of(&[none, none]), (none, 2));
        assert_eq!(of(&[none, ODD]), (Shown::Unavailable(Lack::Unknown), 2));
        assert_eq!(of(&[none, reading]), (reading, 2));
        assert_eq!(of(&[]), (Shown::Unavailable(Lack::NotProvided), 0));
    }

    #[test]
    fn what_is_missing_comes_last_either_way() {
        let mut all = [
            Shown::Unavailable(Lack::Unknown),
            Shown::Value(0),
            Shown::Reading,
            Shown::Value(2),
        ];
        all.sort_by(|a, b| order(a, b, true, i32::cmp));
        assert_eq!(all[..2], [Shown::Value(2), Shown::Value(0)]);
        all.sort_by(|a, b| order(a, b, false, i32::cmp));
        assert_eq!(all[..2], [Shown::Value(0), Shown::Value(2)]);
    }
}

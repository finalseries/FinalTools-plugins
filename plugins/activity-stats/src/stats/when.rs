//! The day and the hour something belongs to, and whether the clock can be believed.

use super::day::{Day, AGAIN};
use super::set::Doubt;

/// More than that is no small correction (AS-REQ-216), in milliseconds.
const APART: i64 = 5 * 60_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// When something was, by the clock of the person's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct When {
    pub day: Day,
    /// Of the day. The second time, where clocks went back, it is that and [`AGAIN`].
    pub minute: u16,
}

impl When {
    /// `local` gives the time of that place, both in milliseconds since 1970. None before then and after the year 9999.
    pub fn of(at: i64, local: impl Fn(i64) -> i64) -> Option<When> {
        let here = local(at);
        let ahead = here - at;
        // Clocks went back by that since a day ago, by whatever it is at that place.
        let by = local(at - DAY) - (at - DAY) - ahead;
        // And a moment before this one had the same time.
        let is_again = by > 0 && local(at - by) == here;
        let minutes = here.div_euclid(MINUTE);
        let day = i32::try_from(minutes.div_euclid(AGAIN.into()))
            .ok()
            .map(Day)?;
        let minute = minutes.rem_euclid(AGAIN.into()) as u16;
        day.is_sound().then_some(When {
            day,
            minute: if is_again { minute + AGAIN } else { minute },
        })
    }

    pub fn hour(self) -> u8 {
        (self.minute % AGAIN / 60) as u8
    }
}

/// The two clocks at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clocks {
    /// What the computer shows, in milliseconds since 1970.
    pub shown: i64,
    /// How long it has been on, in milliseconds, with the time it slept: nobody can set that.
    pub on: i64,
}

/// Whether what the computer shows may be wrong.
#[derive(Clone, Copy, Debug)]
pub struct Watch {
    /// The last moment at which it was right, as far as is known.
    right: Option<Clocks>,
    /// The last moment at which it was not.
    wrong: Option<Clocks>,
    /// Earlier than this it cannot be.
    least: i64,
}

impl Watch {
    /// `saved` is when something was last saved with a clock that was right, and `doubt` the same with one that was not.
    pub fn new(now: Clocks, saved: Option<u64>, doubt: Option<Doubt>) -> Watch {
        let minutes = |n: u64| i64::try_from(n).unwrap_or(i64::MAX).saturating_mul(MINUTE);
        // Only a part of the minute is known of it.
        let least = saved.map_or(i64::MIN, |s| minutes(s).saturating_sub(APART));
        let mut watch = Watch {
            right: Some(now),
            wrong: doubt.map(|d| Clocks {
                shown: minutes(d.at),
                on: minutes(d.on),
            }),
            least,
        };
        if now.shown < least || watch.may_still_be_wrong(now) {
            (watch.right, watch.wrong) = (None, Some(now));
        } else {
            watch.wrong = None;
        }
        watch
    }

    pub fn is_doubtful(&self) -> bool {
        self.wrong.is_some()
    }

    /// Whether nobody has set the clock right since what was kept of it, as far as that can be known.
    fn may_still_be_wrong(&self, now: Clocks) -> bool {
        // Of what was kept only the minute is known.
        const NEAR: i64 = APART + MINUTE;
        let Some(wrong) = self.wrong else {
            return false;
        };
        let gone = now.shown.saturating_sub(wrong.shown);
        let goes_on = now.on >= wrong.on && (gone - (now.on - wrong.on)).abs() <= NEAR;
        // Or the computer was started anew. Nobody knows how long it was off, but it is on for that long: when less has gone by
        // somebody set the clock back. When it was earlier than it can be and is not any more, somebody set it forward.
        let was_possible = wrong.shown >= self.least;
        goes_on || was_possible && gone >= now.on - NEAR
    }

    /// The same while this runs, where both moments are known exactly and the computer was on all the time.
    fn goes_on(&self, now: Clocks) -> bool {
        self.wrong
            .is_some_and(|wrong| ((now.shown - wrong.shown) - (now.on - wrong.on)).abs() <= APART)
    }

    /// To be called often. Whether the clock is in doubt now.
    pub fn look(&mut self, now: Clocks) -> bool {
        if let Some(right) = self.right {
            let apart = (now.shown - right.shown) - (now.on - right.on);
            if apart.abs() <= APART {
                // Small corrections are not added up: they are those of a clock that is kept right.
                if self.wrong.take().is_some() || apart.abs() < MINUTE {
                    self.right = Some(now);
                }
            } else {
                self.wrong = Some(now);
            }
        } else if now.shown >= self.least && !self.goes_on(now) {
            (self.right, self.wrong) = (Some(now), None);
        } else {
            self.wrong = Some(now);
        }
        self.is_doubtful()
    }

    /// The person says that it is right as it is.
    pub fn is_right(&mut self, now: Clocks) {
        *self = Watch {
            right: Some(now),
            wrong: None,
            least: i64::MIN,
        };
    }

    /// What is to be kept of it with what is saved now.
    pub fn doubt(&self, now: Clocks) -> Option<Doubt> {
        self.is_doubtful().then(|| Doubt {
            at: minute(now.shown),
            on: minute(now.on),
        })
    }
}

/// The minutes since 1970.
pub fn minute(milliseconds: i64) -> u64 {
    u64::try_from(milliseconds.div_euclid(MINUTE)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * MINUTE;
    const YEARS: i64 = 3650 * DAY;
    /// 2027-01-02 08:00.
    const START: i64 = 1_798_876_800_000;

    fn clocks(shown: i64, on: i64) -> Clocks {
        Clocks {
            shown: START + shown,
            on,
        }
    }

    #[test]
    fn what_belongs_to_which_hour_is_what_the_clock_shows() {
        let east = |at| at + 8 * HOUR;
        let of = |at| When::of(at, east).unwrap();
        let midnight = START + 8 * HOUR;
        assert_eq!(
            of(midnight - 1),
            When {
                day: Day(20_820),
                minute: 1439
            }
        );
        assert_eq!(
            of(midnight),
            When {
                day: Day(20_821),
                minute: 0
            }
        );
        assert_eq!(of(midnight - 1).hour(), 23);
        assert!(When::of(-9 * HOUR, east).is_none());
        assert!(When::of(i64::MAX / 2, |at| at).is_none());
    }

    /// An hour that is there twice is told apart, and one that is not there is never given.
    #[test]
    fn clocks_that_go_back_and_forth_lose_nothing() {
        let (back, forth) = (START + 10 * HOUR, START + 100 * HOUR);
        let local = |at| {
            at + if at < back || at >= forth {
                2 * HOUR
            } else {
                HOUR
            }
        };
        let hours = |from: i64| (0..5).map(move |n| When::of(from + n * HOUR, local).unwrap());
        // 18:00 is 20:00 there, and then it is 19:00 once more.
        let minutes: Vec<_> = hours(back - 2 * HOUR).map(|w| w.minute).collect();
        assert_eq!(
            minutes,
            [18 * 60, 19 * 60, 19 * 60 + AGAIN, 20 * 60, 21 * 60]
        );
        let of: Vec<_> = hours(back - 2 * HOUR).map(When::hour).collect();
        assert_eq!(of, [18, 19, 19, 20, 21]);
        let of: Vec<_> = hours(forth - 2 * HOUR).map(When::hour).collect();
        assert_eq!(of, [11, 12, 14, 15, 16]);
    }

    /// By half an hour, two and three, as some places did. Every minute of them is another, and none before or after is one
    /// that was there twice.
    #[test]
    fn clocks_go_back_by_what_they_like() {
        let back = START + 10 * HOUR;
        for by in [30, 120, 180].map(|n| n * MINUTE) {
            let local = |at| at + 8 * HOUR + if at < back { by } else { 0 };
            let all: Vec<_> = (-30 * 60..30 * 60)
                .map(|n| (n * MINUTE, When::of(back + n * MINUTE, local).unwrap()))
                .collect();
            for (at, when) in &all {
                assert_eq!(when.minute >= AGAIN, (0..by).contains(at), "{at} of {by}");
            }
            let mut apart: Vec<_> = all.iter().map(|(_, when)| *when).collect();
            apart.sort();
            apart.dedup();
            assert_eq!(apart.len(), all.len());
        }
    }

    #[test]
    fn a_clock_that_was_set_is_in_doubt_until_it_is_right_again() {
        let mut watch = Watch::new(clocks(0, 0), None, None);
        // It slept, and is corrected by a little now and then.
        assert!(!watch.look(clocks(9 * HOUR, 9 * HOUR)));
        assert!(!watch.look(clocks(10 * HOUR + 4 * MINUTE, 10 * HOUR)));
        assert!(!watch.look(clocks(10 * HOUR, 10 * HOUR)));
        for by in [-DAY, YEARS, 6 * MINUTE, -6 * MINUTE] {
            let now = |on: i64| clocks(on + by, on);
            assert!(watch.look(now(11 * HOUR)), "{by}");
            assert!(watch.look(now(13 * HOUR)));
            assert_eq!(watch.doubt(now(13 * HOUR)).unwrap().on, 13 * 60);
            assert!(!watch.look(clocks(14 * HOUR, 14 * HOUR)));
            assert_eq!(watch.doubt(clocks(14 * HOUR, 14 * HOUR)), None);
        }
        assert!(watch.look(clocks(DAY + 15 * HOUR, 15 * HOUR)));
        watch.is_right(clocks(DAY + 15 * HOUR, 15 * HOUR));
        assert!(!watch.look(clocks(DAY + 16 * HOUR, 16 * HOUR)));
    }

    /// However many small steps there are, together they are no small correction.
    #[test]
    fn many_small_corrections_are_one_that_is_not() {
        let mut watch = Watch::new(clocks(0, 0), None, None);
        let steps = (1..20).map(|n| watch.look(clocks(n * 2 * MINUTE + n * HOUR, n * HOUR)));
        assert!(steps.collect::<Vec<_>>().contains(&true));
    }

    #[test]
    fn what_was_in_doubt_is_so_after_a_start_until_it_was_set_right() {
        let saved = Some(minute(START));
        let start = |now, doubt| Watch::new(now, saved, doubt).is_doubtful();
        assert!(!start(clocks(-4 * MINUTE, 0), None));
        assert!(start(clocks(-6 * MINUTE, 0), None));
        assert!(
            !start(clocks(YEARS, 0), None),
            "nobody knows how long it was off"
        );
        for (by, on) in [(YEARS, 5 * HOUR), (-DAY, 5 * HOUR)] {
            let doubt = Some(Doubt {
                at: minute(START + by),
                on: minute(on),
            });
            // Without a start of the computer, two days later, and after one.
            assert!(start(clocks(by + HOUR, on + HOUR), doubt));
            assert!(start(clocks(by + 2 * DAY, on + 2 * DAY), doubt));
            assert!(start(clocks(by + HOUR + 2 * MINUTE, HOUR), doubt));
            // It was set right meanwhile.
            assert!(!start(clocks(HOUR, on + HOUR), doubt), "{by}");
        }
        let doubt = Some(Doubt {
            at: minute(START + YEARS),
            on: 300,
        });
        assert!(!start(clocks(HOUR, 0), doubt));
        // And while it runs.
        let mut watch = Watch::new(clocks(YEARS, 0), saved, doubt);
        assert!(watch.look(clocks(YEARS + HOUR, HOUR)));
        assert!(watch.look(clocks(-DAY, 2 * HOUR)), "earlier than it can be");
        assert!(!watch.look(clocks(3 * HOUR, 3 * HOUR)));
    }

    /// How long the computer was off is not known, and is no sign that somebody set the clock.
    #[test]
    fn a_clock_that_was_wrong_is_so_after_the_computer_was_off() {
        let saved = Some(minute(START));
        let kept = |by, on| {
            Some(Doubt {
                at: minute(START + by),
                on: minute(on),
            })
        };
        let start = |now, doubt| Watch::new(now, saved, doubt).is_doubtful();
        // Ten years ahead, off for half an hour and on for one, after it had been on for longer or not as long.
        for on in [5 * HOUR, 10 * MINUTE] {
            let now = clocks(YEARS + 90 * MINUTE, HOUR);
            assert!(start(now, kept(YEARS, on)));
            assert!(!start(clocks(90 * MINUTE, HOUR), kept(YEARS, on)));
            // A day behind, and the same.
            assert!(start(clocks(-DAY + 90 * MINUTE, HOUR), kept(-DAY, on)));
            assert!(!start(clocks(90 * MINUTE, HOUR), kept(-DAY, on)));
        }
    }

    /// What was kept is known to the minute, and what comes then exactly.
    #[test]
    fn a_clock_that_was_six_minutes_ahead_is_right_again_after_a_start() {
        let by = 6 * MINUTE;
        let doubt = Some(Doubt {
            at: minute(START + by),
            on: 60,
        });
        let now = |by, on| clocks(on - HOUR + by, on);
        let mut watch = Watch::new(now(by, 2 * HOUR), Some(minute(START)), doubt);
        assert!(watch.is_doubtful());
        assert!(watch.look(now(by, 3 * HOUR)));
        assert!(!watch.look(now(0, 3 * HOUR + MINUTE)));
        assert!(!watch.look(now(0, 4 * HOUR)));
    }
}

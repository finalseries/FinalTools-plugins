//! When Windows does not tell what is done with the keyboard or the mouse: a window in front that has more rights than this
//! program, or Windows refusing it. Nothing is guessed of that time. It is only said of a minute that not all is there
//! (AS-REQ-318, 320, AS-EDGE-313).

use std::collections::BTreeMap;

use crate::stats::day::{News, Of};
use crate::stats::when::{Clocks, When};

const MINUTE: i64 = 60_000;
/// More than so much of a minute has to be missing.
const PART: i64 = MINUTE / 2;
/// So long something is done and nothing of it is heard, before that is taken for more than a delay.
const SILENT: i64 = 5_000;
/// When more than that went by since the last look the computer slept.
const ASLEEP: i64 = 5_000;

/// Which of the two is not told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deaf {
    pub keyboard: bool,
    pub mouse: bool,
}

impl Deaf {
    pub const BOTH: Deaf = Deaf {
        keyboard: true,
        mouse: true,
    };

    fn all(self) -> [bool; 2] {
        [self.keyboard, self.mouse]
    }
}

/// What the program of the window in front may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// No more than this one.
    #[default]
    Usual,
    Higher,
    /// Windows refuses to say it, as it does of the programs an administrator has. Of few others it does so as well, and what
    /// is done in those is heard.
    Refused,
    /// Windows does not say.
    Unknown,
}

/// What is known of the window in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    Yes,
    No,
    /// Nobody knows yet. When it turns out to be No it was that from the beginning.
    Perhaps,
}

#[derive(Debug, Default)]
pub struct Front {
    window: isize,
    level: Level,
    /// When something was last heard since it is in front, or it came there.
    heard: i64,
    /// When something was last done, as Windows says, and how often that was something new that was not heard.
    done: i64,
    missed: u8,
    is_deaf: bool,
    /// Something was heard since it is in front.
    is_heard: bool,
}

impl Front {
    /// Something was heard.
    pub fn hears(&mut self, on: i64) {
        (self.heard, self.missed, self.is_deaf) = (on, 0, false);
        self.is_heard = true;
    }

    /// `done` is when Windows says that something was last done. All times are of the clock that nobody can set.
    pub fn look(&mut self, window: isize, level: Level, on: i64, done: i64) -> Hears {
        if (window, level) != (self.window, self.level) {
            *self = Front {
                window,
                level,
                heard: on,
                done,
                ..Front::default()
            };
        }
        match level {
            Level::Usual => Hears::Yes,
            Level::Refused if self.is_heard => Hears::Yes,
            Level::Higher | Level::Refused => Hears::No,
            Level::Unknown => {
                if std::mem::replace(&mut self.done, done) != done && done > self.heard {
                    self.missed = self.missed.saturating_add(1);
                }
                // One that came just now may still be on its way here.
                self.is_deaf |= self.missed > 1 && done - self.heard >= SILENT;
                match self.is_deaf {
                    true => Hears::No,
                    false => Hears::Perhaps,
                }
            }
        }
    }
}

/// How much of each minute is missing.
#[derive(Debug, Default)]
pub struct Missing {
    last: Option<(Clocks, Deaf, Hears)>,
    /// By the minute since 1970. None once it was told.
    minutes: BTreeMap<i64, [Option<i64>; 2]>,
    /// The same of the time of which it is not known yet.
    perhaps: BTreeMap<i64, i64>,
}

impl Missing {
    /// From now on it is like that. Gives the minutes of which so much is missing by now.
    pub fn goes(
        &mut self,
        now: Clocks,
        refused: Deaf,
        front: Hears,
        local: impl Fn(i64) -> i64,
    ) -> Option<News> {
        let last = self.last.replace((now, refused, front));
        if let Some((last, refused, was)) = last {
            let (on, shown) = (now.on - last.on, now.shown - last.shown);
            // Whoever set the clock changed what minute it is, and nothing is known of the time between.
            if (0..=ASLEEP).contains(&on) && (on - shown).abs() < 1000 {
                self.adds(last.shown, now.shown, refused, was);
            }
        }
        match front {
            Hears::Perhaps => {}
            Hears::No => {
                for (minute, long) in std::mem::take(&mut self.perhaps) {
                    self.more(minute, long, Deaf::BOTH);
                }
            }
            Hears::Yes => self.perhaps.clear(),
        }
        self.tells(now.shown, local)
    }

    /// The time from now on is not recorded.
    pub fn stops(&mut self) {
        self.last = None;
        self.perhaps.clear();
    }

    /// Something was heard, so what was before was heard as well.
    pub fn hears(&mut self) {
        self.perhaps.clear();
        if let Some((_, _, was @ Hears::Perhaps)) = &mut self.last {
            *was = Hears::Yes;
        }
    }

    fn adds(&mut self, from: i64, to: i64, refused: Deaf, front: Hears) {
        let deaf = match front {
            Hears::No => Deaf::BOTH,
            _ => refused,
        };
        let mut at = from;
        while at < to {
            let minute = at.div_euclid(MINUTE);
            let end = ((minute + 1) * MINUTE).min(to);
            self.more(minute, end - at, deaf);
            if front == Hears::Perhaps {
                *self.perhaps.entry(minute).or_default() += end - at;
            }
            at = end;
        }
    }

    fn more(&mut self, minute: i64, long: i64, deaf: Deaf) {
        if deaf == Deaf::default() {
            return;
        }
        let of = self.minutes.entry(minute).or_insert([Some(0); 2]);
        for (of, is) in of.iter_mut().zip(deaf.all()) {
            if let (Some(of), true) = (of, is) {
                // What was refused and is in front of such a window is missing once.
                *of = (*of + long).min(MINUTE);
            }
        }
    }

    fn tells(&mut self, now: i64, local: impl Fn(i64) -> i64) -> Option<News> {
        let mut news = News::default();
        for (minute, of) in &mut self.minutes {
            for (is, kind) in of.iter_mut().zip([Of::NoKeyboard, Of::NoMouse]) {
                if is.is_some_and(|long| long > PART) {
                    *is = None;
                    if let Some(when) = When::of(minute * MINUTE, &local) {
                        let day = news.days.entry(when.day).or_default();
                        day.of_mut(kind).add(when.minute, when.minute + 1);
                    }
                }
            }
        }
        let now = now.div_euclid(MINUTE);
        // What is over got no more than it has.
        self.minutes.retain(|minute, _| *minute == now);
        (!news.days.is_empty()).then_some(news)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::day::Day;

    const SECOND: i64 = 1000;
    /// A whole minute: 1970-01-02 00:10.
    const START: i64 = 24 * 3600 * SECOND + 10 * MINUTE;

    #[derive(Default)]
    struct Trial {
        missing: Missing,
        at: i64,
        keyboard: Vec<u16>,
        mouse: Vec<u16>,
    }

    impl Trial {
        fn goes(&mut self, seconds: i64, refused: Deaf, front: Hears) {
            for n in 0..=seconds {
                let now = Clocks {
                    shown: START + self.at + n * SECOND,
                    on: self.at + n * SECOND,
                };
                let news = self.missing.goes(now, refused, front, |at| at);
                let Some(news) = news else { continue };
                assert!(news.keys.is_empty() && news.days.keys().all(|d| *d == Day(1)));
                for day in news.days.values() {
                    for (to, of) in [
                        (&mut self.keyboard, Of::NoKeyboard),
                        (&mut self.mouse, Of::NoMouse),
                    ] {
                        let ranges = day.of(of).ranges();
                        to.extend(ranges.iter().flat_map(|(from, to)| *from..*to));
                    }
                }
            }
            self.at += seconds * SECOND;
        }
    }

    const NONE: Deaf = Deaf {
        keyboard: false,
        mouse: false,
    };

    /// AS-REQ-318: of each minute more than 30 seconds, all together.
    #[test]
    fn a_minute_is_missing_when_most_of_it_is() {
        let mut trial = Trial::default();
        trial.goes(20, NONE, Hears::No);
        trial.goes(30, NONE, Hears::Yes);
        trial.goes(10, NONE, Hears::No);
        assert!(
            trial.keyboard.is_empty(),
            "30 seconds are not more than that"
        );
        trial.goes(31, NONE, Hears::No);
        assert_eq!(
            (&trial.keyboard[..], &trial.mouse[..]),
            (&[11][..], &[11][..])
        );
        trial.goes(29 + 120, NONE, Hears::No);
        assert_eq!(trial.keyboard, [11, 12, 13], "each once");
        trial.goes(600, NONE, Hears::Yes);
        assert_eq!(trial.mouse, [11, 12, 13]);
        assert!(trial.missing.minutes.is_empty());
    }

    /// AS-REQ-321: what is refused is one of them, and the other goes on.
    #[test]
    fn one_of_them_can_be_missing() {
        let keyboard = Deaf {
            keyboard: true,
            ..NONE
        };
        let mut trial = Trial::default();
        trial.goes(20, keyboard, Hears::Yes);
        trial.goes(20, keyboard, Hears::No);
        trial.goes(20, NONE, Hears::Yes);
        assert_eq!(
            (&trial.keyboard[..], &trial.mouse[..]),
            (&[10][..], &[][..])
        );
    }

    /// Nothing is made up of the time it slept, was paused, or had its clock set.
    #[test]
    fn what_nobody_saw_is_not_missing() {
        let mut trial = Trial::default();
        trial.goes(20, NONE, Hears::No);
        trial.at += 20 * SECOND;
        trial.goes(5, NONE, Hears::No);
        assert!(trial.keyboard.is_empty());
        trial.missing.stops();
        trial.goes(4, NONE, Hears::No);
        assert!(trial.keyboard.is_empty(), "{:?}", trial.missing);
        let clocks = |shown, on| Clocks { shown, on };
        let mut missing = Missing::default();
        let mut goes = |now| missing.goes(now, NONE, Hears::No, |at| at).is_some();
        assert!(!goes(clocks(START, 0)));
        assert!(!goes(clocks(START + 59 * SECOND, 4 * SECOND)));
    }

    /// AS-EDGE-313.
    #[test]
    fn a_window_of_which_nobody_knows_is_heard_or_not() {
        let mut front = Front::default();
        let mut trial = Trial::default();
        let mut looks = |front: &mut Front, at: i64, done: i64| {
            let is = front.look(7, Level::Unknown, at * SECOND, done * SECOND);
            trial.goes(0, NONE, is);
            trial.at = at * SECOND;
            is
        };
        // As long as it is heard all is well, also after a long rest.
        assert_eq!(looks(&mut front, 0, 0), Hears::Perhaps);
        for at in [1, 2, 3, 40] {
            front.hears(at * SECOND);
            assert_eq!(looks(&mut front, at, at), Hears::Perhaps);
        }
        assert_eq!(looks(&mut front, 90, 40), Hears::Perhaps, "nobody is there");
        // One may be on its way. More of them, for five seconds, are not.
        assert_eq!(looks(&mut front, 91, 91), Hears::Perhaps);
        assert_eq!(looks(&mut front, 92, 91), Hears::Perhaps);
        assert_eq!(looks(&mut front, 93, 93), Hears::No);
        front.hears(94 * SECOND);
        assert_eq!(looks(&mut front, 94, 94), Hears::Perhaps);
        // Another window is another matter.
        assert_eq!(front.look(8, Level::Usual, 95_000, 95_000), Hears::Yes);
        assert_eq!(front.look(9, Level::Higher, 96_000, 95_000), Hears::No);
        // One that is taken for an administrator's is none when it is heard.
        let look = |front: &mut Front| front.look(5, Level::Refused, 97_000, 95_000);
        assert_eq!(look(&mut front), Hears::No);
        front.hears(97_000);
        assert_eq!(look(&mut front), Hears::Yes);
        assert_eq!(front.look(9, Level::Refused, 98_000, 97_000), Hears::No);

        // It was so from when it came to the front.
        let mut trial = Trial::default();
        trial.goes(150, NONE, Hears::Perhaps);
        assert!(trial.keyboard.is_empty());
        trial.goes(1, NONE, Hears::No);
        assert_eq!(trial.keyboard, [10, 11, 12], "and 31 seconds of the last");
        let mut trial = Trial::default();
        trial.goes(150, NONE, Hears::Perhaps);
        trial.missing.hears();
        trial.goes(20, NONE, Hears::No);
        assert!(trial.keyboard.is_empty(), "what was heard is not missing");
    }
}

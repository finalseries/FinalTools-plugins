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
/// So late something may be heard that was done before.
const LATE: i64 = 100;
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
    /// When it came there.
    came: i64,
    is_new: bool,
}

impl Front {
    /// Something was heard.
    pub fn hears(&mut self, on: i64) {
        (self.heard, self.missed, self.is_deaf) = (on, 0, false);
        // What is heard at once may still be from before it came.
        self.is_heard |= on - self.came >= LATE;
    }

    /// `done` is when Windows says that something was last done. All times are of the clock that nobody can set.
    pub fn look(&mut self, window: isize, level: Level, on: i64, done: i64) -> Hears {
        self.is_new = (window, level) != (self.window, self.level);
        if self.is_new {
            *self = Front {
                window,
                level,
                heard: on,
                done,
                came: on,
                is_new: true,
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

impl Front {
    /// Whether the last look found another one than the one before.
    pub fn is_new(&self) -> bool {
        self.is_new
    }
}

/// What is missing of a minute of one of the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Part {
    long: i64,
    /// Of that it is not known yet. None of it is in the other.
    perhaps: i64,
    is_told: bool,
}

/// How much of each minute is missing.
#[derive(Debug, Default)]
pub struct Missing {
    last: Option<(Clocks, Deaf, Hears)>,
    /// By the minute since 1970: of the keyboard, and of the mouse.
    minutes: BTreeMap<i64, [Part; 2]>,
}

impl Missing {
    /// From now on it is like that. Gives the minutes of which so much is missing by now. With `is_new` another window is in
    /// front than before, and what comes out of that one says nothing of this.
    pub fn goes(
        &mut self,
        now: Clocks,
        refused: Deaf,
        (front, is_new): (Hears, bool),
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
        if is_new {
            self.knows(false);
        }
        match front {
            Hears::Perhaps => {}
            Hears::No => self.knows(true),
            Hears::Yes => self.knows(false),
        }
        self.tells(now.shown, local)
    }

    /// The time from now on is not recorded.
    pub fn stops(&mut self) {
        self.last = None;
        self.knows(false);
    }

    /// Something was heard, so what was before was heard as well.
    pub fn hears(&mut self) {
        self.knows(false);
        if let Some((_, _, was @ Hears::Perhaps)) = &mut self.last {
            *was = Hears::Yes;
        }
    }

    /// Now it is known whether that was missing.
    fn knows(&mut self, was_missing: bool) {
        for part in self.minutes.values_mut().flatten() {
            let perhaps = std::mem::take(&mut part.perhaps);
            part.long += if was_missing { perhaps } else { 0 };
        }
    }

    fn adds(&mut self, from: i64, to: i64, refused: Deaf, front: Hears) {
        let mut at = from;
        while at < to {
            let minute = at.div_euclid(MINUTE);
            let end = ((minute + 1) * MINUTE).min(to);
            if refused != Deaf::default() || front != Hears::Yes {
                let parts = self.minutes.entry(minute).or_default();
                for (part, is_refused) in parts.iter_mut().zip(refused.all()) {
                    match front {
                        _ if is_refused => part.long += end - at,
                        Hears::No => part.long += end - at,
                        Hears::Perhaps => part.perhaps += end - at,
                        Hears::Yes => {}
                    }
                }
            }
            at = end;
        }
    }

    fn tells(&mut self, now: i64, local: impl Fn(i64) -> i64) -> Option<News> {
        let mut news = News::default();
        for (minute, parts) in &mut self.minutes {
            for (part, kind) in parts.iter_mut().zip([Of::NoKeyboard, Of::NoMouse]) {
                if part.long <= PART || std::mem::replace(&mut part.is_told, true) {
                    continue;
                }
                if let Some(when) = When::of(minute * MINUTE, &local) {
                    let day = news.days.entry(when.day).or_default();
                    day.of_mut(kind).add(when.minute, when.minute + 1);
                }
            }
        }
        let now = now.div_euclid(MINUTE);
        // What is over gets no more than it has, but where that is not known yet.
        let is_open = |parts: &[Part; 2]| parts.iter().any(|p| p.perhaps > 0 && !p.is_told);
        self.minutes
            .retain(|minute, parts| *minute == now || is_open(parts));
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
                let news = self.missing.goes(now, refused, (front, false), |at| at);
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

    /// What is not known yet is added once it is, to what there was, and once only.
    #[test]
    fn what_comes_out_later_is_added_to_what_is_known() {
        let keyboard = Deaf {
            keyboard: true,
            ..NONE
        };
        // The same 16 seconds are not missing twice because of two reasons.
        let mut trial = Trial::default();
        trial.goes(16, keyboard, Hears::Perhaps);
        trial.goes(0, keyboard, Hears::No);
        trial.goes(44, NONE, Hears::Yes);
        assert!(trial.keyboard.is_empty() && trial.mouse.is_empty());
        // 20 seconds are known, 20 are not before the minute is over.
        let mut trial = Trial::default();
        trial.goes(20, NONE, Hears::No);
        trial.goes(20, NONE, Hears::Yes);
        trial.goes(25, NONE, Hears::Perhaps);
        assert!(trial.keyboard.is_empty());
        trial.goes(0, NONE, Hears::No);
        assert_eq!(trial.keyboard, [10]);
        assert_eq!(trial.mouse, [10]);
        // Of another window it says nothing.
        let mut trial = Trial::default();
        trial.goes(40, NONE, Hears::Perhaps);
        let now = Clocks {
            shown: START + trial.at,
            on: trial.at,
        };
        let news = trial.missing.goes(now, NONE, (Hears::No, true), |at| at);
        assert_eq!(news, None);
        trial.goes(15, NONE, Hears::No);
        assert!(trial.keyboard.is_empty());
        let mut front = Front::default();
        let mut is_new = |window| {
            front.look(window, Level::Unknown, 0, 0);
            front.is_new()
        };
        assert_eq!([7, 7, 8].map(&mut is_new), [true, false, true]);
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
        let mut goes = |now| {
            missing
                .goes(now, NONE, (Hears::No, false), |at| at)
                .is_some()
        };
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
        front.hears(97_010);
        assert_eq!(look(&mut front), Hears::No, "that was of the one before");
        front.hears(97_200);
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

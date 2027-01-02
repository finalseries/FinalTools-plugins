//! What is done with the keyboard, the mouse and the touchpad, as numbers and nothing else: no order, no time of its own, no
//! place (AS-SAFE-05). [`Counter`] says what counts as once, [`deaf`] when nothing could be counted, and [`ears`] asks Windows.

pub mod deaf;
#[allow(unsafe_code)]
pub mod ears;
pub mod keys;
pub mod path;

use std::collections::HashMap;

use crate::stats::day::{Count, Counts, Keys, News};
use crate::stats::when::When;
use keys::{Raw, Which};
use path::{Ground, Path};

/// A key that is held says so again and again, each time within this (AS-REQ-302): the longest there is in the settings of
/// Windows is two seconds. One that says nothing for longer was let go of where nobody heard it (AS-EDGE-301).
const HELD: i64 = 3_000;

/// Counts since it was last asked. What is held is known only here, and only until it is let go of.
#[derive(Debug, Default)]
pub struct Counter {
    /// By the keyboard as well: two people may press the same key (AS-REQ-307).
    held: HashMap<(isize, Which), i64>,
    path: Path,
    counts: Counts,
    keys: Keys,
}

impl Counter {
    /// `on` is by the clock that nobody can set. `place` gives where a key with such a name is.
    pub fn key(
        &mut self,
        keyboard: isize,
        raw: Raw,
        is_down: bool,
        on: i64,
        place: impl Fn(u16) -> u16,
    ) {
        let Some(which) = keys::which(raw, place) else {
            return;
        };
        if !is_down {
            self.held.remove(&(keyboard, which));
            return;
        }
        let before = self.held.insert((keyboard, which), on);
        if before.is_none_or(|before| on - before > HELD) {
            self.counts.more(Count::Keys, 1);
            let of = self.keys.entry(which.number()).or_default();
            *of = of.saturating_add(1);
        }
    }

    /// A button of the mouse goes down, by where it is on the mouse (AS-REQ-309).
    pub fn clicks(&mut self, button: Count) {
        self.counts.more(button, 1);
    }

    /// In parts of 120 of a notch, up or to the right where it is more than 0. The one direction takes nothing from the other
    /// (AS-REQ-310).
    pub fn scrolls(&mut self, by: i16, is_across: bool) {
        let of = match (is_across, by > 0) {
            (false, true) => Count::ScrollUp,
            (false, false) => Count::ScrollDown,
            (true, true) => Count::ScrollRight,
            (true, false) => Count::ScrollLeft,
        };
        self.counts.more(of, by.unsigned_abs().into());
    }

    pub fn moves(&mut self, to: (i32, i32), screens: &[Ground]) {
        let long = self.path.moves(to, screens);
        self.counts.more(Count::Distance, long);
    }

    /// What is held may be let go of without a word, and the pointer may be somewhere else when it is heard of again
    /// (AS-EDGE-302, 310).
    pub fn lets_go(&mut self) {
        self.held.clear();
        self.path.lets_go();
    }

    /// The screens are others now.
    pub fn lets_go_of_the_pointer(&mut self) {
        self.path.lets_go();
    }

    /// Nobody lets go of the keys of a keyboard that is not there any more (AS-EDGE-304).
    pub fn is_gone(&mut self, keyboard: isize) {
        self.held.retain(|(of, _), _| *of != keyboard);
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    /// What was counted since the last time, all of it in that hour.
    pub fn takes(&mut self, when: When) -> Option<News> {
        if self.is_empty() {
            return None;
        }
        let mut news = News::default();
        let day = news.days.entry(when.day).or_default();
        let counts = std::mem::take(&mut self.counts);
        day.hours.insert(when.hour(), counts);
        let keys = std::mem::take(&mut self.keys);
        if !keys.is_empty() {
            news.keys.insert(when.day, keys);
        }
        Some(news)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::day::Day;

    const WHEN: When = When {
        day: Day(20_820),
        minute: 14 * 60 + 59,
    };

    struct Trial {
        counter: Counter,
        on: i64,
    }

    impl Trial {
        fn new() -> Trial {
            let counter = Counter::default();
            Trial { counter, on: 1_000 }
        }

        fn key(&mut self, make: u16, is_down: bool) {
            self.key_of(1, make, is_down);
        }

        fn key_of(&mut self, keyboard: isize, make: u16, is_down: bool) {
            let raw = Raw {
                make,
                name: make + 0x20,
                ..Raw::default()
            };
            self.counter.key(keyboard, raw, is_down, self.on, |_| 0);
        }

        fn types(&mut self, make: u16, times: u32) {
            for _ in 0..times {
                self.key(make, true);
                self.on += 30;
                self.key(make, false);
                self.on += 30;
            }
        }

        fn says(&mut self) -> (Counts, Keys) {
            let Some(mut news) = self.counter.takes(WHEN) else {
                return Default::default();
            };
            let mut day = news.days.remove(&WHEN.day).unwrap();
            assert!(news.days.is_empty() && day.programs.is_empty());
            let counts = day.hours.remove(&14).unwrap();
            let keys = news.keys.remove(&WHEN.day).unwrap_or_default();
            assert_eq!(counts.get(Count::Keys), keys.values().sum::<u64>());
            (counts, keys)
        }
    }

    /// AS-REQ-301 to 303, AS-EDGE-303.
    #[test]
    fn a_key_counts_once_however_long_it_is_held() {
        let mut trial = Trial::new();
        trial.types(0x1E, 100);
        // Ten minutes, thirty times a second, and the first time after the longest there is.
        trial.key(0x1E, true);
        trial.on += 1_000;
        for _ in 0..600 * 30 {
            trial.key(0x1E, true);
            trial.on += 33;
        }
        trial.key(0x1E, false);
        for _ in 0..10 {
            trial.key(0x1D, true);
            trial.types(0x2E, 1);
            trial.key(0x1D, false);
        }
        let keys = trial.says().1;
        assert_eq!(keys, Keys::from([(0x1E, 101), (0x2E, 10), (0x1D, 10)]));
        assert_eq!(trial.says(), Default::default(), "each is said once");
    }

    /// AS-EDGE-301, 302, 304.
    #[test]
    fn no_key_is_lost_because_nobody_heard_that_it_was_let_go() {
        // Where it is known that nothing is heard.
        let mut trial = Trial::new();
        trial.key(0x1E, true);
        trial.counter.lets_go();
        trial.on += 50;
        trial.types(0x1E, 5);
        assert_eq!(trial.says().1[&0x1E], 6);
        // And where it is not.
        trial.key(0x1E, true);
        trial.on += HELD + 1;
        trial.types(0x1E, 5);
        assert_eq!(trial.says().1[&0x1E], 6);
        // It is pulled out, and only that one.
        trial.key_of(1, 0x1E, true);
        trial.key_of(2, 0x1E, true);
        trial.counter.is_gone(1);
        trial.on += 10;
        trial.key_of(1, 0x1E, true);
        trial.key_of(2, 0x1E, true);
        assert_eq!(trial.says().1[&0x1E], 3);
    }

    /// AS-REQ-306.
    #[test]
    fn keys_that_are_not_known_are_counted_together() {
        let mut trial = Trial::new();
        for make in [0x7F, 0x60, 0x61] {
            trial.types(make, 10);
        }
        // One of them is held, and is no other one each time.
        trial.key(0x7F, true);
        trial.on += 30;
        trial.key(0x60, true);
        trial.key(0x7F, true);
        assert_eq!(trial.says().1, Keys::from([(keys::OTHER, 32)]));
    }

    /// AS-REQ-308, 310, AS-EDGE-305.
    #[test]
    fn clicks_and_notches_add_up() {
        let mut trial = Trial::new();
        let counter = &mut trial.counter;
        (0..3).for_each(|_| counter.clicks(Count::Left));
        counter.clicks(Count::Back);
        (0..10).for_each(|_| counter.scrolls(-120, false));
        (0..4).for_each(|_| counter.scrolls(120, false));
        (0..3).for_each(|_| counter.scrolls(120, true));
        (0..120).for_each(|_| counter.scrolls(-1, false));
        counter.scrolls(i16::MIN, true);
        let counts = trial.says().0;
        let all = [
            (Count::Left, 3),
            (Count::Back, 1),
            (Count::ScrollDown, 11 * 120),
            (Count::ScrollUp, 4 * 120),
            (Count::ScrollRight, 3 * 120),
            (Count::ScrollLeft, 1 << 15),
        ];
        assert_eq!(counts, Counts::of(&all));
    }

    /// AS-REQ-312, and that no place is kept for the next time.
    #[test]
    fn the_way_of_the_pointer_is_added_up() {
        let screens = [Ground::new([0, 0, 1000, 1000], (250, 250), 1.)];
        let mut trial = Trial::new();
        for x in 0..=400 {
            trial.counter.moves((x, 10), &screens);
        }
        trial.counter.lets_go();
        trial.counter.moves((900, 900), &screens);
        assert_eq!(trial.says().0.get(Count::Distance), 100_000);
    }
}

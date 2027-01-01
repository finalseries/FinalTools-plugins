//! Ctrl pressed twice, the second time for longer: told from everything else Ctrl is pressed for.

/// How long the first press may take, and how long after it the second one begins. In milliseconds.
const SHORT: u32 = 300;
const SOON: u32 = 300;

/// Of a key no more is known here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The one on the right, or the one on the left.
    Ctrl {
        right: bool,
    },
    Esc,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Nothing,
    /// It is down for the second time.
    Twice,
    /// Ctrl is pressed for something else.
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Up,
    /// Down for the first time, since then.
    Once {
        right: bool,
        at: u32,
    },
    /// Up again, since then.
    Between {
        right: bool,
        at: u32,
    },
    Twice {
        right: bool,
    },
    /// Down for something else, until it is let go.
    Used,
}

#[derive(Debug, Default)]
pub struct Taps(State);

impl Taps {
    /// `at` is Windows' time of it, which begins anew after 49 days.
    pub fn press(&mut self, key: Key, is_down: bool, at: u32) -> Turn {
        let Key::Ctrl { right } = key else {
            return match is_down {
                true => self.other(),
                // It went down before Ctrl did.
                false => Turn::Nothing,
            };
        };
        let (new, turn) = match (self.0, is_down) {
            (
                State::Between {
                    right: was,
                    at: then,
                },
                true,
            ) if was == right && at.wrapping_sub(then) <= SOON => {
                (State::Twice { right }, Turn::Twice)
            }
            (State::Up | State::Between { .. }, true) => (State::Once { right, at }, Turn::Nothing),
            (State::Once { right: was, .. }, true) if was != right => (State::Used, Turn::Nothing),
            // Both are down: when the one is let go would not be known.
            (State::Twice { right: was }, true) if was != right => (State::Used, Turn::Other),
            (State::Twice { right: was }, false) if was != right => (self.0, Turn::Nothing),
            // It repeats for as long as it is down.
            (down, true) => (down, Turn::Nothing),
            (
                State::Once {
                    right: was,
                    at: then,
                },
                false,
            ) if was == right && at.wrapping_sub(then) <= SHORT => {
                (State::Between { right, at }, Turn::Nothing)
            }
            (_, false) => (State::Up, Turn::Nothing),
        };
        self.0 = new;
        turn
    }

    /// Another key, a button or the wheel.
    pub fn other(&mut self) -> Turn {
        self.0 = match self.0 {
            State::Up | State::Between { .. } => State::Up,
            _ => State::Used,
        };
        Turn::Other
    }

    /// Whether it is down for the second time, and nothing else was pressed since.
    pub fn is_twice(&self) -> bool {
        matches!(self.0, State::Twice { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Key = Key::Ctrl { right: false };
    const RIGHT: Key = Key::Ctrl { right: true };

    /// Whether the last of these was the second press.
    fn is_twice(all: &[(Key, bool, u32)]) -> bool {
        let mut taps = Taps::default();
        let turns: Vec<_> = all
            .iter()
            .map(|(k, d, at)| taps.press(*k, *d, *at))
            .collect();
        let (last, before) = turns.split_last().unwrap();
        assert!(!before.contains(&Turn::Twice));
        assert_eq!(*last == Turn::Twice, taps.is_twice());
        taps.is_twice()
    }

    #[test]
    fn only_two_presses_of_the_same_are_two() {
        let (down, up) = (true, false);
        assert!(is_twice(&[
            (LEFT, down, 0),
            (LEFT, up, 90),
            (LEFT, down, 200)
        ]));
        assert!(is_twice(&[
            (RIGHT, down, 0),
            (RIGHT, up, 90),
            (RIGHT, down, 200)
        ]));
        // While the clock begins anew.
        let late = u32::MAX - 50;
        assert!(is_twice(&[
            (LEFT, down, late),
            (LEFT, up, 20),
            (LEFT, down, 120)
        ]));
        // The third one may be the second.
        let slow = [(LEFT, down, 0), (LEFT, up, 90), (LEFT, down, 900)];
        assert!(!is_twice(&slow));
        assert!(is_twice(
            &[&slow[..], &[(LEFT, up, 980), (LEFT, down, 1_100)]].concat()
        ));

        // Held for long, one and the other, and what repeats.
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (LEFT, up, 400),
            (LEFT, down, 500)
        ]));
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (LEFT, up, 90),
            (RIGHT, down, 200)
        ]));
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (RIGHT, down, 50),
            (RIGHT, up, 90),
            (RIGHT, down, 120)
        ]));
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (LEFT, down, 100),
            (LEFT, down, 200)
        ]));
    }

    #[test]
    fn with_another_key_it_is_for_that() {
        let (down, up) = (true, false);
        let c = Key::Other;
        // Ctrl+C and Ctrl+V, one right after the other, whichever is let go first.
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (c, down, 40),
            (LEFT, up, 80),
            (c, up, 90),
            (LEFT, down, 180),
        ]));
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (c, down, 40),
            (LEFT, down, 60),
            (LEFT, up, 80),
            (LEFT, down, 180),
        ]));
        assert!(!is_twice(&[
            (LEFT, down, 0),
            (LEFT, up, 50),
            (c, down, 80),
            (LEFT, down, 120)
        ]));
        // A letter that was still down is none of it.
        assert!(is_twice(&[
            (LEFT, down, 0),
            (c, up, 20),
            (LEFT, up, 50),
            (LEFT, down, 120)
        ]));

        let mut taps = Taps::default();
        for (is_down, at) in [(down, 0), (up, 50), (down, 120)] {
            taps.press(LEFT, is_down, at);
        }
        assert!(taps.is_twice());
        // It repeats, and then the other one comes as well.
        assert_eq!(taps.press(LEFT, down, 130), Turn::Nothing);
        assert_eq!(taps.press(RIGHT, down, 140), Turn::Other);
        assert!(!taps.is_twice());
        for (is_down, at) in [(up, 150), (down, 200), (up, 250), (down, 300)] {
            taps.press(LEFT, is_down, at);
        }
        assert!(taps.is_twice());
        assert_eq!(taps.press(c, down, 350), Turn::Other);
        assert!(!taps.is_twice());
        // It is not the first of two before it was let go.
        taps.press(LEFT, down, 360);
        taps.press(LEFT, up, 370);
        assert_eq!(taps.press(LEFT, down, 400), Turn::Nothing);
    }
}

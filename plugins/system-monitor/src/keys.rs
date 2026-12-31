//! The one combination of keys that brings the window up from anywhere (SM-REQ-927 to 934). Which there are is a list, so
//! that one is a choice of the settings like any other. Nothing here listens to a keyboard: Windows is asked for the
//! combination, and says when it was pressed.

#[allow(unsafe_code)]
pub mod layouts;

use serde::{Deserialize, Serialize};

use crate::settings::Choice;
use crate::words::{self, Word};

/// Ctrl, Alt and Shift.
pub type With = [bool; 3];

const WITHS: [With; 4] = [
    [true, true, false],
    [true, false, true],
    [false, true, true],
    [true, true, true],
];

/// How many keys there are to choose from.
pub const COUNT: usize = 26 + 10 + 11;
const F1: u16 = 0x70;
const F12: u16 = F1 + 11;

macro_rules! choices {
    ($($key:literal)+) => {
        /// What is written on each key.
        pub const NAMES: [&str; COUNT] = [$($key),+];

        /// None, and then all there are: as they are in the file, and as they are shown.
        pub static CHOICES: [Choice; 1 + 4 * COUNT] = [
            Choice { raw: "\"off\"", name: words::OFF },
            $(choices!(= "Ctrl+Alt+", $key),)+
            $(choices!(= "Ctrl+Shift+", $key),)+
            $(choices!(= "Alt+Shift+", $key),)+
            $(choices!(= "Ctrl+Alt+Shift+", $key),)+
        ];
    };
    (= $with:literal, $key:literal) => {
        Choice {
            raw: concat!("\"", $with, $key, "\""),
            name: Word::of_keys(concat!($with, $key)),
        }
    };
}

choices! {
    "A" "B" "C" "D" "E" "F" "G" "H" "I" "J" "K" "L" "M" "N" "O" "P" "Q" "R" "S" "T" "U" "V" "W" "X" "Y" "Z"
    "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"
    "F1" "F2" "F3" "F4" "F5" "F6" "F7" "F8" "F9" "F10" "F11"
}

/// One of [`CHOICES`], and not the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "u8", try_from = "u8")]
pub struct Keys(u8);

impl From<Keys> for u8 {
    fn from(keys: Keys) -> u8 {
        keys.0
    }
}

/// What the other process says is no more than a number until it is known to be one of them.
impl TryFrom<u8> for Keys {
    type Error = &'static str;

    fn try_from(choice: u8) -> Result<Keys, &'static str> {
        Keys::of_choice(choice.into()).ok_or("no combination of keys")
    }
}

/// Why something that was pressed is none of them (SM-REQ-929).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Fewer than two of Ctrl, Alt and Shift.
    TooFew,
    Other,
    F12,
    Windows,
}

impl No {
    pub fn word(self) -> Word {
        match self {
            No::TooFew => words::KEYS_TOO_FEW,
            No::Other => words::KEYS_OTHER,
            No::F12 => words::KEYS_F12,
            No::Windows => words::KEYS_WINDOWS,
        }
    }
}

/// Why Windows does not give one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotKeys {
    /// Another program has it, or Windows itself.
    Taken,
    /// For another reason, which is Windows' number.
    Refused(i32),
    /// Windows is not even asked: with a layout this person has, this is written with it (SM-EDGE-909).
    Writes(char),
}

impl NotKeys {
    pub fn why(self) -> gpui::SharedString {
        match self {
            NotKeys::Taken => words::KEYS_TAKEN.text(),
            NotKeys::Refused(_) => words::KEYS_REFUSED.text(),
            NotKeys::Writes(what) => words::KEYS_WRITE.with(&[&what.to_string()]),
        }
    }
}

impl Keys {
    /// By Windows' number of the key.
    pub fn of(with: With, key: u16) -> Result<Keys, No> {
        let at = match key {
            0x41..=0x5a => key - 0x41,
            0x30..=0x39 => 26 + key - 0x30,
            F1..F12 => 36 + key - F1,
            F12 => return Err(No::F12),
            _ => return Err(No::Other),
        };
        let with = WITHS.iter().position(|w| *w == with);
        let with = with.ok_or(No::TooFew)?;
        Ok(Keys((1 + with * COUNT + usize::from(at)) as u8))
    }

    /// Ctrl, Alt and the letter at that place.
    #[cfg(test)]
    pub const fn first(letter: u8) -> Keys {
        Keys(1 + letter)
    }

    /// By its place in [`CHOICES`].
    pub fn of_choice(choice: usize) -> Option<Keys> {
        let choice = u8::try_from(choice).ok()?;
        (1..CHOICES.len())
            .contains(&choice.into())
            .then_some(Keys(choice))
    }

    pub fn choice(self) -> usize {
        self.0.into()
    }

    pub fn word(self) -> Word {
        CHOICES[self.choice()].name
    }

    pub fn with(self) -> With {
        WITHS[(self.choice() - 1) / COUNT]
    }

    /// Windows' number of the key.
    pub fn key(self) -> u16 {
        key((self.choice() - 1) % COUNT)
    }
}

/// Windows' number of the one at that place in [`NAMES`].
pub fn key(at: usize) -> u16 {
    let at = at as u16;
    match at {
        0..26 => 0x41 + at,
        26..36 => 0x30 + at - 26,
        _ => F1 + at - 36,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_what_it_is_called() {
        for (n, choice) in CHOICES.iter().enumerate().skip(1) {
            let keys = Keys::of_choice(n).unwrap();
            assert_eq!(Keys::of(keys.with(), keys.key()), Ok(keys));
            let mut text = String::new();
            for (is, name) in keys.with().iter().zip(["Ctrl+", "Alt+", "Shift+"]) {
                text.push_str(if *is { name } else { "" });
            }
            text.push_str(match keys.key() {
                key @ (0x30..=0x39 | 0x41..=0x5a) => {
                    NAMES.iter().find(|n| n.as_bytes() == [key as u8]).unwrap()
                }
                key => NAMES[36 + usize::from(key - F1)],
            });
            assert_eq!(choice.raw, format!("\"{text}\""));
        }
        assert_eq!(CHOICES.len(), 189);
        assert_eq!((Keys::of_choice(0), Keys::of_choice(189)), (None, None));
    }

    /// The other process may say any number.
    #[test]
    fn a_number_that_is_none_of_them_is_not_read_as_one() {
        for n in 0..=u8::MAX {
            let read = serde_json::from_str::<Keys>(&n.to_string()).ok();
            assert_eq!(read, Keys::of_choice(n.into()), "{n}");
        }
        let last = Keys::of_choice(188).unwrap();
        assert_eq!(serde_json::to_string(&last).unwrap(), "188");
    }

    #[test]
    fn what_is_not_allowed_is_told_apart() {
        let both = [true, true, false];
        let m = u16::from(b'M');
        assert!(Keys::of(both, m).is_ok());
        for few in [[false; 3], [true, false, false], [false, false, true]] {
            assert_eq!(Keys::of(few, m), Err(No::TooFew));
        }
        assert_eq!(Keys::of(both, 0x7b), Err(No::F12));
        // Escape, the number 1 of the block beside the letters, F13.
        for other in [0x1b, 0x61, 0x7c] {
            assert_eq!(Keys::of(both, other), Err(No::Other));
        }
    }
}

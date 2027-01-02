//! Which key it is: always the one at that place of the keyboard, whatever is written on it and whatever it types
//! (AS-REQ-304). Of a key that is not known here nothing is kept but that there was one (AS-REQ-306).

/// What stands for all keys that are not known here.
pub const OTHER: u16 = 0;
/// Those behind `0xE0`, as the keyboard says them.
const E0: u16 = 0xE000;
const PAUSE: u16 = 0xE11D;
const PRINT: u16 = E0 | 0x37;
const NUM_LOCK: u16 = 0x45;

/// What is not a key of its own, by what Windows calls it: what is typed without any, by a program.
const PACKET: u16 = 0xE7;
/// Windows has no name for it.
const NONE: u16 = 0xFF;

/// A key as Windows says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Raw {
    /// By its place. 0 from a program that only gave the name.
    pub make: u16,
    pub e0: bool,
    pub e1: bool,
    pub name: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Key(u16),
    /// Not known here. What is in it only tells one that is held from another, and goes nowhere.
    Other(Raw),
}

impl Which {
    /// What it is counted as.
    pub fn number(self) -> u16 {
        match self {
            Which::Key(key) => key,
            Which::Other(_) => OTHER,
        }
    }
}

/// None for what a keyboard says beside a key, and nobody pressed. `place` gives where a key with such a name is.
pub fn which(raw: Raw, place: impl Fn(u16) -> u16) -> Option<Which> {
    if raw.name == PACKET {
        // What stands for its place is a letter of the text, so not even that it was the same one is looked at.
        return Some(Which::Other(Raw {
            name: PACKET,
            ..Raw::default()
        }));
    }
    let low = raw.make & 0x7F;
    if raw.name >= NONE {
        // Around the keys that were added to the first keyboards, as if Shift was pressed or let go of, and the end of Pause.
        let is_shift = raw.e0 && matches!(low, 0x2A | 0x36);
        if is_shift || !raw.e0 && low == NUM_LOCK || raw.make == NONE {
            return None;
        }
    }
    let code = match (raw.make, raw.e0, raw.e1) {
        (0, ..) => place(raw.name),
        // The Ctrl that Windows adds to AltGr.
        (0x21D, ..) => return None,
        (make, _, true) => 0xE100 | make,
        (make, true, _) => E0 | make,
        (make, ..) => make,
    };
    let key = match code {
        // With Alt or Ctrl held the same keys say something else.
        0x54 => PRINT,
        0xE046 => PAUSE,
        0xE045 => NUM_LOCK,
        code => code,
    };
    Some(match is_known(key) {
        true => Which::Key(key),
        false => Which::Other(raw),
    })
}

/// Those of the keyboards that are sold, with what Japanese, Korean and Brazilian ones have besides, and the usual keys for
/// music and the like.
pub fn is_known(key: u16) -> bool {
    match key {
        PAUSE => true,
        E0.. => matches!(
            key & 0xFF,
            0x10 | 0x19 | 0x1C | 0x1D | 0x20..=0x22 | 0x24 | 0x2E | 0x30 | 0x32 | 0x35 | 0x37
                | 0x38 | 0x47..=0x49 | 0x4B | 0x4D | 0x4F..=0x53 | 0x5B..=0x5F | 0x63
                | 0x65..=0x6D
        ),
        _ => matches!(
            key,
            0x01..=0x53 | 0x56..=0x59 | 0x64..=0x6E | 0x70..=0x73 | 0x76 | 0x79 | 0x7B | 0x7D | 0x7E
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(make: u16, e0: bool, name: u16) -> Raw {
        Raw {
            make,
            e0,
            e1: false,
            name,
        }
    }

    fn of(raw: Raw) -> Option<u16> {
        which(raw, |_| 0).map(Which::number)
    }

    /// AS-REQ-304.
    #[test]
    fn a_key_is_the_one_at_its_place() {
        // The same place with an English and a French keyboard.
        assert_eq!(of(raw(0x10, false, 0x51)), Some(0x10));
        assert_eq!(of(raw(0x10, false, 0x41)), Some(0x10));
        let apart = [
            // Left and right Shift, Ctrl, Alt and Windows, whatever Windows calls them.
            raw(0x2A, false, 0x10),
            raw(0x36, false, 0x10),
            raw(0x1D, false, 0x11),
            raw(0x1D, true, 0x11),
            raw(0x38, false, 0x12),
            raw(0x38, true, 0x12),
            raw(0x5B, true, 0x5B),
            raw(0x5C, true, 0x5C),
            // Both 1, both Enter, and End, which is where the other 1 is.
            raw(0x02, false, 0x31),
            raw(0x4F, false, 0x61),
            raw(0x4F, true, 0x23),
            raw(0x1C, false, 0x0D),
            raw(0x1C, true, 0x0D),
        ];
        let all: std::collections::BTreeSet<_> = apart.into_iter().map(of).collect();
        assert_eq!(all.len(), apart.len());
        assert!(!all.contains(&Some(OTHER)) && !all.contains(&None));
        // Without Num Lock the same key has another name.
        assert_eq!(of(raw(0x4F, false, 0x23)), of(raw(0x4F, false, 0x61)));
    }

    #[test]
    fn what_goes_with_a_key_is_none() {
        for shift in [0x2A, 0xAA, 0x36, 0xB6] {
            assert_eq!(of(raw(shift, true, 0xFF)), None);
        }
        let pause = Raw {
            e1: true,
            ..raw(0x1D, false, 0x13)
        };
        assert_eq!(of(pause), Some(PAUSE));
        assert_eq!(of(raw(0x45, false, 0xFF)), None);
        assert_eq!(of(raw(0x46, true, 0x03)), Some(PAUSE));
        assert_eq!(of(raw(0x45, false, 0x90)), Some(NUM_LOCK));
        assert_eq!(of(raw(0x37, true, 0x2C)), of(raw(0x54, false, 0x2C)));
        assert_eq!(of(raw(0x21D, false, 0xA2)), None);
        // More keys at once than the keyboard can tell apart.
        assert_eq!(of(raw(0xFF, false, 0xFF)), None);
    }

    /// AS-REQ-306, AS-SAFE-05: nothing says which one it was, and least of all what was typed.
    #[test]
    fn what_is_not_known_is_only_another_key() {
        for it in [
            raw(0x7F, false, 0xFF),
            raw(0x11, true, 0xFF),
            raw(0x200, false, 0x07),
            raw(0, false, 0x07),
        ] {
            assert_eq!(of(it), Some(OTHER));
        }
        let typed = |letter: char| which(raw(letter as u16, false, PACKET), |_| 0);
        assert_eq!(typed('密'), typed('码'));
        assert_eq!(typed('a').map(Which::number), Some(OTHER));
    }

    #[test]
    fn a_program_may_say_only_the_name() {
        let place = |name| match name {
            0x41 => 0x1E,
            0x23 => 0xE04F,
            _ => 0,
        };
        let of = |name| which(raw(0, false, name), place).map(Which::number);
        assert_eq!(of(0x41), Some(0x1E));
        assert_eq!(of(0x23), Some(0xE04F));
        assert_eq!(of(0x97), Some(OTHER));
    }
}

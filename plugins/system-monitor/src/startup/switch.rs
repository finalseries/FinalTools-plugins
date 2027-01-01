//! Whether something is switched on, in the form in which Windows saves that: a value under `StartupApproved` with the name
//! of what it is about. There is no documentation of it. What is known here was compared with the switches of Windows'
//! settings, and with what Windows started at the next sign-in (docs/system-monitor-m7.md). Everything else is not guessed
//! at (SM-REQ-704).

/// What is saved for one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// Nothing: then it is on (SM-REQ-703).
    None,
    /// The type of the value, and its content.
    Value(u32, Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    /// Something is saved, and nobody here knows what it means.
    Unsure,
}

/// `REG_BINARY`.
pub const BINARY: u32 = 3;
pub const LONG: usize = 12;

/// The lowest bit of the first byte: it is switched off.
const IS_OFF: u8 = 1;
/// The next one, which Task Manager sets for all it lists as soon as it is opened. It is always written with a switch off,
/// as what was written here would otherwise be something else after that, and no longer known to be from here.
const IS_LISTED: u8 = 2;
/// The bits that are known. Nothing about being on or off is in the third; with the next, Windows' settings show the
/// switch but do not let it be used, and why is not known.
const KNOWN: u8 = 7;

/// What Task Manager writes for one that is switched on.
pub const ON: [u8; LONG] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The same for one that is switched off at that time, in tenths of microseconds since 1601.
pub fn off(at: u64) -> [u8; LONG] {
    let mut bytes = [0; LONG];
    bytes[0] = IS_LISTED | IS_OFF;
    bytes[4..].copy_from_slice(&at.to_le_bytes());
    bytes
}

impl Saved {
    pub fn of(bytes: &[u8]) -> Saved {
        Saved::Value(BINARY, bytes.to_vec())
    }

    pub fn switch(&self) -> Switch {
        let Saved::Value(kind, bytes) = self else {
            return Switch::On;
        };
        // Four bytes of what it is, and eight of when it was switched off.
        match bytes[..] {
            [0..=KNOWN, 0, 0, 0, ..] if *kind == BINARY && bytes.len() == LONG => {
                match bytes[0] & IS_OFF {
                    0 => Switch::On,
                    _ => Switch::Off,
                }
            }
            _ => Switch::Unsure,
        }
    }

    fn first(&self) -> u8 {
        match self {
            Saved::None => 0,
            Saved::Value(_, bytes) => bytes.first().copied().unwrap_or(0),
        }
    }

    /// The same switched off at that time. As Windows does it, the other bits stay as they are.
    pub fn turned_off(&self, at: u64) -> Saved {
        let mut bytes = off(at);
        bytes[0] |= self.first();
        Saved::of(&bytes)
    }

    /// The same switched on.
    pub fn turned_on(&self) -> Saved {
        let mut bytes = ON;
        bytes[0] = self.first() & !IS_OFF;
        Saved::of(&bytes)
    }
}

/// How a task of a packaged program is, by the numbers of `StartupTaskState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    On,
    Off,
    /// Somebody who looks after this computer has settled it.
    Managed,
    Unsure,
}

impl Task {
    /// One that is to be on by its package `is_waiting` for the person to open the program for the first time, or to switch
    /// it on in Windows' settings. Until then those show it as off. What is there but is no number is `None`, and
    /// `is_waiting` is `None` too where there is nothing.
    pub fn of(state: Option<u32>, is_waiting: Option<Option<u32>>) -> Task {
        match (state, is_waiting) {
            (Some(0 | 1), _) => Task::Off,
            (Some(2), None | Some(Some(0))) => Task::On,
            (Some(2), Some(Some(1))) => Task::Off,
            (Some(3 | 4), _) => Task::Managed,
            _ => Task::Unsure,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known_is_on_or_off() {
        assert_eq!(Saved::None.switch(), Switch::On);
        assert_eq!(Saved::of(&ON).switch(), Switch::On);
        assert_eq!(Saved::of(&off(u64::MAX)).switch(), Switch::Off);
        for first in 0..=255 {
            let mut bytes = ON;
            bytes[0] = first;
            let expected = match first {
                0 | 2 | 4 | 6 => Switch::On,
                1 | 3 | 5 | 7 => Switch::Off,
                _ => Switch::Unsure,
            };
            assert_eq!(Saved::of(&bytes).switch(), expected, "{first}");
        }
        let mut odd = ON;
        odd[2] = 1;
        for bytes in [
            &[][..],
            &[2],
            &ON[..11],
            &[ON.as_slice(), &[0]].concat(),
            &odd,
        ] {
            assert_eq!(Saved::of(bytes).switch(), Switch::Unsure, "{bytes:?}");
        }
        assert_eq!(Saved::Value(1, ON.to_vec()).switch(), Switch::Unsure);
    }

    #[test]
    fn only_the_switch_is_turned() {
        let of = |first| {
            let mut bytes = ON;
            bytes[0] = first;
            Saved::of(&bytes)
        };
        for (on, off) in [(0, 1), (2, 3), (4, 5), (6, 7)] {
            assert_eq!(of(off).turned_on(), of(on));
            let turned = of(on).turned_off(9);
            assert_eq!(turned.switch(), Switch::Off);
            assert_eq!(turned.first(), off | IS_LISTED);
            assert_eq!(turned.turned_on().switch(), Switch::On);
        }
        assert_eq!(Saved::None.turned_off(9), Saved::of(&off(9)));
    }

    #[test]
    fn a_state_no_one_knows_is_not_guessed() {
        let (none, waits, no_number) = (None, Some(Some(1)), Some(None));
        assert_eq!(Task::of(Some(1), none), Task::Off);
        assert_eq!(Task::of(Some(2), none), Task::On);
        assert_eq!(Task::of(Some(2), Some(Some(0))), Task::On);
        assert_eq!(Task::of(Some(2), waits), Task::Off);
        assert_eq!(Task::of(Some(2), no_number), Task::Unsure);
        assert_eq!(Task::of(Some(2), Some(Some(2))), Task::Unsure);
        assert_eq!(Task::of(Some(4), waits), Task::Managed);
        assert_eq!(Task::of(Some(5), none), Task::Unsure);
        assert_eq!(Task::of(None, none), Task::Unsure);
    }
}

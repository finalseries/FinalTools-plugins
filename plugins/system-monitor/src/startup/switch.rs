//! Whether something is switched on, in the form in which Windows saves that: a value under `StartupApproved` with the name
//! of what it is about. There is no documentation of it. What is known here was compared with the switches of Windows'
//! settings (docs/system-monitor-m7.md), and everything else is not guessed at (SM-REQ-704).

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

/// What Windows writes for one that is switched on.
pub const ON: [u8; LONG] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The same for one that is switched off at that time, in tenths of microseconds since 1601.
pub fn off(at: u64) -> [u8; LONG] {
    let mut bytes = [0; LONG];
    bytes[0] = 3;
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
            [2 | 6, 0, 0, 0, ..] if *kind == BINARY && bytes.len() == LONG => Switch::On,
            [3 | 7, 0, 0, 0, ..] if *kind == BINARY && bytes.len() == LONG => Switch::Off,
            _ => Switch::Unsure,
        }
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
    pub fn of(state: Option<u32>) -> Task {
        match state {
            Some(0 | 1) => Task::Off,
            Some(2) => Task::On,
            Some(3 | 4) => Task::Managed,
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
                2 | 6 => Switch::On,
                3 | 7 => Switch::Off,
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
    fn a_state_no_one_knows_is_not_guessed() {
        assert_eq!(Task::of(Some(4)), Task::Managed);
        assert_eq!(Task::of(Some(5)), Task::Unsure);
        assert_eq!(Task::of(None), Task::Unsure);
    }
}

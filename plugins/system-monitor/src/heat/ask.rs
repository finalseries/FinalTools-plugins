//! Has the driver and the service put into place or taken away, for which Windows asks the person.

use super::sys::{self, NotRun};
use super::PROGRAM;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// The service and the driver.
    Install,
    /// The service alone.
    Reader,
    Remove,
    /// The driver alone: the service stays for all else it says.
    RemoveDriver,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Install => "install",
            Verb::Reader => "install-reader",
            Verb::Remove => "remove",
            Verb::RemoveDriver => "remove-driver",
        }
    }

    /// As it is given to the program. What it puts there has a name that Windows keeps, and that is in the language of whoever
    /// has it put there: started like this it does not inherit it.
    fn written(self) -> String {
        match self {
            Verb::Install | Verb::Reader => format!("{} {}", self.word(), lang::tag()),
            Verb::Remove | Verb::RemoveDriver => self.word().to_owned(),
        }
    }
}

/// What became of it. The program that does it says so with the number at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// It counts from the next start of Windows.
    NeedsRestart,
    /// The person did not agree. Nothing was done.
    Refused,
    NotAdministrator,
    Files,
    Driver,
    Service,
    /// Another one is at it.
    Busy,
    /// All else is gone, but the driver would not go: another program uses it, or its own setup failed.
    KeptDriver,
    /// It could not be told whether the driver is there, and whose it is. Nothing was done to it.
    Unsure,
    /// It failed in the middle, and not all is as it was before.
    NotRestored,
    /// The same, and the driver goes only when Windows starts the next time.
    NotRestoredRestart,
    /// It failed in the middle, and all is as it was before from the next start of Windows.
    BackAtRestart,
    /// It could not be run, or did not say.
    Unknown,
}

const CODES: [(Outcome, u32); 12] = [
    (Outcome::Done, 0),
    (Outcome::NeedsRestart, 10),
    (Outcome::NotAdministrator, 11),
    (Outcome::Files, 12),
    (Outcome::Driver, 13),
    (Outcome::Service, 14),
    (Outcome::Busy, 15),
    (Outcome::KeptDriver, 16),
    (Outcome::Unsure, 17),
    (Outcome::NotRestored, 18),
    (Outcome::BackAtRestart, 19),
    (Outcome::NotRestoredRestart, 20),
];

impl Outcome {
    pub fn code(self) -> u32 {
        CODES
            .iter()
            .find(|(o, _)| *o == self)
            .map_or(1, |(_, n)| *n)
    }

    fn of(code: u32) -> Outcome {
        CODES
            .iter()
            .find(|(_, n)| *n == code)
            .map_or(Outcome::Unknown, |(o, _)| *o)
    }

    pub fn is_good(self) -> bool {
        matches!(self, Outcome::Done | Outcome::NeedsRestart)
    }
}

/// Takes until the person has answered and all is done. `owner` is the window the question of Windows belongs to.
pub fn have(verb: Verb, owner: Option<isize>) -> Outcome {
    #[cfg(feature = "trial")]
    if !crate::trial::wants("heat-real") {
        return made_up(verb);
    }
    // No test of a part of this program does anything to the computer it runs on.
    if cfg!(test) {
        return Outcome::Refused;
    }
    let Ok(own) = std::env::current_exe() else {
        return Outcome::Unknown;
    };
    let program = own.with_file_name(PROGRAM);
    match sys::run_as_administrator(program.as_os_str(), &verb.written(), owner) {
        Ok(code) => Outcome::of(code),
        Err(NotRun::Refused) => Outcome::Refused,
        Err(NotRun::Failed | NotRun::Unheard) => Outcome::Unknown,
    }
}

/// Nothing is put into place by a test, unless it is for that.
#[cfg(feature = "trial")]
fn made_up(verb: Verb) -> Outcome {
    crate::trial::say("heat-asked.txt", verb.word());
    crate::trial::number("heat-answer").map_or(Outcome::Refused, Outcome::of)
}

/// The same from the list of programs of Windows, where the program is asked by itself.
pub fn have_own(verb: Verb) -> Outcome {
    let Ok(own) = std::env::current_exe() else {
        return Outcome::Unknown;
    };
    match sys::run_as_administrator(own.as_os_str(), &verb.written(), None) {
        Ok(code) => Outcome::of(code),
        Err(NotRun::Refused) => Outcome::Refused,
        Err(NotRun::Failed | NotRun::Unheard) => Outcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_what_it_was_made_of() {
        for (outcome, _) in CODES {
            assert_eq!(Outcome::of(outcome.code()), outcome);
        }
        // Of a program that broke down.
        assert_eq!(Outcome::of(0xc000_0005), Outcome::Unknown);
        assert_eq!(Outcome::of(Outcome::Unknown.code()), Outcome::Unknown);
    }
}

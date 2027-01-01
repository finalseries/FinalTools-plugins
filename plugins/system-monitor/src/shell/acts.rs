//! What an administrator may do, one thing at a time and each after Windows has asked (C20): whether there is what does it, and
//! why it was not done. What is done is in [`crate::acts`].

use gpui::SharedString;

use super::Shell;
use crate::acts::Outcome;
use crate::words;

/// By the numbers of Windows', what people can do something with, as a sentence without its stop. None when it was done, or is not known not to be.
pub(super) fn why_not_done(of: Outcome) -> Option<SharedString> {
    let word = match of {
        Outcome::Done | Outcome::StillAtIt | Outcome::Ended => return None,
        // Whether it was done nobody said.
        Outcome::Unsure | Outcome::Unknown => return None,
        Outcome::Refused => words::HEAT_REFUSED,
        Outcome::NotInstalled => words::ACT_NO_READER,
        Outcome::NotAdministrator => words::HEAT_NOT_ADMINISTRATOR,
        Outcome::Changed => words::ACT_CHANGED,
        Outcome::Busy => words::SWITCH_WHY_BUSY,
        // Of processes it is told of each ([`crate::stop::beyond`]).
        Outcome::NotDone | Outcome::Before | Outcome::Mixed | Outcome::Process(..) => {
            return Some(words::sentence(&words::LACK_UNKNOWN.text()).into())
        }
        Outcome::Failed(5) => words::ACT_DENIED,
        Outcome::Failed(1051) => words::SERVICE_NEEDED_BY_SOME,
        Outcome::Failed(1052 | 1061) => words::SERVICE_STAYS,
        Outcome::Failed(1053) => words::SERVICE_SILENT,
        Outcome::Failed(1058) => words::SERVICE_DISABLED,
        Outcome::Failed(1060 | 1072) => words::SERVICE_NO_LONGER,
        Outcome::Failed(1068 | 1075) => words::SERVICE_NEEDS_OTHER,
        Outcome::Failed(number) => return Some(words::ACT_FAILED.with(&[&number.to_string()])),
    };
    Some(word.text())
}

impl Shell {
    /// Only where the program is that does it.
    pub(super) fn can_act(&self) -> bool {
        #[cfg(test)]
        if self.has_acts {
            return true;
        }
        self.is_reading_as_administrator() && self.has_reader() == Some(true)
    }
}

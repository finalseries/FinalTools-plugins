//! What changes the computer and needs an administrator: a service is started or stopped, and what is started for every account
//! is switched off or on. Each time it is a program of its own
//! that does this one thing and ends, and each time Windows asks the person first. The service that reads is never told to do
//! anything (SPEC-ADAPTATIONS.md C20).
//!
//! It is the program that was put where only administrators can write ([`crate::heat::setup`]), never the one in the folder of
//! the plug-in: nobody else can have changed what the person agrees to (SM-REQ-121).

#[allow(unsafe_code)]
pub(crate) mod ends;
#[allow(unsafe_code)]
mod services;
mod startup;

use crate::heat::setup;
use crate::heat::sys::{run_as_administrator, NotRun};
use crate::metrics::identity::Identity;
pub use ends::NoEnd;
pub use startup::{NoSwitch, Switch};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// By the name Windows knows it by.
    StartService(Vec<u16>),
    StopService(Vec<u16>),
    Startup(Switch),
    /// These, or none of them.
    End(Vec<Identity>),
}

/// So many letters a program can be given, with room for where it is.
const LONGEST: usize = 32_000;

/// The most of the name of a service that Windows takes.
const NAME: usize = 256;

impl Act {
    /// As it is given to the program: of letters and numbers only, whatever is in the names.
    pub fn written(&self) -> String {
        match self {
            Act::StartService(name) => format!("start-service {}", hex(name)),
            Act::StopService(name) => format!("stop-service {}", hex(name)),
            Act::Startup(of) => of.written(),
            Act::End(all) => ends::written(all),
        }
    }

    /// None for anything that is not written just so.
    pub fn read(with: &[String]) -> Option<Act> {
        if with.first().is_some_and(|what| what == startup::WORD) {
            return Switch::read(&with[1..]).map(Act::Startup);
        }
        if with.first().is_some_and(|what| what == ends::WORD) {
            return ends::read(&with[1..]).map(Act::End);
        }
        let [what, name] = with else { return None };
        let name = of_hex(name).filter(|name| is_name(name, NAME))?;
        match what.as_str() {
            "start-service" => Some(Act::StartService(name)),
            "stop-service" => Some(Act::StopService(name)),
            _ => None,
        }
    }
}

fn is_name(of: &[u16], most: usize) -> bool {
    (1..=most).contains(&of.len()) && !of.contains(&0)
}

fn hex(of: &[u16]) -> String {
    of.iter().map(|unit| format!("{unit:04x}")).collect()
}

fn of_hex(of: &str) -> Option<Vec<u16>> {
    if !of.len().is_multiple_of(4) || !of.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let units = of.as_bytes().chunks(4);
    units
        .map(|unit| u16::from_str_radix(std::str::from_utf8(unit).ok()?, 16).ok())
        .collect()
}

/// What became of it. The program that does it says so with the number at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The person did not agree. Nothing was done.
    Refused,
    /// The program that does it is not in its place.
    NotInstalled,
    NotAdministrator,
    /// It was told to, and is still at it.
    StillAtIt,
    /// It was started, and has ended by itself: some have nothing to do.
    Ended,
    /// It is not what was shown any more, and is as it was.
    Changed,
    /// Somebody else changes something there.
    Busy,
    /// Nobody can say how it is now.
    Unsure,
    /// Nothing was done, and there is nothing to say of why.
    NotDone,
    /// All of the processes had ended by themselves before they were asked to.
    Before,
    /// All have ended, some of them by themselves.
    Mixed,
    /// Of the processes, this one stood in the way, by its place among them. And whether others were ended or asked to end.
    Process(u16, NoEnd, bool),
    /// Windows did not do it, by its number.
    Failed(u32),
    /// It did not say what it has done.
    Unknown,
}

const CODES: [(Outcome, u32); 10] = [
    (Outcome::Done, 0),
    (Outcome::NotAdministrator, 10),
    (Outcome::StillAtIt, 11),
    (Outcome::Ended, 12),
    (Outcome::Changed, 13),
    (Outcome::Busy, 14),
    (Outcome::Unsure, 15),
    (Outcome::NotDone, 16),
    (Outcome::Before, 17),
    (Outcome::Mixed, 18),
];
/// Before a number of Windows'. Its own never have this, nor have those of a program that broke down.
const OF_WINDOWS: u32 = 0x2000_0000;

impl Outcome {
    pub fn code(self) -> u32 {
        if let Outcome::Failed(number) = self {
            return OF_WINDOWS | number & 0xffff;
        }
        if let Outcome::Process(at, why, is_begun) = self {
            return ends::code(at, why, is_begun);
        }
        let own = CODES.iter().find(|(of, _)| *of == self);
        own.map_or(1, |(_, code)| *code)
    }

    fn of(code: u32) -> Outcome {
        if code & 0xffff_0000 == OF_WINDOWS {
            return Outcome::Failed(code & 0xffff);
        }
        if let Some(of_one) = ends::of_code(code) {
            return of_one;
        }
        let own = CODES.iter().find(|(_, of)| *of == code);
        own.map_or(Outcome::Unknown, |(of, _)| *of)
    }
}

impl From<windows::core::Error> for Outcome {
    fn from(why: windows::core::Error) -> Outcome {
        match windows::Win32::Foundation::WIN32_ERROR::from_error(&why) {
            Some(number) => Outcome::Failed(number.0),
            None => Outcome::Unknown,
        }
    }
}

/// Takes until the person has answered and it is done. `owner` is the window the question of Windows belongs to.
pub fn have(act: &Act, owner: Option<isize>) -> Outcome {
    #[cfg(feature = "trial")]
    if !crate::trial::wants("acts-real") {
        crate::trial::say("acts-asked.txt", &act.written());
        return crate::trial::number("acts-answer").map_or(Outcome::Refused, Outcome::of);
    }
    // No test of a part of this program does anything to the computer it runs on.
    if cfg!(test) {
        return Outcome::Refused;
    }
    let Some(program) = setup::program().filter(|program| program.is_file()) else {
        return Outcome::NotInstalled;
    };
    match run_as_administrator(program.as_os_str(), &act.written(), owner) {
        Ok(code) => Outcome::of(code),
        Err(NotRun::Refused) => Outcome::Refused,
        Err(NotRun::Failed) => Outcome::NotDone,
        Err(NotRun::Unheard) => Outcome::Unknown,
    }
}

/// What the program does that Windows has asked about.
pub fn does(with: &[String]) -> Outcome {
    if !crate::system::is_elevated() {
        return Outcome::NotAdministrator;
    }
    match Act::read(with) {
        Some(Act::StartService(name)) => services::start(&name),
        Some(Act::StopService(name)) => services::stop(&name),
        Some(Act::Startup(of)) => of.does(),
        Some(Act::End(all)) => ends::end(all),
        None => Outcome::NotDone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(of: &str) -> Vec<u16> {
        of.encode_utf16().collect()
    }

    fn told(of: &str) -> Vec<String> {
        of.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_name_is_what_it_was_whatever_is_in_it() {
        for name in ["Spooler", r#"a "b" %c% & del \"#, "服务 𠮷", "x"] {
            for act in [
                Act::StartService(units(name)),
                Act::StopService(units(name)),
            ] {
                let written = act.written();
                assert!(written
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" -".contains(&b)));
                assert_eq!(Act::read(&told(&written)), Some(act));
            }
        }
        // Half a letter is a name to Windows, too.
        let half = Act::StopService(vec![0xd800, 0x61]);
        assert_eq!(Act::read(&told(&half.written())), Some(half));
    }

    #[test]
    fn nothing_else_is_understood() {
        let long = format!("stop-service {}", "0061".repeat(NAME + 1));
        for other in [
            "",
            "stop-service",
            "stop-service ",
            "stop-service 006",
            "stop-service 00g1",
            "stop-service +061",
            "stop-service 00610000",
            "stop-service 0061 0061",
            "delete-service 0061",
            &long,
        ] {
            assert_eq!(Act::read(&told(other)), None, "{other}");
        }
    }

    #[test]
    fn a_number_is_what_it_was_made_of() {
        let all = CODES.iter().map(|(of, _)| *of);
        for of in all.chain([5, 1051, 1053].map(Outcome::Failed)) {
            assert_eq!(Outcome::of(of.code()), of);
        }
        for other in [1, 2, 0xc000_0005, 0xe06d_7363, u32::MAX] {
            assert_eq!(Outcome::of(other), Outcome::Unknown);
        }
    }

    #[test]
    fn without_the_rights_nothing_is_begun() {
        if crate::system::is_elevated() {
            return;
        }
        let act = Act::StopService(units("no such service of anybody"));
        assert_eq!(does(&told(&act.written())), Outcome::NotAdministrator);
    }
}

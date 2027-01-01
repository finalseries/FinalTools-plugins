//! Ends the processes the person has confirmed, or none, as [`crate::stop::act`] does it, for those Windows does not let the
//! person's own programs end. Each is looked at anew here, with more right to see what it is: what is protected is so for an
//! administrator, too.

use std::sync::Arc;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::Outcome;
use crate::metrics::identity::{Identity, Sequence};
use crate::stop::act::{act, End, NotDone};
use crate::stop::beyond::MOST;
use crate::stop::guard::{Kept, Ours};
use crate::stop::plan::Plan;

pub const WORD: &str = "end-processes";

/// What stood in the way of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoEnd {
    Kept(Kept),
    /// It cannot be told whether it is protected.
    Unsure,
    /// It cannot be told whether it is the one that was shown.
    Unknown,
    /// Windows refused it, an administrator or not.
    Refused,
}

/// What became of those that did not stand in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    /// None was begun with.
    Untouched,
    /// Each that was begun with was ended, or asked to end.
    Asked,
    /// The same, but Windows refused one or more of them, too. Which is not said.
    Mixed,
}

const CODES: [(NoEnd, u32); 8] = [
    (NoEnd::Kept(Kept::Critical), 1),
    (NoEnd::Kept(Kept::Kernel), 2),
    (NoEnd::Kept(Kept::Session), 3),
    (NoEnd::Kept(Kept::Own), 4),
    (NoEnd::Kept(Kept::Host), 5),
    (NoEnd::Unsure, 6),
    (NoEnd::Unknown, 7),
    (NoEnd::Refused, 8),
];
/// Before which one it was and why.
const OF_ONE: u32 = 0x1000_0000;
const ASKED: u32 = 0x0800_0000;
const MIXED: u32 = 0x0400_0000;

pub fn code(at: u16, why: NoEnd, others: Others) -> u32 {
    let of = CODES.iter().find(|(of, _)| *of == why);
    let others = match others {
        Others::Untouched => 0,
        Others::Asked => ASKED,
        Others::Mixed => MIXED,
    };
    OF_ONE | others | of.map_or(0, |(_, code)| *code) << 16 | u32::from(at)
}

pub fn of_code(code: u32) -> Option<Outcome> {
    let others = match code & (ASKED | MIXED) {
        0 => Others::Untouched,
        ASKED => Others::Asked,
        MIXED => Others::Mixed,
        _ => return None,
    };
    let why = (code & 0x03ff_0000) >> 16;
    let (why, _) = CODES
        .iter()
        .filter(|_| code & 0xf000_0000 == OF_ONE)
        .find(|(_, of)| *of == why)?;
    Some(Outcome::Process((code & 0xffff) as u16, *why, others))
}

pub fn written(all: &[Identity]) -> String {
    let of = |id: &Identity| {
        let sequence = match id.sequence {
            Sequence::Known(number) => format!("{number:x}"),
            // Both are nothing that can be compared there.
            Sequence::Unsupported | Sequence::Unread => "none".to_owned(),
        };
        format!(" {:x}-{:x}-{sequence}", id.pid, id.created.unwrap_or(0))
    };
    WORD.chars()
        .chain(all.iter().flat_map(|id| of(id).chars().collect::<Vec<_>>()))
        .collect()
}

fn number(of: &str) -> Option<u64> {
    let is_well = !of.is_empty() && of.bytes().all(|b| b.is_ascii_hexdigit());
    is_well.then(|| u64::from_str_radix(of, 16).ok())?
}

fn one(of: &str) -> Option<Identity> {
    let mut parts = of.split('-');
    let (pid, created, sequence) = (parts.next()?, parts.next()?, parts.next()?);
    let id = Identity {
        pid: u32::try_from(number(pid)?).ok()?,
        created: Some(number(created)?).filter(|at| *at != 0),
        sequence: match sequence {
            "none" => Sequence::Unsupported,
            of => Sequence::Known(number(of)?),
        },
    };
    (parts.next().is_none() && id.is_known()).then_some(id)
}

pub fn read(with: &[String]) -> Option<Vec<Identity>> {
    let all: Vec<_> = with.iter().map(|of| one(of)).collect::<Option<_>>()?;
    (1..=MOST).contains(&all.len()).then_some(all)
}

/// Without it even an administrator may not end what is the system's. Whether it was given is seen by what comes of it.
fn may_reach_all() {
    let mut token = HANDLE::default();
    // SAFETY: all outlive the calls, and the token is closed once.
    unsafe {
        let rights = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
        if OpenProcessToken(GetCurrentProcess(), rights, &mut token).is_err() {
            return;
        }
        let mut which = LUID::default();
        if LookupPrivilegeValueW(None, w!("SeDebugPrivilege"), &mut which).is_ok() {
            let of = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: which,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&of), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

/// The first that stood in the way, or how it went.
fn outcome(ends: &[End]) -> Outcome {
    let is_begun = ends.iter().any(|e| matches!(e, End::Ended | End::NotYet));
    let refused_but = |n| {
        let mut all = ends.iter().enumerate();
        all.any(|(at, end)| at != n && matches!(end, End::Refused(_)))
    };
    let first = |why_of: fn(&End) -> Option<NoEnd>| {
        let mut all = ends.iter().enumerate();
        let (n, why) = all.find_map(|(n, end)| Some((n, why_of(end)?)))?;
        let others = match is_begun {
            false => Others::Untouched,
            true if refused_but(n) => Others::Mixed,
            true => Others::Asked,
        };
        Some(Outcome::Process(u16::try_from(n).ok()?, why, others))
    };
    // Because of these nobody after it was begun with. That Windows refused one stops nothing once others were ended.
    let stops = first(|end| match end {
        End::NotDone(NotDone::Kept(why)) => Some(NoEnd::Kept(*why)),
        End::NotDone(NotDone::Unsure(_)) => Some(NoEnd::Unsure),
        End::NotDone(NotDone::Unknown(_)) => Some(NoEnd::Unknown),
        _ => None,
    });
    let refused = || first(|end| matches!(end, End::Refused(_)).then_some(NoEnd::Refused));
    let all_are = |of: fn(&End) -> bool| ends.iter().all(of);
    match stops.or_else(refused) {
        Some(cause) => cause,
        None if all_are(|end| *end == End::Ended) => Outcome::Done,
        None if all_are(|end| *end == End::Before) => Outcome::Before,
        None if all_are(|end| end.has_ended()) => Outcome::Mixed,
        None if ends.contains(&End::NotYet) => Outcome::StillAtIt,
        None => Outcome::NotDone,
    }
}

pub fn end(all: Vec<Identity>) -> Outcome {
    may_reach_all();
    end_all(all)
}

pub fn end_all(all: Vec<Identity>) -> Outcome {
    let plan = Plan::of(all);
    let (ends, _) = act(&plan, &Arc::new(Ours::of_nobody()), || true);
    outcome(&ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Lack;

    fn id(pid: u32, sequence: Sequence) -> Identity {
        Identity {
            pid,
            created: Some(u64::MAX - u64::from(pid)),
            sequence,
        }
    }

    fn told(of: &str) -> Vec<String> {
        of.split(' ').skip(1).map(str::to_owned).collect()
    }

    #[test]
    fn those_that_arrive_are_those_that_were_confirmed() {
        let all = vec![
            id(4, Sequence::Known(u64::MAX)),
            id(u32::MAX, Sequence::Known(1)),
            id(8, Sequence::Unsupported),
        ];
        let written = written(&all);
        assert!(written.starts_with(WORD));
        assert_eq!(read(&told(&written)), Some(all));
        let most = vec![id(u32::MAX, Sequence::Known(u64::MAX)); MOST];
        let most = self::written(&most);
        // Of all Windows lets a program be given.
        assert!(most.len() <= crate::acts::LONGEST, "{}", most.len());
        assert!(read(&told(&most)).is_some());
        assert_eq!(read(&vec!["4-1-1".to_owned(); MOST + 1]), None);
    }

    #[test]
    fn whatever_else_arrives_ends_nobody() {
        for other in [
            "",
            "4",
            "4-1",
            "4-1-",
            "4--1",
            "4-0-1",
            "4-1-1-1",
            "+4-1-1",
            "4-1-x",
            "-4-1-1",
            "100000000-1-1",
            "4-1-1 ",
        ] {
            assert_eq!(
                read(&["8-1-1".to_owned(), other.to_owned()]),
                None,
                "{other}"
            );
        }
        assert_eq!(read(&[]), None);
    }

    #[test]
    fn what_stood_in_the_way_is_told() {
        for (why, _) in CODES {
            for (at, others) in [
                (0, Others::Asked),
                (7, Others::Untouched),
                (u16::MAX, Others::Mixed),
            ] {
                let of = Outcome::Process(at, why, others);
                assert_eq!(of_code(code(at, why, others)), Some(of));
            }
        }
        for other in [
            0,
            1,
            OF_ONE,
            0x2000_0005,
            0xc000_0005,
            0x1009_0000,
            0x1c01_0000,
        ] {
            assert_eq!(of_code(other), None, "{other:x}");
        }
        let others = End::NotDone(NotDone::Others);
        let critical = End::NotDone(NotDone::Kept(Kept::Critical));
        let of = |ends: &[End]| outcome(ends);
        let why = |at, others| Outcome::Process(at, NoEnd::Kept(Kept::Critical), others);
        assert_eq!(of(&[others, critical]), why(1, Others::Untouched));
        let refused = End::Refused(Lack::Denied);
        assert_eq!(
            of(&[End::Ended, refused]),
            Outcome::Process(1, NoEnd::Refused, Others::Asked)
        );
        assert_eq!(
            of(&[refused, others]),
            Outcome::Process(0, NoEnd::Refused, Others::Untouched)
        );
        // The one after which nobody was asked any more, and not the one before.
        let some = [refused, End::NotYet, critical, others];
        assert_eq!(of(&some), why(2, Others::Mixed));
        let two = Outcome::Process(0, NoEnd::Refused, Others::Mixed);
        assert_eq!(of(&[refused, refused, End::Ended]), two);
        // Whether it was ended by this or by itself is told apart.
        assert_eq!(of(&[End::Ended, End::Ended]), Outcome::Done);
        assert_eq!(of(&[End::Before, End::Before]), Outcome::Before);
        assert_eq!(of(&[End::Ended, End::Before]), Outcome::Mixed);
        assert_eq!(of(&[End::Ended, End::NotYet]), Outcome::StillAtIt);
    }
}

//! The same for those that the person's own rights are not enough for: a program of its own ends them, or none, once Windows
//! has asked (SPEC-ADAPTATIONS.md C20). It looks at each anew, by the same rules as [`super::act`], and says at its end what
//! stood in the way.

use super::act::{End, NotDone};
use super::plan::{Listing, Plan};
use crate::acts::{self, Act, NoEnd, Outcome};
use crate::metrics::identity::Identity;
use crate::source::Lack;

/// So many fit into what a program can be given.
pub const MOST: usize = 500;

/// None of them was even begun with.
fn none(plan: &Plan, at: Option<usize>, why: NotDone) -> Vec<End> {
    let of = |n| match at.is_none_or(|at| at == n) {
        true => End::NotDone(why),
        false => End::NotDone(NotDone::Others),
    };
    (0..plan.targets.len()).map(of).collect()
}

/// `is_gone` is asked once that program has ended.
fn told(plan: &Plan, outcome: Outcome, is_gone: impl Fn(&Identity) -> bool) -> Vec<End> {
    let mut ends = match outcome {
        Outcome::Done | Outcome::StillAtIt => vec![End::NotYet; plan.targets.len()],
        Outcome::Process(at, why) => {
            let at = Some(usize::from(at));
            match why {
                NoEnd::Kept(why) => none(plan, at, NotDone::Kept(why)),
                NoEnd::Unsure => none(plan, at, NotDone::Unsure(Lack::Unknown)),
                NoEnd::Unknown => none(plan, at, NotDone::Unknown(Lack::Unknown)),
                NoEnd::Refused => {
                    let mut all = none(plan, None, NotDone::Others);
                    if let Some(end) = at.and_then(|at| all.get_mut(at)) {
                        *end = End::Refused(Lack::Denied);
                    }
                    all
                }
            }
        }
        Outcome::Refused => none(plan, None, NotDone::Declined),
        _ => none(plan, None, NotDone::NotRun),
    };
    for (end, target) in ends.iter_mut().zip(&plan.targets) {
        if is_gone(&target.id) {
            *end = match *end {
                // Nothing was done to any of them.
                End::NotDone(NotDone::Declined | NotDone::NotRun) => End::Before,
                // Some were ended before one stood in the way, and some may have ended by themselves.
                _ => End::Ended,
            };
        }
    }
    ends
}

/// Takes until the person has answered and it is done.
pub fn act(plan: &Plan, owner: Option<isize>) -> Vec<End> {
    let ids = plan.targets.iter().map(|t| t.id).collect();
    let outcome = acts::have(&Act::End(ids), owner);
    let list = Listing::read();
    told(plan, outcome, |id| {
        list.as_ref().is_ok_and(|list| list.is_gone(id))
    })
}

/// Waits for the rest however long that takes, and says of each that it has stopped.
pub fn wait(mut still: Vec<Identity>, stopped: impl Fn(Identity)) {
    while !still.is_empty() {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let Ok(list) = Listing::read() else { continue };
        still.retain(|id| {
            let is_gone = list.is_gone(id);
            if is_gone {
                stopped(*id);
            }
            !is_gone
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::guard::{Kept, Whose};
    use super::super::plan::Target;
    use super::super::Op;
    use super::*;
    use crate::metrics::identity::Sequence;
    use crate::metrics::outside::Outside;
    use crate::source::Shown;

    fn id(pid: u32) -> Identity {
        Identity {
            pid,
            created: Some(1),
            sequence: Sequence::Known(pid.into()),
        }
    }

    fn plan(count: u32) -> Plan {
        let target = |pid| Target {
            id: id(pid),
            name: Outside::of("a", 8),
            path: Shown::Reading,
            level: 0,
            whose: Whose::System,
            is_beyond: true,
        };
        Plan::given(Op::One(id(0)), (0..count).map(target).collect(), 0, 0)
    }

    #[test]
    fn what_became_of_each_is_told_by_what_is_gone() {
        let plan = plan(3);
        let but_first = |id: &Identity| id.pid > 0;
        let of = |outcome| told(&plan, outcome, but_first);
        let ended = End::Ended;
        assert_eq!(of(Outcome::Done), [End::NotYet, ended, ended]);
        assert_eq!(of(Outcome::StillAtIt), [End::NotYet, ended, ended]);
        let kept = Outcome::Process(0, NoEnd::Kept(Kept::Critical));
        let why = End::NotDone(NotDone::Kept(Kept::Critical));
        assert_eq!(of(kept), [why, ended, ended]);
        let before = End::Before;
        let no = End::NotDone(NotDone::Declined);
        assert_eq!(of(Outcome::Refused), [no, before, before]);

        let nobody = |_: &Identity| false;
        let others = End::NotDone(NotDone::Others);
        let refused = told(&plan, Outcome::Process(1, NoEnd::Refused), nobody);
        assert_eq!(refused, [others, End::Refused(Lack::Denied), others]);
        // One it was never asked about is nobody's.
        let odd = told(&plan, Outcome::Process(9, NoEnd::Refused), nobody);
        assert_eq!(odd, [others; 3]);
        for (outcome, why) in [
            (Outcome::Refused, NotDone::Declined),
            (Outcome::NotInstalled, NotDone::NotRun),
            (Outcome::Unknown, NotDone::NotRun),
        ] {
            assert_eq!(told(&plan, outcome, nobody), [End::NotDone(why); 3]);
        }
    }
}

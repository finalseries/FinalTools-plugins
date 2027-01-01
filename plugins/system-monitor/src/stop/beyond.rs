//! The same for those that the person's own rights are not enough for: a program of its own ends them, or none, once Windows
//! has asked (SPEC-ADAPTATIONS.md C20). It looks at each anew, by the same rules as [`super::act`], and says at its end what
//! stood in the way.

use super::act::{End, NotDone};
use super::plan::{Listing, Plan};
use crate::acts::{self, Act, NoEnd, Others, Outcome};
use crate::metrics::identity::Identity;
use crate::source::Lack;

/// So many fit into what a program can be given.
pub const MOST: usize = 500;

/// The same for all of them: no program was asked to do it.
pub fn undone(plan: &Plan, why: NotDone) -> Vec<End> {
    none(plan, None, why)
}

/// None of them was even begun with.
fn none(plan: &Plan, at: Option<usize>, why: NotDone) -> Vec<End> {
    let of = |n| match at.is_none_or(|at| at == n) {
        true => End::NotDone(why),
        false => End::NotDone(NotDone::Others),
    };
    (0..plan.targets.len()).map(of).collect()
}

fn is_begun(outcome: Outcome) -> bool {
    !matches!(outcome, Outcome::Process(_, _, Others::Untouched))
}

/// `is_gone` is asked once that program has ended.
fn told(plan: &Plan, outcome: Outcome, is_gone: impl Fn(&Identity) -> bool) -> Vec<End> {
    let all = |end| vec![end; plan.targets.len()];
    let mut ends = match outcome {
        // It has looked at each itself: whether the list can be read now is nothing to that.
        Outcome::Done => return all(End::Ended),
        Outcome::Before => return all(End::Before),
        Outcome::Mixed => return all(End::Gone),
        Outcome::StillAtIt => all(End::NotYet),
        Outcome::Unknown => all(End::Unsaid),
        Outcome::Process(at, why, others) => {
            let place = usize::from(at);
            let at = Some(place);
            let mut ends = match why {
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
            };
            // When Windows refused one, all others were asked nevertheless; otherwise those before it.
            let asked = match why {
                NoEnd::Refused => ends.len(),
                _ => place.min(ends.len()),
            };
            let rest = match others {
                Others::Untouched => End::NotDone(NotDone::Others),
                Others::Asked => End::NotYet,
                // It was asked to end or refused, and only the first that was refused is known.
                Others::Mixed => End::Unsaid,
            };
            for end in &mut ends[..asked] {
                if *end == End::NotDone(NotDone::Others) {
                    *end = rest;
                }
            }
            ends
        }
        Outcome::Refused => none(plan, None, NotDone::Declined),
        _ => none(plan, None, NotDone::NotRun),
    };
    for (end, target) in ends.iter_mut().zip(&plan.targets) {
        if is_gone(&target.id) {
            *end = match *end {
                // Nothing was done to any of them.
                End::NotDone(NotDone::Declined | NotDone::NotRun) => End::Before,
                End::NotDone(NotDone::Others) if !is_begun(outcome) => End::Before,
                // Some were ended, and some may have ended by themselves.
                _ => End::Gone,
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
        let (gone, before) = (End::Gone, End::Before);
        // What it says of all is so, whatever the list says.
        for (outcome, end) in [
            (Outcome::Done, End::Ended),
            (Outcome::Before, before),
            (Outcome::Mixed, gone),
        ] {
            assert_eq!(of(outcome), [end; 3]);
        }
        assert_eq!(of(Outcome::StillAtIt), [End::NotYet, gone, gone]);
        assert_eq!(of(Outcome::Unknown), [End::Unsaid, gone, gone]);
        let kept = |others| Outcome::Process(0, NoEnd::Kept(Kept::Critical), others);
        let why = End::NotDone(NotDone::Kept(Kept::Critical));
        assert_eq!(of(kept(Others::Asked)), [why, gone, gone]);
        assert_eq!(of(kept(Others::Untouched)), [why, before, before]);
        let no = End::NotDone(NotDone::Declined);
        assert_eq!(of(Outcome::Refused), [no, before, before]);

        let nobody = |_: &Identity| false;
        let others = End::NotDone(NotDone::Others);
        let refused = told(
            &plan,
            Outcome::Process(1, NoEnd::Refused, Others::Untouched),
            nobody,
        );
        assert_eq!(refused, [others, End::Refused(Lack::Denied), others]);
        // One it was never asked about is nobody's.
        let odd = told(
            &plan,
            Outcome::Process(9, NoEnd::Refused, Others::Untouched),
            nobody,
        );
        assert_eq!(odd, [others; 3]);
        // Those that were asked before one stood in the way are still waited for, and those after it were not asked.
        let (not_yet, unsure) = (End::NotYet, End::NotDone(NotDone::Unsure(Lack::Unknown)));
        let some = told(
            &plan,
            Outcome::Process(1, NoEnd::Unsure, Others::Asked),
            nobody,
        );
        assert_eq!(some, [not_yet, unsure, others]);
        let refused = told(
            &plan,
            Outcome::Process(1, NoEnd::Refused, Others::Asked),
            nobody,
        );
        assert_eq!(refused, [not_yet, End::Refused(Lack::Denied), not_yet]);
        // Where more than one was refused nobody is said to be still at it who may only have been refused.
        let of = |why| told(&plan, Outcome::Process(1, why, Others::Mixed), nobody);
        let unsaid = End::Unsaid;
        assert_eq!(
            of(NoEnd::Refused),
            [unsaid, End::Refused(Lack::Denied), unsaid]
        );
        assert_eq!(of(NoEnd::Unsure), [unsaid, unsure, others]);
        assert_eq!(told(&plan, Outcome::Unknown, nobody), [End::Unsaid; 3]);
        for (outcome, why) in [
            (Outcome::Refused, NotDone::Declined),
            (Outcome::NotInstalled, NotDone::NotRun),
            (Outcome::NotDone, NotDone::NotRun),
        ] {
            assert_eq!(told(&plan, outcome, nobody), [End::NotDone(why); 3]);
        }
    }
}

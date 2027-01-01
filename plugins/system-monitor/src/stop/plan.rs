//! Which processes an operation is about. They are read when it is chosen, however old what the page shows is (SM-REQ-505),
//! and none is left out or put in by what the person can see of them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use super::each::{each, WHOLE};
use super::guard::{Kept, Ours, Safety, Whose, KERNEL};
use super::Op;
use crate::metrics::details::{program, Letters};
use crate::metrics::identity::{hold, Identity, NotHeld, Sequence, Verdict};
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::processes;
use crate::metrics::sys::list;
use crate::metrics::sys::process::{NotOpen, Process, Rights};
use crate::source::{Lack, Shown};

/// One as it was listed.
#[derive(Clone, Debug)]
pub struct Listed {
    pub id: Identity,
    /// The number of the one that started it, whoever has that now.
    pub(super) parent: u32,
    name: Vec<u16>,
    pub(super) session: u32,
}

/// All that run at one moment.
pub struct Listing {
    pub all: Vec<Listed>,
    by: HashMap<u32, usize>,
}

impl Listing {
    pub fn read() -> Result<Listing, Lack> {
        let all = processes::now()?.into_iter().map(|(raw, sequence)| Listed {
            id: processes::identity(&raw, sequence),
            parent: raw.parent,
            name: raw.name,
            session: raw.session,
        });
        Ok(Listing::new(all.collect()))
    }

    fn new(all: Vec<Listed>) -> Listing {
        let by = all.iter().enumerate().map(|(n, p)| (p.id.pid, n));
        Listing {
            by: by.collect(),
            all,
        }
    }

    fn at(&self, pid: u32) -> Option<usize> {
        self.by.get(&pid).copied()
    }

    /// Whether it has certainly ended, whoever has its number now.
    pub fn is_gone(&self, id: &Identity) -> bool {
        let now = self.at(id.pid).map(|n| &self.all[n].id);
        now.is_none_or(|now| now.is_other(id))
    }

    /// The one that started it, if that is certain.
    pub fn parent(&self, n: usize) -> Option<usize> {
        let parent = self.at(self.all[n].parent)?;
        let is_certain = self.all[n].id.has_parent(&self.all[parent].id);
        (is_certain && parent != n).then_some(parent)
    }

    /// Whether `of` started it, which may have ended since.
    pub fn is_started_by(&self, n: usize, of: &Identity) -> bool {
        self.all[n].parent == of.pid && self.all[n].id.has_parent(of)
    }

    /// Those below `top`, each after the one that started it and with how far down it is. The page has the same (04).
    fn below(&self, top: &[usize]) -> Vec<(usize, usize)> {
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        for n in 0..self.all.len() {
            if let Some(parent) = self.parent(n) {
                children.entry(parent).or_default().push(n);
            }
        }
        let mut seen: HashSet<usize> = top.iter().copied().collect();
        let mut next: Vec<_> = top.iter().rev().map(|n| (*n, 0)).collect();
        let mut out = Vec::new();
        while let Some((at, level)) = next.pop() {
            if level > 0 {
                out.push((at, level));
            }
            let mut below = children.remove(&at).unwrap_or_default();
            below.sort_by_key(|n| std::cmp::Reverse(self.all[*n].id.pid));
            let new = below.into_iter().filter(|n| seen.insert(*n));
            next.extend(new.map(|n| (n, level + 1)));
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub id: Identity,
    pub name: Outside,
    pub path: Shown<Outside>,
    /// How far below the one that was chosen.
    pub level: usize,
    pub whose: Whose,
    /// The person's own rights are not enough for it, and Windows will ask (C20).
    pub is_beyond: bool,
}

/// What the person is asked about, and what is ended if they say so: these and no others (SM-REQ-517).
#[derive(Clone, Debug)]
pub struct Plan {
    pub op: Op,
    pub targets: Vec<Target>,
    /// So many are below one of them and are not among them.
    pub below: usize,
    /// So many were left out: they were asked to end before, and are still to stop.
    pub still: usize,
    /// All that ran when it was made, by their numbers.
    pub(super) known: HashMap<u32, Identity>,
}

impl Plan {
    /// These and no others, for whoever was told to end them. Nothing is known of them but who they are.
    pub fn of(all: Vec<Identity>) -> Plan {
        let first = all.first().copied();
        let target = |id| Target {
            id,
            name: Outside::new(&[], LONG),
            path: Shown::Reading,
            level: 0,
            whose: Whose::Own,
            is_beyond: false,
        };
        Plan {
            op: first.map_or(Op::Group(Arc::new([])), Op::One),
            targets: all.into_iter().map(target).collect(),
            below: 0,
            still: 0,
            known: HashMap::new(),
        }
    }
}

#[cfg(test)]
impl Plan {
    /// One that nothing was read for.
    pub fn given(op: Op, targets: Vec<Target>, below: usize, still: usize) -> Plan {
        Plan {
            op,
            targets,
            below,
            still,
            known: HashMap::new(),
        }
    }
}

/// Why one is not to be ended, and with it none of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Kept(Kept),
    /// It cannot be told whether it is protected.
    Unsure(Lack),
    /// It cannot be told whether it is the one that was meant.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Refusal {
    pub id: Identity,
    pub name: Outside,
    pub why: Why,
}

/// Why the person is not even asked.
#[derive(Clone, Debug)]
pub enum NoPlan {
    /// It has ended, or its number is another's.
    Gone,
    /// The processes could not be read.
    Unread(Lack),
    Refused(Vec<Refusal>),
    /// All that is left was asked to end before.
    Still,
    /// There is nothing below it.
    Alone,
    /// This Windows, or this process, has no number that says for certain who started whom (SM-REQ-306).
    NoSequence,
}

/// The path of the one that is meant, if it is still that one.
fn path_of(id: &Identity, letters: &mut Letters) -> Shown<Outside> {
    let read = || {
        let process = match Process::open(id.pid, Rights::Look) {
            Ok(process) => process,
            Err(NotOpen::Gone) => return Err(Lack::Unknown),
            Err(NotOpen::Lack(lack)) => return Err(lack),
        };
        if id.created.is_some() && process.created().ok() != id.created {
            return Err(Lack::Unknown);
        }
        process.path()
    };
    read().map(|path| letters.path(&path)).into()
}

/// Whether it is of that program, or None if its path cannot be read now. The path of one whose time is not known counts
/// too: it cannot be left out in silence.
pub(super) fn is_of(program_is: &[u16], id: &Identity, letters: &mut Letters) -> Option<bool> {
    let path = path_of(id, letters).value()?;
    Some(!path.is_empty() && *program(&path) == *program_is)
}

/// Those of `op`, by their places in the list and with their levels.
fn chosen(op: &Op, list: &Listing, letters: &mut Letters) -> Result<Vec<(usize, usize)>, NoPlan> {
    let of = |id: &Identity| match list.at(id.pid) {
        Some(n) if list.all[n].id.is(id) => Ok(n),
        Some(n) if !list.all[n].id.is_other(id) => {
            Err(NoPlan::Refused(vec![list.refusal(n, Why::Unknown)]))
        }
        _ => Err(NoPlan::Gone),
    };
    match op {
        Op::One(id) => Ok(vec![(of(id)?, 0)]),
        Op::Group(program) => {
            let mut all: Vec<usize> = (0..list.all.len()).collect();
            all.retain(|n| is_of(program, &list.all[*n].id, letters) == Some(true));
            all.sort_by_key(|n| list.all[*n].id.pid);
            match all.is_empty() {
                true => Err(NoPlan::Gone),
                false => Ok(all.into_iter().map(|n| (n, 0)).collect()),
            }
        }
        Op::Tree(id) => {
            let top = of(id)?;
            if !list.all[top].id.may_decide() {
                return Err(NoPlan::NoSequence);
            }
            let below = list.below(&[top]);
            match below.is_empty() {
                true => Err(NoPlan::Alone),
                false => Ok(std::iter::once((top, 0)).chain(below).collect()),
            }
        }
    }
}

impl Listing {
    fn refusal(&self, n: usize, why: Why) -> Refusal {
        Refusal {
            id: self.all[n].id,
            name: Outside::new(&self.all[n].name, LONG),
            why,
        }
    }
}

/// What the service has said of one that this process may not look at.
fn told(ours: &Ours, of: &Listed) -> Option<Safety> {
    let facts = crate::facts::client::of(&of.id)?;
    Some(ours.look_told(of.id.pid, of.session, &facts))
}

/// `may_ask`: there is a program that ends what the person's own may not, for which Windows asks.
pub fn plan(
    op: &Op,
    still: &HashSet<Identity>,
    ours: &Arc<Ours>,
    may_ask: bool,
) -> Result<Plan, NoPlan> {
    let until = Instant::now() + WHOLE;
    if let Op::One(id) = op {
        if still.contains(id) {
            return Err(NoPlan::Still);
        }
    }
    let list = Listing::read().map_err(NoPlan::Unread)?;
    let mut letters = Letters::default();
    let mut all = chosen(op, &list, &mut letters)?;

    // First those that are already on their way: the rest is as if they were not there (SM-REQ-506).
    let before = all.len();
    all.retain(|(n, _)| !still.contains(&list.all[*n].id));
    let still = before - all.len();
    let is_only_top = matches!(op, Op::Tree(_)) && matches!(all[..], [(_, 0)]);
    if still > 0 && (all.is_empty() || is_only_top) {
        return Err(NoPlan::Still);
    }

    let mut unsure = Vec::new();
    for (n, _) in &all {
        let id = &list.all[*n].id;
        if !id.is_known() || id.sequence == Sequence::Unread {
            unsure.push(list.refusal(*n, Why::Unknown));
        }
    }
    if !unsure.is_empty() {
        return Err(NoPlan::Refused(unsure));
    }

    let ids: Vec<_> = all.iter().map(|(n, _)| Arc::new(list.all[*n].id)).collect();
    let of = ours.clone();
    let looked = each(&ids, until, move |id| {
        hold(id).map(|held| (of.look(held.process()), held))
    });
    let numbers = list::sequences();
    let (mut targets, mut places, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    for ((n, level), looked) in all.into_iter().zip(looked) {
        let mut refuse = |why| refused.push(list.refusal(n, why));
        let safety = match looked {
            None => Safety::Unsure(Lack::NoAnswer),
            Some(Err(NotHeld::Gone)) => continue,
            // That one always has this number, and Windows shows it to nobody.
            Some(Err(NotHeld::Unsure(_))) if list.all[n].id.pid == KERNEL => {
                Safety::Kept(Kept::Kernel)
            }
            Some(Err(NotHeld::Unsure(lack))) => Safety::Unsure(lack),
            Some(Ok((safety, held))) => match held.told(&numbers) {
                Verdict::Gone => continue,
                Verdict::Same(_) => safety,
                Verdict::Unsure => {
                    refuse(Why::Unknown);
                    continue;
                }
            },
        };
        let is_beyond = may_ask && safety == Safety::Unsure(Lack::Administrator);
        let is_beyond = is_beyond && before <= super::beyond::MOST;
        let safety = match is_beyond.then(|| told(ours, &list.all[n])).flatten() {
            Some(told) => told,
            None => safety,
        };
        match safety {
            Safety::Kept(why) => refuse(Why::Kept(why)),
            Safety::Unsure(lack) => refuse(Why::Unsure(lack)),
            Safety::Free(whose) => {
                places.push(n);
                targets.push(Target {
                    id: list.all[n].id,
                    name: Outside::new(&list.all[n].name, LONG),
                    path: Shown::Reading,
                    level,
                    whose,
                    is_beyond,
                });
            }
        }
    }
    if !refused.is_empty() {
        return Err(NoPlan::Refused(refused));
    }
    if targets.is_empty() {
        return Err(NoPlan::Gone);
    }
    if matches!(op, Op::Tree(_)) && matches!(targets[..], [Target { level: 0, .. }]) {
        return Err(NoPlan::Alone);
    }
    // Only of one: in a list there is no room for it, and all of a group have the same.
    if let [only] = &mut targets[..] {
        only.path = path_of(&only.id, &mut letters);
    }
    let below = list.below(&places);
    let known = list.all.iter().map(|p| (p.id.pid, p.id)).collect();
    Ok(Plan {
        op: op.clone(),
        targets,
        below: below.len(),
        still,
        known,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(pid: u32, parent: u32, sequence: u64) -> Listed {
        Listed {
            id: Identity {
                pid,
                created: Some(sequence),
                sequence: Sequence::Known(sequence),
            },
            parent,
            name: Vec::new(),
            session: 1,
        }
    }

    fn pids(list: &Listing, of: Vec<(usize, usize)>) -> Vec<(u32, usize)> {
        of.into_iter()
            .map(|(n, level)| (list.all[n].id.pid, level))
            .collect()
    }

    #[test]
    fn a_tree_has_only_those_whose_parents_are_certain() {
        let list = Listing::new(vec![
            listed(10, 1, 1),
            listed(11, 10, 2),
            listed(12, 10, 3),
            listed(13, 11, 4),
            // 20 ended, and its number went to one that began after the child of the first.
            listed(21, 20, 5),
            listed(20, 10, 6),
            // It says that itself started it.
            listed(30, 30, 7),
        ]);
        let below = pids(&list, list.below(&[0]));
        assert_eq!(below, [(11, 1), (13, 2), (12, 1), (20, 1)]);
        assert!(list.below(&[4]).is_empty() && list.below(&[6]).is_empty());
        // Those that are chosen themselves are not below one another.
        let both = list.below(&[0, 1]);
        assert_eq!(both.len(), 3);
        assert!(both.iter().all(|(n, _)| *n != 1));
    }

    #[test]
    fn times_that_go_round_in_a_circle_end_somewhere() {
        let mut all = vec![listed(1, 2, 5), listed(2, 1, 5), listed(3, 1, 5)];
        all.iter_mut()
            .for_each(|p| p.id.sequence = Sequence::Unsupported);
        let list = Listing::new(all);
        assert_eq!(list.below(&[0]).len(), 2);
    }

    #[test]
    fn one_whose_number_is_anothers_is_gone() {
        let list = Listing::new(vec![listed(10, 1, 9)]);
        assert!(!list.is_gone(&listed(10, 1, 9).id));
        assert!(list.is_gone(&listed(10, 1, 8).id));
        assert!(list.is_gone(&listed(11, 1, 9).id));
        let unread = Identity {
            sequence: Sequence::Unread,
            ..list.all[0].id
        };
        assert!(!list.is_gone(&unread));
    }
}

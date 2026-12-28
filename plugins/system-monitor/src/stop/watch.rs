//! Looks on from the moment the person is asked until it is done: which of the processes have ended by themselves, and how
//! many came that would have belonged to them. Those are counted and never added (SM-REQ-517, 528). It holds nothing.

use std::collections::HashMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::plan::{is_of, Listing, Plan};
use super::Op;
use crate::metrics::details::Letters;
use crate::metrics::identity::Identity;

const EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Of each target, whether it has ended.
    pub ended: Vec<bool>,
    pub new: usize,
}

struct Looker {
    plan: Arc<Plan>,
    ended: Vec<bool>,
    new: Vec<Identity>,
    /// Those that came, and whether they are of the group, once that is known.
    asked: HashMap<Identity, bool>,
    letters: Letters,
}

impl Looker {
    fn new(plan: Arc<Plan>) -> Looker {
        Looker {
            ended: vec![false; plan.targets.len()],
            new: Vec::new(),
            asked: HashMap::new(),
            letters: Letters::default(),
            plan,
        }
    }

    fn look(&mut self) {
        let Ok(list) = Listing::read() else { return };
        for (ended, target) in self.ended.iter_mut().zip(&self.plan.targets) {
            // One that has ended stays so, whoever has its number.
            *ended |= list.is_gone(&target.id);
        }
        let targets: HashMap<_, _> = self.plan.targets.iter().map(|t| (t.id.pid, t.id)).collect();
        for (n, one) in list.all.iter().enumerate() {
            // One of which less can be read than before is no other for that.
            let is_same = |id: &Identity| !id.is_other(&one.id);
            let was_there = self.plan.known.get(&one.id.pid).is_some_and(is_same);
            let is_old = was_there || self.new.iter().any(is_same);
            if is_old || !one.id.is_known() {
                continue;
            }
            let is_member = match &self.plan.op {
                Op::Group(program) => match self.asked.get(&one.id) {
                    Some(is) => *is,
                    None => {
                        let is = is_of(program, &one.id, &mut self.letters);
                        self.asked.extend(is.map(|is| (one.id, is)));
                        is == Some(true)
                    }
                },
                _ => false,
            };
            // As many steps as there are processes: where it goes round in a circle that is an end.
            let above = std::iter::successors(Some(n), |n| list.parent(*n));
            let is_below = above.take(list.all.len()).any(|n| {
                let is_one = |id: &Identity| {
                    let target = targets.get(&id.pid);
                    let mut all = target.into_iter().chain(&self.new);
                    all.any(|of| !of.is_other(id))
                };
                match list.parent(n) {
                    Some(parent) => is_one(&list.all[parent].id),
                    // The one that started it is mostly gone by the last time, and it is asked for by that very look.
                    None => {
                        let mut all = targets.values().chain(&self.new);
                        all.any(|id| list.is_started_by(n, id))
                    }
                }
            });
            if is_member || is_below {
                self.new.push(one.id);
            }
        }
    }

    fn seen(&self) -> Seen {
        Seen {
            ended: self.ended.clone(),
            new: self.new.len(),
        }
    }
}

/// It looks until this is dropped.
pub struct Watch {
    looker: Arc<Mutex<Looker>>,
    _until: Sender<()>,
}

impl Watch {
    /// `tell` is called when something is other than before.
    pub fn new(plan: Arc<Plan>, tell: impl Fn(Seen) + Send + 'static) -> Watch {
        let (until, end) = channel::<()>();
        let looker = Arc::new(Mutex::new(Looker::new(plan)));
        let own = looker.clone();
        std::thread::spawn(move || {
            let mut last = None;
            while end.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
                let mut looker = own.lock().unwrap_or_else(PoisonError::into_inner);
                looker.look();
                let seen = looker.seen();
                drop(looker);
                if last.as_ref() != Some(&seen) {
                    tell(seen.clone());
                    last = Some(seen);
                }
            }
        });
        Watch {
            looker,
            _until: until,
        }
    }

    /// How many came, looked at for the last time.
    pub fn finish(self) -> usize {
        let mut looker = self.looker.lock().unwrap_or_else(PoisonError::into_inner);
        looker.look();
        looker.new.len()
    }
}

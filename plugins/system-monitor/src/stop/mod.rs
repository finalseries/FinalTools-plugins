//! Ending processes (05): the only thing here that does anything to another program. The order is always the same, and none
//! of it is on the window's thread:
//!
//! 1. [`plan`] reads anew which processes are meant, and refuses all of it if one of them is protected ([`guard`]).
//! 2. The person is asked, each time (SM-SAFE-06). [`watch`] sees what changes meanwhile, and adds nothing.
//! 3. [`act`] holds each, looks that it is still the same and not protected, asks for the right to end it, and only when
//!    that is done for all of them ends one after the other.

pub mod act;
pub mod beyond;
pub mod each;
pub mod guard;
pub mod plan;
#[cfg(test)]
mod tests;
pub mod watch;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;

use crate::metrics::identity::Identity;
use crate::source::Lack;
use act::{End, NotDone, Report};
use each::WHOLE;
use guard::Ours;
use plan::{NoPlan, Plan};
use watch::{Seen, Watch};

/// What the person chose to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    One(Identity),
    /// All of this path ([`crate::metrics::details::program`]).
    Group(Arc<[u16]>),
    Tree(Identity),
}

/// Has what is under way begin with no other process: the window closes, or the person signs out (SM-EDGE-506).
#[derive(Default)]
pub struct Brake {
    count: AtomicU64,
    is_held: AtomicBool,
}

impl Brake {
    /// All that was begun before stays stopped, whatever comes after.
    pub fn pull(&self) {
        self.count.fetch_add(1, Ordering::SeqCst);
    }

    /// The same, and nothing begins until [`Brake::let_go`].
    pub fn hold(&self) {
        self.is_held.store(true, Ordering::SeqCst);
        self.pull();
    }

    pub fn let_go(&self) {
        self.is_held.store(false, Ordering::SeqCst);
    }

    /// Says from now on whether it may go on.
    fn go(self: &Arc<Self>) -> impl Fn() -> bool + Send + Sync + 'static {
        let (brake, count) = (self.clone(), self.count.load(Ordering::SeqCst));
        move || !brake.is_held.load(Ordering::SeqCst) && brake.count.load(Ordering::SeqCst) == count
    }
}

/// What is said of an operation as it goes on.
#[derive(Debug)]
pub enum News {
    Planned(Result<Plan, NoPlan>),
    /// While the person is asked.
    Seen(Seen),
    Done(Report),
    /// One that was still to stop has.
    Stopped(Identity),
}

pub struct Stopper {
    ours: Arc<Ours>,
    brake: Arc<Brake>,
}

impl Stopper {
    pub fn new(ours: Arc<Ours>, brake: Arc<Brake>) -> Stopper {
        Stopper { ours, brake }
    }

    /// `still` are those that were asked to end and have not yet.
    /// `may_ask` as [`plan::plan`] has it.
    pub fn plan(
        &self,
        op: Op,
        still: HashSet<Identity>,
        may_ask: bool,
        tell: impl Fn(News) + Send + 'static,
    ) {
        let ours = self.ours.clone();
        std::thread::spawn(move || {
            let (to, planned) = channel();
            std::thread::spawn(move || drop(to.send(plan::plan(&op, &still, &ours, may_ask))));
            let late = |_| Err(NoPlan::Unread(Lack::NoAnswer));
            tell(News::Planned(
                planned.recv_timeout(WHOLE).unwrap_or_else(late),
            ));
        });
    }

    /// The person has said so. `watch` has looked on since they were asked. Where their own rights are not enough Windows asks
    /// for more, if there is a program for that: then `asks` has the window that question belongs to.
    pub fn act(
        &self,
        plan: Arc<Plan>,
        watch: Watch,
        asks: Option<Option<isize>>,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) {
        let (ours, go, goes_on) = (self.ours.clone(), self.brake.go(), self.brake.go());
        std::thread::spawn(move || {
            let is_beyond = plan.targets.iter().any(|t| t.is_beyond);
            let (ends, still) = match is_beyond {
                // Until there is somebody who does it.
                true => (beyond::undone(&plan, NotDone::NotRun), Vec::new()),
                false => act::act(&plan, &ours, go),
            };
            // All is done or nothing, so nothing is when Windows refused the right to one of them before the first was ended.
            let is_refused = ends.contains(&End::Refused(Lack::Administrator));
            let is_begun = ends.iter().any(|e| matches!(e, End::Ended | End::NotYet));
            let may = is_beyond || is_refused && !is_begun && plan.targets.len() <= beyond::MOST;
            let Some(owner) = asks.filter(|_| may) else {
                let new = watch.finish();
                tell(News::Done(Report { plan, ends, new }));
                return act::wait(still, move |of| tell(News::Stopped(of)));
            };
            // What Windows asks once the window is gone nobody expects.
            let ends = match goes_on() {
                true => beyond::act(&plan, owner),
                false if is_beyond => beyond::undone(&plan, NotDone::Closing),
                false => act::closing(ends),
            };
            let all = plan.targets.iter().zip(&ends);
            let still = all.filter(|(_, end)| **end == End::NotYet);
            let still = still.map(|(of, _)| of.id).collect();
            let new = watch.finish();
            tell(News::Done(Report { plan, ends, new }));
            beyond::wait(still, move |of| tell(News::Stopped(of)));
        });
    }
}

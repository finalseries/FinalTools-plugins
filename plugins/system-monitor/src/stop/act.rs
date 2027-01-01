//! Ends what the person has confirmed, or nothing (SM-REQ-520 to 527). Each step is done for all before the next begins, so
//! that whatever speaks against one of them speaks before anything is ended, and no right to end any is asked for while one
//! of them may be protected.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::each::{each, WHOLE};
use super::guard::{Kept, Ours, Safety};
use super::plan::Plan;
use crate::metrics::identity::{hold, Held, Identity, NotHeld, Verdict};
use crate::metrics::sys::end::{Asked, Right};
use crate::metrics::sys::list;
use crate::source::Lack;

/// What came of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Windows says that it has stopped.
    Ended,
    /// By itself, before it was asked to.
    Before,
    /// It is there no more. Whether it was ended or had ended before was not said.
    Gone,
    /// Windows refused it, and it still runs.
    Refused(Lack),
    /// It was asked to end and has not stopped yet.
    NotYet,
    /// Nobody said whether it was asked to end.
    Unsaid,
    NotDone(NotDone),
}

/// Why it was not even tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDone {
    Kept(Kept),
    /// It cannot be told whether it is protected.
    Unsure(Lack),
    /// It cannot be told whether it is the one that was shown.
    Unknown(Lack),
    /// Because of one of the others.
    Others,
    /// This program is closing.
    Closing,
    /// Windows asked, and the person did not agree.
    Declined,
    /// The program that would have done it did not run.
    NotRun,
}

impl End {
    pub fn has_ended(self) -> bool {
        matches!(self, End::Ended | End::Before | End::Gone)
    }
}

#[derive(Debug)]
pub struct Report {
    pub plan: Arc<Plan>,
    /// Of each of its targets.
    pub ends: Vec<End>,
    /// So many that belong to them came after the person was asked, and were left alone (SM-REQ-528).
    pub new: usize,
}

/// How long one that was asked to end may take until it is said that it has not (SM-REQ-524).
const STOPS: Duration = Duration::from_secs(5);
/// How long it is looked whether one that Windows refused is not only just ending.
const REFUSED: Duration = Duration::from_millis(500);
const LOOK: Duration = Duration::from_millis(10);

/// Those that were asked to end and have not stopped.
pub type Still = Vec<Arc<Held>>;

struct Asks {
    n: usize,
    held: Arc<Held>,
    at: Instant,
    refused: Option<Lack>,
}

fn has_ended(of: &Held) -> bool {
    of.process().has_ended() == Ok(true)
}

/// All of it, or none. `go` says whether another may be begun with. Only those of the plan are ever touched, each through
/// what is held of it.
pub fn act(
    plan: &Plan,
    ours: &Arc<Ours>,
    go: impl Fn() -> bool + Send + Sync + 'static,
) -> (Vec<End>, Still) {
    let until = Instant::now() + WHOLE;
    let others = End::NotDone(NotDone::Others);
    let mut ends = vec![others; plan.targets.len()];

    // Whether each is still the one that was shown.
    let ids: Vec<_> = plan.targets.iter().map(|t| Arc::new(t.id)).collect();
    let loose = each(&ids, until, hold);
    let numbers = list::sequences();
    let mut held = Vec::new();
    let mut is_well = true;
    for (n, loose) in loose.into_iter().enumerate() {
        let unsure = |lack| End::NotDone(NotDone::Unknown(lack));
        ends[n] = match loose {
            None => unsure(Lack::NoAnswer),
            Some(Err(NotHeld::Gone)) => End::Before,
            Some(Err(NotHeld::Unsure(lack))) => unsure(lack),
            Some(Ok(loose)) => match loose.told(&numbers) {
                Verdict::Gone => End::Before,
                Verdict::Unsure => unsure(Lack::Unknown),
                Verdict::Same(of) => {
                    held.push((n, Arc::new(of)));
                    others
                }
            },
        };
        is_well &= matches!(ends[n], End::Before) || ends[n] == others;
    }

    // Whether none is protected. Not one of them is asked for with more rights before that is known of all.
    let all: Vec<_> = held.iter().map(|(_, held)| held.clone()).collect();
    let of = ours.clone();
    let looked = each(&all, until, move |held| of.look(held.process()));
    for ((n, held), safety) in held.iter().zip(looked) {
        let why = match safety {
            Some(Safety::Free(_)) => continue,
            // What is said of one that has ended is of no use.
            _ if has_ended(held) => {
                ends[*n] = End::Before;
                continue;
            }
            Some(Safety::Kept(why)) => NotDone::Kept(why),
            Some(Safety::Unsure(lack)) => NotDone::Unsure(lack),
            None => NotDone::Unsure(Lack::NoAnswer),
        };
        ends[*n] = End::NotDone(why);
        is_well = false;
    }
    if !is_well {
        return (ends, Vec::new());
    }
    if !go() {
        return (closing(ends), Vec::new());
    }

    // The right to end each, while they are held.
    held.retain(|(n, _)| ends[*n] == others);
    let all: Vec<_> = held.iter().map(|(_, held)| held.clone()).collect();
    let rights = each(&all, until, |held| Right::over(held.process()));
    let mut ready = Vec::new();
    for ((n, held), right) in held.into_iter().zip(rights) {
        match right {
            Some(Ok(right)) => ready.push((n, held, right)),
            _ if has_ended(&held) => ends[n] = End::Before,
            Some(Err(lack)) => {
                ends[n] = End::Refused(lack);
                is_well = false;
            }
            None => {
                ends[n] = End::NotDone(NotDone::Unsure(Lack::NoAnswer));
                is_well = false;
            }
        }
    }
    if !is_well {
        return (ends, Vec::new());
    }
    #[cfg(feature = "trial")]
    crate::trial::before_ending();

    let mut asked = Vec::new();
    for (n, held, right) in ready {
        if !go() {
            return finish(closing(ends), asked);
        }
        if has_ended(&held) {
            ends[n] = End::Before;
            continue;
        }
        let refused = match right.end(held.process()) {
            Asked::Taken => None,
            Asked::Refused(lack) => Some(lack),
            // The rest is not begun with. What has ended has ended (SM-REQ-523).
            Asked::Critical if !has_ended(&held) => {
                ends[n] = End::NotDone(NotDone::Kept(Kept::Critical));
                break;
            }
            Asked::Unsure(lack) if !has_ended(&held) => {
                ends[n] = End::NotDone(NotDone::Unsure(lack));
                break;
            }
            Asked::Critical | Asked::Unsure(_) => {
                ends[n] = End::Before;
                continue;
            }
        };
        ends[n] = End::NotYet;
        asked.push(Asks {
            n,
            held,
            at: Instant::now(),
            refused,
        });
    }
    finish(ends, asked)
}

/// What was not begun with is not, since this program closes. What is known of any of them stays.
pub(super) fn closing(mut ends: Vec<End>) -> Vec<End> {
    for end in &mut ends {
        if *end == End::NotDone(NotDone::Others) {
            *end = End::NotDone(NotDone::Closing);
        }
    }
    ends
}

/// Waits for those that were asked to end, each as long as it may take.
fn finish(mut ends: Vec<End>, mut asked: Vec<Asks>) -> (Vec<End>, Still) {
    let mut still = Vec::new();
    while !asked.is_empty() {
        let now = Instant::now();
        asked.retain(|of| {
            let limit = of.refused.map_or(STOPS, |_| REFUSED);
            if has_ended(&of.held) {
                ends[of.n] = match of.refused {
                    None => End::Ended,
                    Some(_) => End::Before,
                };
            } else if now < of.at + limit {
                return true;
            } else if let Some(lack) = of.refused {
                ends[of.n] = End::Refused(lack);
            } else {
                still.push(of.held.clone());
            }
            false
        });
        if !asked.is_empty() {
            std::thread::sleep(LOOK);
        }
    }
    (ends, still)
}

/// Waits for the rest however long that takes, says of each that it has stopped, and lets go of it.
pub fn wait(mut still: Still, stopped: impl Fn(Identity)) {
    while !still.is_empty() {
        still.retain(|of| {
            let is_there = !has_ended(of);
            if !is_there {
                stopped(of.identity());
            }
            is_there
        });
        std::thread::sleep(Duration::from_millis(500));
    }
}

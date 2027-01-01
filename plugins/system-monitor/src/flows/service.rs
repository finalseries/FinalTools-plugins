//! The service's part: as long as somebody listens there is a trace, and each listener is told once a second what came since
//! it was told last. Nothing is heard from anybody: to be connected is all there is.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::trace::{end_left, Trace};
use super::wire::{self, Heard};
use super::Tally;
use crate::heat::service::End;
use crate::heat::sys::ticks;
use crate::source::Lack;

const EVERY: Duration = Duration::from_secs(1);

/// What a listener was not told yet.
struct Waiting {
    tally: Tally,
    since: Instant,
    is_short: bool,
    /// For that there is one at all.
    is_waiting: bool,
}

impl Waiting {
    fn new(now: Instant) -> Waiting {
        Waiting {
            tally: Tally::default(),
            since: now,
            is_short: false,
            is_waiting: true,
        }
    }
}

struct Inner {
    name: String,
    trace: Option<Trace>,
    /// How many were lost of the trace there is.
    lost: u64,
    /// There was one, and there is none since.
    is_broken: bool,
    waiting: Vec<Option<Waiting>>,
    /// The service ends: nothing is begun any more.
    is_over: bool,
}

#[derive(Clone)]
pub struct Traffic(Arc<Mutex<Inner>>);

impl Traffic {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn comes(&self, n: usize) {
        let mut inner = self.inner();
        // What came before is for those who were there.
        inner.hand_out();
        let mut own = Waiting::new(Instant::now());
        own.is_waiting = inner.trace.is_none();
        inner.waiting[n] = Some(own);
    }

    fn goes(&self, n: usize) {
        let mut inner = self.inner();
        inner.waiting[n] = None;
        if inner.waiting.iter().all(Option::is_none) {
            inner.trace = None;
            inner.is_broken = false;
        }
    }

    fn told(&self, n: usize) -> Result<Heard, Lack> {
        let mut inner = self.inner();
        inner.go_on()?;
        inner.hand_out();
        let own = inner.waiting[n].as_mut().ok_or(Lack::NoAnswer)?;
        let now = Instant::now();
        let over = now - std::mem::replace(&mut own.since, now);
        Ok(Heard {
            tally: std::mem::take(&mut own.tally),
            over,
            at: ticks(),
            is_short: std::mem::take(&mut own.is_short),
        })
    }

    /// The trace would go on without the process.
    pub fn end(&self) {
        let mut inner = self.inner();
        inner.is_over = true;
        inner.trace = None;
    }
}

impl Inner {
    /// Begins one if there is none, or none any more: anybody with the rights may end it.
    fn go_on(&mut self) -> Result<(), Lack> {
        if self.is_over {
            return Err(Lack::NoAnswer);
        }
        if self.trace.as_ref().is_some_and(Trace::goes_on) {
            return Ok(());
        }
        if self.trace.is_some() {
            // What it still had.
            self.hand_out();
            (self.trace, self.is_broken) = (None, true);
        }
        match Trace::begin(&self.name) {
            Ok(trace) => {
                self.trace = Some(trace);
                self.begun(Instant::now());
                Ok(())
            }
            Err(lack) => {
                self.failed();
                Err(lack)
            }
        }
    }

    /// There is one, now or again. What went between two of them nobody knows.
    fn begun(&mut self, now: Instant) {
        self.lost = 0;
        let is_short = std::mem::take(&mut self.is_broken);
        for own in self.waiting.iter_mut().flatten() {
            own.is_short |= is_short;
            // The time in which there was none is not counted.
            if own.is_waiting {
                (own.since, own.is_waiting) = (now, false);
            }
        }
    }

    /// Everybody is told that there is none. What came before that is not of now when there is one again.
    fn failed(&mut self) {
        for own in self.waiting.iter_mut().flatten() {
            own.tally = Tally::default();
            own.is_waiting = true;
        }
    }

    fn hand_out(&mut self) {
        let Some(trace) = &self.trace else { return };
        let new = trace.take();
        let lost = trace.lost().unwrap_or(self.lost);
        let is_short = lost > self.lost;
        self.lost = lost;
        for own in self.waiting.iter_mut().flatten() {
            own.tally.join(&new);
            own.is_short |= is_short;
        }
    }
}

/// `listeners` is how many there are, of whatever kind: with none the service ends.
pub fn listen(
    pipe: &str,
    who: &str,
    session: &str,
    listeners: Arc<AtomicUsize>,
) -> windows::core::Result<Traffic> {
    let ends = End::all(pipe, who)?;
    // One that was ended by force has left its own, which would go on with nobody there.
    end_left(session);
    let traffic = Traffic(Arc::new(Mutex::new(Inner {
        name: session.into(),
        trace: None,
        lost: 0,
        is_broken: false,
        waiting: ends.iter().map(|_| None).collect(),
        is_over: false,
    })));
    for (n, end) in ends.into_iter().enumerate() {
        let (traffic, listeners) = (traffic.clone(), listeners.clone());
        std::thread::spawn(move || loop {
            if end.waits() {
                listeners.fetch_add(1, Ordering::AcqRel);
                traffic.comes(n);
                // The first is only that it has begun, or why it cannot.
                while end.says(&wire::written(&traffic.told(n))) {
                    std::thread::sleep(EVERY);
                }
                traffic.goes(n);
                listeners.fetch_sub(1, Ordering::AcqRel);
            } else {
                std::thread::sleep(EVERY);
            }
            end.leaves();
        });
    }
    Ok(traffic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::Sums;

    /// Without an administrator there is no trace, so this is how it goes when one is begun or not.
    #[test]
    fn what_was_lost_is_said_also_when_it_does_not_begin_again_at_once() {
        let began = Instant::now();
        let at = |seconds| began + Duration::from_secs(seconds);
        let mut inner = Inner {
            name: String::new(),
            trace: None,
            lost: 0,
            is_broken: false,
            waiting: vec![Some(Waiting::new(began)), None],
            is_over: false,
        };
        let came = |inner: &mut Inner| {
            let own = inner.waiting[0].as_mut().unwrap();
            own.tally.owners.insert(
                7,
                Sums {
                    received: 5,
                    sent: 0,
                },
            );
        };
        let is = |inner: &Inner| {
            let own = inner.waiting[0].as_ref().unwrap();
            (own.tally.owners.len(), own.since, own.is_short)
        };
        // The first time nothing was lost.
        inner.begun(at(1));
        assert_eq!(is(&inner), (0, at(1), false));

        // It breaks and begins again at once: what came before still counts, and so does the time.
        came(&mut inner);
        inner.is_broken = true;
        inner.begun(at(3));
        assert_eq!(is(&inner), (1, at(1), true));

        // The same, but it takes three times.
        inner.waiting[0].as_mut().unwrap().is_short = false;
        inner.is_broken = true;
        inner.failed();
        inner.failed();
        inner.begun(at(9));
        assert_eq!(is(&inner), (0, at(9), true));
        assert!(!inner.is_broken);
    }
}

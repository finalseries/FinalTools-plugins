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
}

struct Inner {
    name: String,
    trace: Option<Trace>,
    /// How many were lost of the trace there is.
    lost: u64,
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
        inner.waiting[n] = Some(Waiting {
            tally: Tally::default(),
            since: Instant::now(),
            is_short: false,
        });
    }

    fn goes(&self, n: usize) {
        let mut inner = self.inner();
        inner.waiting[n] = None;
        if inner.waiting.iter().all(Option::is_none) {
            inner.trace = None;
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
        let was_there = self.trace.take().is_some();
        self.trace = Some(Trace::begin(&self.name)?);
        self.lost = 0;
        let now = Instant::now();
        for own in self.waiting.iter_mut().flatten() {
            // What went meanwhile nobody knows, and the time before there was one is not counted.
            own.is_short |= was_there;
            if !was_there {
                own.since = now;
            }
        }
        Ok(())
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

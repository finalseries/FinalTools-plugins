//! The window's part: listens to the service as long as somebody looks at the connections, on a thread of its own.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::speed::{Now, Recent};
use super::wire::{self, HEAD};
use super::PIPE;
use crate::ear::{open_service, Ear};
use crate::heat::sys::ticks;
use crate::source::{Lack, Shown};

/// What was measured longer ago is not said to be so now (SM-SAFE-10). In milliseconds.
const FRESH: u64 = 3500;

enum State {
    Begins,
    Lacking(Lack),
    Heard(Arc<Now>, u64),
}

#[derive(Clone)]
struct Kept(Arc<Mutex<State>>);

impl Kept {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Until it says nothing more.
    fn hear(&self, mut pipe: impl Read, ends: &AtomicBool, wake: &dyn Fn()) {
        let mut recent = Recent::default();
        let mut head = [0; HEAD];
        while !ends.load(Ordering::Acquire) && pipe.read_exact(&mut head).is_ok() {
            let Ok(heard) = wire::read(head, &mut pipe) else {
                // Of another version, or not ours at all.
                return;
            };
            let new = match heard {
                Ok(heard) if is_fresh(heard.at, ticks()) => {
                    let at = heard.at;
                    recent.add(heard);
                    // The first is of no time at all.
                    match recent.now() {
                        Some(now) => State::Heard(Arc::new(now), at),
                        None => State::Begins,
                    }
                }
                Ok(_) => {
                    recent.begin_again();
                    continue;
                }
                Err(lack) => {
                    recent.begin_again();
                    State::Lacking(lack)
                }
            };
            *self.state() = new;
            wake();
        }
    }
}

fn is_fresh(at: u64, now: u64) -> bool {
    now.saturating_sub(at) <= FRESH
}

/// Ends when it is let go of.
pub struct Listening {
    kept: Kept,
    _ear: Ear,
}

impl Listening {
    /// `wake` is called on another thread whenever there is something new.
    pub fn begin(wake: impl Fn() + Send + 'static) -> Listening {
        Listening::to(|| open_service(PIPE), wake)
    }

    fn to(
        open: impl Fn() -> Result<std::fs::File, Lack> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Listening {
        let kept = Kept(Arc::new(Mutex::new(State::Begins)));
        let own = kept.clone();
        let ear = Ear::begin(open, move |pipe, ends| {
            let lack = match pipe {
                Ok(pipe) => {
                    own.hear(pipe, ends, &wake);
                    Lack::NoAnswer
                }
                Err(lack) => lack,
            };
            *own.state() = State::Lacking(lack);
            wake();
        });
        Listening { kept, _ear: ear }
    }

    pub fn now(&self) -> Shown<Arc<Now>> {
        match &*self.kept.state() {
            State::Begins => Shown::Reading,
            State::Lacking(lack) => Shown::Unavailable(*lack),
            State::Heard(_, at) if !is_fresh(*at, ticks()) => Shown::Unavailable(Lack::NoAnswer),
            State::Heard(now, _) => Shown::Value(now.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ear::open;
    use crate::flows::{service, trace};
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    fn until<T>(mut of: impl FnMut() -> Option<T>) -> T {
        let began = Instant::now();
        loop {
            if let Some(is) = of() {
                return is;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "it never came");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn what_waited_for_long_is_not_of_now() {
        assert!(is_fresh(1000, 1000 + FRESH) && !is_fresh(1000, 1001 + FRESH));
        // The clock of another process may be a little ahead.
        assert!(is_fresh(1016, 1000));
    }

    /// Both parts in one process, without a service. Who is no administrator is told so, and one is told what went.
    #[test]
    fn whoever_listens_is_told_and_with_nobody_there_nothing_is_heard() {
        let own = std::process::id();
        let pipe = format!(r"\\.\pipe\FinalTools.Flows.Test.{own}");
        let session = format!("FinalTools flows pipe test {own}");
        let listeners = Arc::new(AtomicUsize::new(0));
        let anybody = "D:P(A;;GA;;;WD)";
        let traffic = service::listen(&pipe, anybody, &session, listeners.clone()).unwrap();
        assert!(!trace::is_there(&session));
        // Of another process it is not believed.
        assert!(open(&pipe, own + 1).is_none());

        let name = pipe.clone();
        let begin = move || {
            let name = name.clone();
            let open = move || open(&name, own).ok_or(Lack::NoAnswer);
            Listening::to(open, || ())
        };
        let first = begin();
        if !crate::system::is_elevated() {
            until(|| (first.now() == Shown::Unavailable(Lack::Administrator)).then_some(()));
            assert!(std::env::var_os("CI").is_none(), "no administrator");
            return;
        }
        until(|| first.now().value());
        let second = begin();
        until(|| second.now().value());
        assert!(trace::is_there(&session));
        let (from, to) = {
            let of = || std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            (of(), of())
        };
        for listening in [&first, &second] {
            until(|| {
                for _ in 0..20 {
                    from.send_to(&[7; 1000], to.local_addr().unwrap()).unwrap();
                }
                let now = listening.now().value()?;
                (now.owner(own).sent > 1000.).then_some(())
            });
        }
        drop(first);
        until(|| (listeners.load(Ordering::Acquire) == 1).then_some(()));
        assert!(trace::is_there(&session), "the other still listens");
        drop(second);
        until(|| (listeners.load(Ordering::Acquire) == 0).then_some(()));
        until(|| (!trace::is_there(&session)).then_some(()));

        // The service ends while somebody listens: nothing of it is left.
        let third = begin();
        until(|| third.now().value());
        traffic.end();
        assert!(!trace::is_there(&session));
        until(|| (third.now() == Shown::Unavailable(Lack::NoAnswer)).then_some(()));
        assert!(!trace::is_there(&session));
    }
}

//! The window's part: listens to the service as long as somebody looks at the connections, on a thread of its own.

use std::fs::File;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::speed::{Now, Recent};
use super::trace::ticks;
use super::wire::{self, HEAD};
use super::PIPE;
use crate::heat::client::is_paused;
use crate::heat::sys::{server_of, Service};
use crate::source::{Lack, Shown};

/// What was measured longer ago is not said to be so now (SM-SAFE-10). In milliseconds.
const FRESH: u64 = 3500;
const BEGINS: Duration = Duration::from_secs(10);
/// How long it is waited before it is tried again.
const AGAIN: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);
/// `SECURITY_ANONYMOUS`: whoever is at the other end learns nothing of the person.
const NOBODY: u32 = 0;

enum State {
    Begins,
    Lacking(Lack),
    Heard(Arc<Now>, u64),
}

struct Inner {
    state: Mutex<State>,
    ends: AtomicBool,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ends(&self) -> bool {
        self.ends.load(Ordering::Acquire)
    }

    fn wait(&self, long: Duration) {
        for _ in 0..long.as_millis() / STEP.as_millis() {
            if self.ends() {
                return;
            }
            std::thread::sleep(STEP);
        }
    }

    /// Until it says nothing more.
    fn hear(&self, mut pipe: impl Read, wake: &dyn Fn()) {
        let mut recent = Recent::default();
        let mut head = [0; HEAD];
        while !self.ends() && pipe.read_exact(&mut head).is_ok() {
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
pub struct Listening(Arc<Inner>);

impl Listening {
    /// `wake` is called on another thread whenever there is something new.
    pub fn begin(wake: impl Fn() + Send + 'static) -> Listening {
        Listening::to(open_service, wake)
    }

    fn to(
        open: impl Fn() -> Result<File, Lack> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Listening {
        let inner = Arc::new(Inner {
            state: Mutex::new(State::Begins),
            ends: AtomicBool::new(false),
        });
        let own = inner.clone();
        std::thread::spawn(move || {
            while !own.ends() {
                let lack = match open() {
                    Ok(pipe) => {
                        own.hear(pipe, &wake);
                        Lack::NoAnswer
                    }
                    Err(lack) => lack,
                };
                *own.state() = State::Lacking(lack);
                wake();
                own.wait(AGAIN);
            }
        });
        Listening(inner)
    }

    pub fn now(&self) -> Shown<Arc<Now>> {
        match &*self.0.state() {
            State::Begins => Shown::Reading,
            State::Lacking(lack) => Shown::Unavailable(*lack),
            State::Heard(_, at) if !is_fresh(*at, ticks()) => Shown::Unavailable(Lack::NoAnswer),
            State::Heard(now, _) => Shown::Value(now.clone()),
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.ends.store(true, Ordering::Release);
    }
}

fn open_service() -> Result<File, Lack> {
    let service = Service::find().map_err(|_| Lack::NoAnswer)?;
    let service = service.ok_or(Lack::NotInstalled)?;
    if is_paused() {
        return Err(Lack::NoAnswer);
    }
    let process = service.runs(BEGINS).ok_or(Lack::NoAnswer)?;
    open(PIPE, process).ok_or(Lack::NoAnswer)
}

/// Only the service itself is believed, and not whoever has taken its name.
fn open(pipe: &str, process: u32) -> Option<File> {
    let mut options = File::options();
    let pipe = options.read(true).security_qos_flags(NOBODY).open(pipe);
    pipe.ok().filter(|pipe| server_of(pipe) == Some(process))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{service, trace};
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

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

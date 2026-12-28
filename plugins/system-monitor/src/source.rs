//! One value that is read on a thread of its own. Whoever shows it never waits: there is a value, it is being read, or
//! it cannot be had, and then nothing old is shown in its place (SM-REQ-111, SM-SAFE-10).

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

pub const LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown<T> {
    Reading,
    Value(T),
    Unavailable,
}

pub struct Source<T> {
    asks: Sender<()>,
    answers: Receiver<Option<T>>,
    /// When the one question that is on its way was asked. There is never more than one, however long it takes.
    asked: Option<Instant>,
    shown: Shown<T>,
}

impl<T: Clone + PartialEq + Send + 'static> Source<T> {
    /// `read` gives nothing when the value cannot be had. `wake` is called after each.
    pub fn new(
        mut read: impl FnMut() -> Option<T> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Source<T> {
        let (asks, asked) = channel::<()>();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            for () in asked {
                if tell.send(read()).is_err() {
                    return;
                }
                wake();
            }
        });
        Source {
            asks,
            answers,
            asked: None,
            shown: Shown::Reading,
        }
    }

    pub fn ask(&mut self, now: Instant) {
        if self.asked.is_none() && self.asks.send(()).is_ok() {
            self.asked = Some(now);
        }
    }

    pub fn shown(&self) -> &Shown<T> {
        &self.shown
    }

    pub fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    /// Takes in what has come, or that nothing has for too long. Whether something else is to be shown now.
    pub fn look(&mut self, now: Instant) -> bool {
        let new = match self.answers.try_recv() {
            Ok(answer) => {
                self.asked = None;
                answer.map_or(Shown::Unavailable, Shown::Value)
            }
            // The thread is gone: `read` broke down.
            Err(TryRecvError::Disconnected) => {
                self.asked = None;
                Shown::Unavailable
            }
            Err(TryRecvError::Empty) => match self.asked {
                Some(asked) if now.duration_since(asked) >= LIMIT => Shown::Unavailable,
                _ => return false,
            },
        };
        let changed = new != self.shown;
        self.shown = new;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_source_is_unavailable_and_asked_no_second_time() {
        let (go, wait) = channel::<()>();
        let (woken, wake) = channel();
        let mut n = 0;
        let read = move || {
            wait.recv().ok()?;
            n += 1;
            Some(n)
        };
        let mut source = Source::new(read, move || woken.send(()).unwrap());
        let start = Instant::now();
        source.ask(start);
        source.ask(start);
        assert!(!source.look(start + LIMIT - Duration::from_millis(1)));
        assert_eq!(source.shown(), &Shown::Reading);
        assert!(source.look(start + LIMIT));
        assert_eq!(source.shown(), &Shown::Unavailable);
        source.ask(start + LIMIT);
        go.send(()).unwrap();
        wake.recv().unwrap();
        assert!(source.look(start + LIMIT * 2));
        assert_eq!(source.shown(), &Shown::Value(1));
        // The value it had is gone as soon as the next is late.
        source.ask(start);
        assert!(source.look(start + LIMIT));
        assert_eq!(source.shown(), &Shown::Unavailable);
        go.send(()).unwrap();
        wake.recv().unwrap();
        source.look(start);
        assert_eq!(
            source.shown(),
            &Shown::Value(2),
            "two were read for three questions"
        );
    }

    #[test]
    fn one_that_breaks_down_is_unavailable() {
        let mut source = Source::new(|| -> Option<u8> { panic!("broken") }, || ());
        source.ask(Instant::now());
        while !source.look(Instant::now()) {
            std::thread::yield_now();
        }
        assert_eq!(source.shown(), &Shown::Unavailable);
        assert!(!source.is_asked(), "nothing is on its way");
    }
}

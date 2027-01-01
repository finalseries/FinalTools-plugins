//! One source of values, read on a thread of its own. Whoever shows them never waits: there is a value, it is being
//! read, or it cannot be had and why, and then nothing old is shown in its place (SM-REQ-111, 322 to 328, SM-SAFE-10).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use crate::metrics::rate::Moment;
use crate::metrics::sys;

pub const LIMIT: Duration = Duration::from_secs(5);

/// Why something cannot be had (SM-REQ-323). There is no other reason, and none is a guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lack {
    /// Refused, to somebody who is no administrator.
    Administrator,
    /// Refused to an administrator too.
    Denied,
    NoAnswer,
    Asleep,
    SleepUnknown,
    /// Nothing else uses the device, and to ask it would keep it from falling asleep.
    Unused,
    /// This computer has no such thing.
    NotProvided,
    /// It takes something that is not in place, and can be put there in the settings.
    NotInstalled,
    /// It could be had, and is left out because there may be something in it that is nobody's business.
    Withheld,
    Unreasonable,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown<T> {
    Reading,
    Value(T),
    Unavailable(Lack),
}

impl<T> Shown<T> {
    pub fn as_ref(&self) -> Shown<&T> {
        match self {
            Shown::Reading => Shown::Reading,
            Shown::Value(value) => Shown::Value(value),
            Shown::Unavailable(lack) => Shown::Unavailable(*lack),
        }
    }

    pub fn map<U>(self, to: impl FnOnce(T) -> U) -> Shown<U> {
        self.and_then(|value| Shown::Value(to(value)))
    }

    pub fn and_then<U>(self, to: impl FnOnce(T) -> Shown<U>) -> Shown<U> {
        match self {
            Shown::Reading => Shown::Reading,
            Shown::Value(value) => to(value),
            Shown::Unavailable(lack) => Shown::Unavailable(lack),
        }
    }

    pub fn value(self) -> Option<T> {
        match self {
            Shown::Value(value) => Some(value),
            _ => None,
        }
    }
}

impl<T> From<Result<T, Lack>> for Shown<T> {
    fn from(read: Result<T, Lack>) -> Shown<T> {
        read.map_or_else(Shown::Unavailable, Shown::Value)
    }
}

struct Answer<T> {
    began: Moment,
    took: Duration,
    gap: Duration,
    read: Result<T, Lack>,
}

/// When a reading was made, for whoever puts them one after the other.
#[derive(Clone, Copy, Debug)]
pub struct Read {
    /// When it began; of one that came too late, when it came: until then there was nothing.
    pub at: Instant,
    /// How long the computer had been asleep when it began, in 100 ns.
    pub slept: u64,
    /// How far from the one before it may be for the two to belong together (SM-EDGE-303).
    pub gap: Duration,
}

pub struct Source<T> {
    asks: Sender<Duration>,
    answers: Receiver<Answer<T>>,
    /// When the one question that is on its way was asked. There is never more than one, however long it takes.
    asked: Option<Instant>,
    shown: Shown<T>,
    /// When the reading of what is shown began.
    read: Instant,
    last: Option<Read>,
    /// The longest time between two readings that was set since the last question.
    longest: Duration,
    /// It was too late when it was last looked at.
    was_late: bool,
    /// Something else is to be shown since then, and nobody was told.
    is_untold: bool,
}

impl<T: Send + 'static> Source<T> {
    /// `read` is given how far apart two readings may be for one to go on from the other (SM-EDGE-303). `wake` is
    /// called after each.
    pub fn new(
        mut read: impl FnMut(Duration) -> Result<T, Lack> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Source<T> {
        let (asks, asked) = channel();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            for gap in asked {
                let began = sys::now();
                // One that breaks down is asked again like any other (SM-REQ-327).
                let read =
                    catch_unwind(AssertUnwindSafe(|| read(gap))).unwrap_or(Err(Lack::Unknown));
                let took = began.at.elapsed();
                let answer = Answer {
                    began,
                    took,
                    gap,
                    read,
                };
                if tell.send(answer).is_err() {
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
            read: Instant::now(),
            last: None,
            longest: Duration::ZERO,
            was_late: false,
            is_untold: false,
        }
    }

    /// From now on it is asked that often. What was too old by then does not become good again.
    pub fn every(&mut self, interval: Duration, now: Instant) {
        if self.old_at().is_some_and(|old| now >= old) {
            self.shown = Shown::Unavailable(Lack::NoAnswer);
            self.is_untold = !self.was_late;
        }
        self.longest = self.longest.max(interval);
    }

    /// Asks, unless it still has to answer. The next question comes `interval` later.
    pub fn ask(&mut self, now: Instant, interval: Duration) {
        self.every(interval, now);
        if self.asked.is_none() && self.asks.send(self.longest + LIMIT).is_ok() {
            self.asked = Some(now);
            self.longest = interval;
        }
    }

    pub fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    /// When the value there is becomes too old.
    fn old_at(&self) -> Option<Instant> {
        matches!(self.shown, Shown::Value(_)).then(|| self.read + self.longest + LIMIT)
    }

    /// When something is to be shown as missing although nothing comes.
    fn late_at(&self) -> Option<Instant> {
        let asked = self.asked.map(|asked| asked + LIMIT);
        asked.into_iter().chain(self.old_at()).min()
    }

    /// What there is to be shown at this moment: it is never older than it may be, however long nobody has looked
    /// (SM-REQ-325).
    pub fn shown(&self, now: Instant) -> Shown<&T> {
        match self.late_at() {
            Some(late) if now >= late => Shown::Unavailable(Lack::NoAnswer),
            _ => self.shown.as_ref(),
        }
    }

    /// When the reading of what is shown began.
    pub fn read_at(&self) -> Instant {
        self.read
    }

    /// The last one that came, whatever it was.
    pub fn last(&self) -> Option<Read> {
        self.last
    }

    /// When something else is to be shown although no answer comes.
    pub fn changes_at(&self) -> Option<Instant> {
        match self.is_untold {
            true => Some(self.read),
            false => self.late_at().filter(|_| !self.was_late),
        }
    }

    /// Somebody looks again after nobody did for a while. What is too old by now is as if it had not been read yet: the next
    /// answer is on its way, and nothing is wrong (SM-REQ-325).
    pub fn begin_again(&mut self, now: Instant) {
        self.look(now);
        if self.old_at().is_some_and(|old| now >= old) {
            self.shown = Shown::Reading;
            self.was_late = self.late_at().is_some_and(|late| now >= late);
        }
    }

    /// Takes in what has come, or that nothing has for too long. Whether something else is to be shown now.
    pub fn look(&mut self, now: Instant) -> bool {
        let new = match self.answers.try_recv() {
            Ok(answer) => {
                self.asked = None;
                let is_late = answer.took >= LIMIT;
                self.read = answer.began.at;
                self.last = Some(Read {
                    at: match is_late {
                        true => answer.began.at + answer.took,
                        false => answer.began.at,
                    },
                    slept: answer.began.slept,
                    gap: answer.gap,
                });
                self.shown = if is_late {
                    // It was shown as missing, and what it says is from then.
                    Shown::Unavailable(Lack::NoAnswer)
                } else {
                    answer.read.into()
                };
                true
            }
            Err(TryRecvError::Disconnected | TryRecvError::Empty) => false,
        };
        let is_late = self.late_at().is_some_and(|late| now >= late);
        let changed = std::mem::take(&mut self.is_untold) | new | (is_late != self.was_late);
        self.was_late = is_late;
        changed
    }
}

#[cfg(test)]
impl<T> Source<T> {
    /// It was asked at that moment and answers at once.
    pub fn give(&mut self, read: Result<T, Lack>, at: Instant, gap: Duration) {
        self.asked = None;
        self.shown = read.into();
        self.read = at;
        self.longest = gap - LIMIT;
        self.last = Some(Read { at, slept: 0, gap });
    }

    /// It was asked at that moment, and does not answer.
    pub fn hang(&mut self, at: Instant) {
        self.asked.get_or_insert(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: Duration = Duration::from_secs(1);
    const MOMENT: Duration = Duration::from_millis(1);

    #[test]
    fn a_silent_source_is_unavailable_and_asked_no_second_time() {
        let (go, wait) = channel::<()>();
        let (woken, wake) = channel();
        let mut n = 0;
        let read = move |_| {
            let _ = wait.recv();
            n += 1;
            Ok(n)
        };
        let mut source = Source::new(read, move || woken.send(()).unwrap());
        let start = Instant::now();
        source.ask(start, EVERY);
        source.ask(start, EVERY);
        assert!(!source.look(start + LIMIT - MOMENT));
        assert_eq!(source.shown(start + LIMIT - MOMENT), Shown::Reading);
        assert_eq!(source.changes_at(), Some(start + LIMIT));
        assert!(source.look(start + LIMIT));
        assert_eq!(source.changes_at(), None);
        let late = Shown::Unavailable(Lack::NoAnswer);
        assert_eq!(source.shown(start + LIMIT), late);
        source.ask(start + LIMIT, EVERY);
        go.send(()).unwrap();
        wake.recv().unwrap();
        assert!(source.look(start + LIMIT));
        assert_eq!(source.shown(Instant::now()), Shown::Value(&1));
        // The value it had is gone as soon as the next is late.
        let again = Instant::now();
        source.ask(again, EVERY);
        assert!(source.look(again + LIMIT));
        assert_eq!(source.shown(again + LIMIT), late);
        go.send(()).unwrap();
        wake.recv().unwrap();
        source.look(again);
        assert_eq!(
            source.shown(again),
            Shown::Value(&2),
            "two were read for three questions"
        );
    }

    #[test]
    fn a_value_is_not_shown_for_longer_than_it_holds() {
        let (woken, wake) = channel();
        let mut source = Source::new(|_| Ok(0), move || woken.send(()).unwrap());
        source.ask(Instant::now(), EVERY * 5);
        wake.recv().unwrap();
        source.look(Instant::now());
        let old = source.read_at() + EVERY * 5 + LIMIT;
        // Nobody has looked in between, as when the window was minimized.
        assert_eq!(source.shown(old - MOMENT), Shown::Value(&0));
        assert_eq!(source.shown(old), Shown::Unavailable(Lack::NoAnswer));
    }

    #[test]
    fn after_a_break_nothing_old_is_shown_and_nothing_is_said_to_be_wrong() {
        let (woken, wake) = channel();
        let mut source = Source::new(|_| Ok(0), move || woken.send(()).unwrap());
        // The answer came while nobody looked.
        source.ask(Instant::now(), EVERY);
        wake.recv().unwrap();
        let soon = Instant::now();
        source.begin_again(soon);
        assert_eq!(source.shown(soon), Shown::Value(&0));
        let later = soon + EVERY + LIMIT;
        source.begin_again(later);
        assert_eq!(source.shown(later), Shown::Reading);
        source.ask(later, EVERY);
        wake.recv().unwrap();
        source.look(Instant::now());
        assert_eq!(source.shown(Instant::now()), Shown::Value(&0));
    }

    #[test]
    fn what_was_too_old_is_not_made_good_by_a_longer_interval() {
        let (woken, wake) = channel();
        let mut source = Source::new(|_| Ok(0), move || woken.send(()).unwrap());
        source.ask(Instant::now(), EVERY);
        wake.recv().unwrap();
        source.look(Instant::now());
        let old = source.read_at() + EVERY + LIMIT;
        source.every(EVERY * 5, old);
        assert_eq!(source.shown(old), Shown::Unavailable(Lack::NoAnswer));
        assert!(source.look(old));
        assert!(!source.look(old));
        // Nor is it hidden by a question that is late too.
        source.ask(Instant::now(), EVERY);
        wake.recv().unwrap();
        source.look(Instant::now());
        source.ask(source.read_at(), EVERY);
        let late = source.read_at() + EVERY + LIMIT;
        source.every(EVERY * 5, late);
        assert!(source.changes_at().is_some_and(|at| at <= late));
        wake.recv().unwrap();
        assert!(source.look(late));
        // One that is still good is so for longer.
        source.ask(old, EVERY);
        wake.recv().unwrap();
        source.look(Instant::now());
        let read = source.read_at();
        source.every(EVERY * 5, read);
        assert_eq!(source.shown(read + EVERY + LIMIT), Shown::Value(&0));
    }

    #[test]
    fn one_that_breaks_down_is_unavailable_and_can_come_back() {
        let (woken, wake) = channel();
        let mut n = 0;
        let read = move |_| {
            n += 1;
            assert!(n > 1, "broken");
            Ok(n)
        };
        let mut source = Source::new(read, move || woken.send(()).unwrap());
        for expected in [Shown::Unavailable(Lack::Unknown), Shown::Value(&2)] {
            source.ask(Instant::now(), EVERY);
            wake.recv().unwrap();
            source.look(Instant::now());
            assert_eq!(source.shown(Instant::now()), expected);
            assert!(!source.is_asked());
        }
    }

    #[test]
    fn the_longest_time_there_was_between_two_questions_counts() {
        let (woken, wake) = channel();
        let mut source = Source::new(Ok, move || woken.send(()).unwrap());
        let ask = |source: &mut Source<Duration>, every| {
            source.ask(Instant::now(), every);
            wake.recv().unwrap();
            source.look(Instant::now());
            *source.shown(Instant::now()).value().unwrap()
        };
        assert_eq!(ask(&mut source, EVERY), EVERY + LIMIT);
        source.every(EVERY * 5, Instant::now());
        assert_eq!(ask(&mut source, EVERY), EVERY * 5 + LIMIT);
        assert_eq!(ask(&mut source, EVERY), EVERY + LIMIT);
        assert_eq!(ask(&mut source, EVERY * 2), EVERY * 2 + LIMIT);
    }
}

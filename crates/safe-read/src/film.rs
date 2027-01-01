//! The pictures of a file that moves, on their way from the process that reads it to whoever shows them. None is made
//! before it is asked for, and nobody waits for one: it is there when it is asked after, or it is not yet.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Has so many more pictures made of what is shown in that run.
pub(crate) type Ask = Arc<dyn Fn(u64, u32) + Send + Sync>;

/// One picture that takes the place of the one before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// As those of [`crate::Content`]. None if the one before it stays, and only the rest of this is news.
    pub parts: Vec<Arc<[u8]>>,
    /// How long it is seen.
    pub time: Duration,
    /// It was seen as often as the file says. What is asked for after it begins anew.
    pub last: bool,
    /// The file has more, but that is damaged: it goes on with the first one.
    pub lost: bool,
}

impl Frame {
    fn bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.len() as u64).sum()
    }
}

/// The pictures after the first one, which is in the content itself. One and the same for all who have it.
#[derive(Clone)]
pub struct Film(Arc<Line>);

struct Line {
    run: u64,
    time: Duration,
    ask: Ask,
    state: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    ready: VecDeque<Frame>,
    /// How many are being made.
    asked: u32,
    /// Bytes in the one that was taken last, which is seen.
    seen: u64,
    over: bool,
}

impl Film {
    pub(crate) fn new(run: u64, time: Duration, ask: Ask) -> Film {
        Film(Arc::new(Line {
            run,
            time,
            ask,
            state: Mutex::default(),
        }))
    }

    /// One without a process behind it: `ask` is told how many are wanted, and [`Film::add`] brings them.
    pub fn by_hand(time: Duration, ask: impl Fn(u32) + Send + Sync + 'static) -> Film {
        Film::new(0, time, Arc::new(move |_, n| ask(n)))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How long the first picture is seen.
    pub fn time(&self) -> Duration {
        self.0.time
    }

    /// Has more made until `most` are there or on their way.
    pub fn want(&self, most: u32) {
        let more = {
            let mut now = self.now();
            let has = now.ready.len() as u32 + now.asked;
            let more = if now.over {
                0
            } else {
                most.saturating_sub(has)
            };
            now.asked += more;
            more
        };
        if more > 0 {
            (self.0.ask)(self.0.run, more);
        }
    }

    /// The next one, if it is there.
    pub fn next(&self) -> Option<Frame> {
        let mut now = self.now();
        let frame = now.ready.pop_front()?;
        if !frame.parts.is_empty() {
            now.seen = frame.bytes();
        }
        Some(frame)
    }

    /// Whether nothing more comes, for something went wrong, and all that came was taken.
    pub fn is_over(&self) -> bool {
        let now = self.now();
        now.over && now.ready.is_empty()
    }

    /// False if nobody asked for it.
    pub fn add(&self, frame: Frame) -> bool {
        let mut now = self.now();
        if now.over || now.asked == 0 {
            return false;
        }
        now.asked -= 1;
        now.ready.push_back(frame);
        true
    }

    pub fn end(&self) {
        let mut now = self.now();
        (now.over, now.asked) = (true, 0);
    }

    pub(crate) fn is_waited_for(&self) -> bool {
        self.now().asked > 0
    }

    /// What those that came take, with the one that is seen.
    pub(crate) fn bytes(&self) -> u64 {
        let now = self.now();
        now.seen + now.ready.iter().map(Frame::bytes).sum::<u64>()
    }
}

impl PartialEq for Film {
    fn eq(&self, other: &Film) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Film {}

impl std::fmt::Debug for Film {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let now = self.now();
        write!(to, "Film({} there, {} asked", now.ready.len(), now.asked)?;
        write!(to, "{})", if now.over { ", over" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn no_more_are_made_than_are_asked_for() {
        let asked = Arc::new(AtomicU32::new(0));
        let to = asked.clone();
        let film = Film::by_hand(Duration::from_millis(20), move |n| {
            to.fetch_add(n, Ordering::Relaxed);
        });
        let frame = |n: u8| Frame {
            parts: vec![vec![n; 10].into()],
            time: Duration::from_millis(20),
            last: false,
            lost: false,
        };
        assert!(!film.add(frame(0)), "nobody asked");
        film.want(2);
        film.want(2);
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        assert!(film.next().is_none() && film.is_waited_for());
        assert!(film.add(frame(1)) && film.add(frame(2)) && !film.add(frame(3)));
        film.want(2);
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        assert_eq!((film.bytes(), film.next()), (20, Some(frame(1))));
        assert_eq!(film.bytes(), 20, "the one that is seen counts");
        film.want(2);
        assert_eq!(asked.load(Ordering::Relaxed), 3);
        film.end();
        // What came before that is still to be seen.
        assert!(!film.add(frame(3)) && !film.is_over());
        assert_eq!(film.next(), Some(frame(2)));
        assert!(film.is_over() && film.next().is_none());
        film.want(2);
        assert_eq!(asked.load(Ordering::Relaxed), 3);
    }
}

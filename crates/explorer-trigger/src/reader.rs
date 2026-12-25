//! Whoever asks File Explorer, on a thread of its own: it may not answer. A call that takes too long is given up, and where
//! even that does not help the thread is left alone and another one asks from then on.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::before::List;
use crate::machine::{Reading, Source};

/// A question that is not answered by then is taken back.
pub const PATIENCE: Duration = Duration::from_millis(800);
/// Taking it back may take this long.
const GRACE: Duration = Duration::from_millis(500);
/// Threads that hang, at most. Then the last one is waited for.
const STUCK: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// What is selected in this list, for a press.
    Press(u64, List),
    /// The same, to know it before a key comes. The number is given back.
    Ahead(u64, List),
    /// The tab in front in this window.
    Look(u64, Source),
    /// Whether an input method has what is typed in this window; for letter `.0`.
    InputMethod(u64, isize),
    /// What was found out about windows holds no more.
    Forget,
}

#[derive(Debug)]
pub enum Said {
    Press(u64, Option<Reading>),
    Ahead(u64, Option<Reading>),
    Look(u64, Option<Reading>),
    InputMethod(u64, bool),
}

/// What is asked.
pub trait Explorer {
    fn list(&mut self, list: List) -> Option<Reading>;
    fn front(&mut self, source: Source) -> Option<Reading>;
    fn has_input_method(&mut self, window: isize) -> bool;
    fn forget(&mut self);
}

/// How to reach it, on the thread that asks.
pub trait Way: Send + Sync + 'static {
    type Explorer: Explorer;
    fn open(&self) -> Self::Explorer;
    /// Gives up what the thread of this number is waiting for.
    fn take_back(&self, thread: u32);
}

pub struct Reader<W: Way> {
    way: Arc<W>,
    answer: Arc<dyn Fn(Said) + Send + Sync>,
    asker: Option<Asker>,
    stuck: Arc<AtomicU32>,
}

/// What is to be asked yet. Of all but presses only the last of a kind is of interest, so it never gets long.
#[derive(Default)]
struct Queue {
    asks: VecDeque<(Ask, Instant)>,
    /// Before anything else is asked.
    forget: bool,
}

impl Queue {
    /// Whether there is one more now, and not another one in the place of one.
    fn add(&mut self, ask: Ask, now: Instant) -> bool {
        let kind = std::mem::discriminant(&ask);
        let old = |a: &&mut (Ask, Instant)| std::mem::discriminant(&a.0) == kind;
        match (ask, self.asks.iter_mut().find(old)) {
            // It is a question like the others, so that the thread wakes up for it also if there is none after it.
            (Ask::Forget, _) => return !std::mem::replace(&mut self.forget, true),
            (Ask::Press(..), _) | (_, None) => {
                self.asks.push_back((ask, now));
                return true;
            }
            (_, Some(old)) => *old = (ask, now),
        }
        false
    }

    /// A press goes first: somebody waits for it.
    fn next(&mut self) -> Option<(Ask, Instant)> {
        let press = |a: &(Ask, Instant)| matches!(a.0, Ask::Press(..));
        let at = self.asks.iter().position(press).unwrap_or(0);
        self.asks.remove(at)
    }
}

type Shared = Arc<Mutex<Queue>>;

fn locked(queue: &Shared) -> MutexGuard<'_, Queue> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Asker {
    queue: Shared,
    /// Once for each that is in it, and for what is to be forgotten.
    more: Sender<()>,
    done: Receiver<()>,
    /// Its number for Windows, once it runs.
    thread: Arc<AtomicU32>,
    /// The questions that are open, and since when the first of them is.
    open: usize,
    since: Instant,
    taken_back: bool,
    /// Leave it alone: it tells nobody anything any more, and counts as stuck until it ends.
    left: Arc<AtomicU32>,
}

const HERE: u32 = 0;
const LEFT: u32 = 1;
const GONE: u32 = 2;

impl<W: Way> Reader<W> {
    pub fn new(way: W, answer: impl Fn(Said) + Send + Sync + 'static) -> Reader<W> {
        Reader {
            way: Arc::new(way),
            answer: Arc::new(answer),
            asker: None,
            stuck: Arc::default(),
        }
    }

    pub fn ask(&mut self, ask: Ask, now: Instant) {
        self.ask_of(ask, now, now);
    }

    /// One that was asked for at `asked`.
    fn ask_of(&mut self, ask: Ask, asked: Instant, now: Instant) {
        self.count(now);
        if self.asker.is_none() {
            // Nothing is known of any window yet.
            if ask == Ask::Forget {
                return;
            }
            self.asker = self.start(now);
        }
        let Some(asker) = &mut self.asker else {
            return;
        };
        if !locked(&asker.queue).add(ask, asked) {
            return;
        }
        if asker.more.send(()).is_ok() {
            if asker.open == 0 {
                asker.since = now;
            }
            asker.open += 1;
        } else {
            self.asker = None;
        }
    }

    /// When to call [`Reader::tick`].
    pub fn due(&self) -> Option<Instant> {
        let asker = self.asker.as_ref().filter(|a| a.open > 0)?;
        let late = PATIENCE
            + if asker.taken_back {
                GRACE
            } else {
                Duration::ZERO
            };
        Some(asker.since + late)
    }

    /// The questions that are answered by now.
    fn count(&mut self, now: Instant) {
        if let Some(asker) = &mut self.asker {
            while asker.done.try_recv().is_ok() {
                asker.open = asker.open.saturating_sub(1);
                (asker.since, asker.taken_back) = (now, false);
            }
        }
    }

    pub fn tick(&mut self, now: Instant) {
        self.count(now);
        let Some(asker) = &mut self.asker else {
            return;
        };
        if asker.open == 0 || now < asker.since + PATIENCE {
            return;
        }
        if !asker.taken_back {
            asker.taken_back = true;
            self.way.take_back(asker.thread.load(Ordering::Acquire));
        } else if now >= asker.since + PATIENCE + GRACE {
            if self.stuck.load(Ordering::Acquire) < STUCK {
                self.leave(now);
            } else {
                // Once more, from the start.
                (asker.since, asker.taken_back) = (now, false);
            }
        }
    }

    /// The presses that wait behind what it hangs in go to the next one, with the time they have left.
    fn leave(&mut self, now: Instant) {
        let Some(mut asker) = self.asker.take() else {
            return;
        };
        let mut queue = locked(&asker.queue);
        // It went on just now, and may be at the next question already.
        if asker.done.try_recv().is_ok() {
            drop(queue);
            asker.open = asker.open.saturating_sub(1);
            (asker.since, asker.taken_back) = (now, false);
            self.asker = Some(asker);
            return;
        }
        self.stuck.fetch_add(1, Ordering::AcqRel);
        if asker.left.swap(LEFT, Ordering::AcqRel) == GONE {
            self.stuck.fetch_sub(1, Ordering::AcqRel);
        }
        let asks = std::mem::take(&mut queue.asks);
        drop(queue);
        for (ask, asked) in asks {
            if matches!(ask, Ask::Press(..)) && now < asked + PATIENCE {
                self.ask_of(ask, asked, now);
            }
        }
    }

    fn start(&self, now: Instant) -> Option<Asker> {
        let (more, any) = channel();
        let (tell, done) = channel();
        let queue = Shared::default();
        let asked = queue.clone();
        let (thread, left) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(HERE)));
        let (way, answer) = (self.way.clone(), self.answer.clone());
        let (number, leave, stuck) = (thread.clone(), left.clone(), self.stuck.clone());
        let run = move || {
            number.store(crate::win::thread(), Ordering::Release);
            let mut explorer = way.open();
            while let Ok(()) = any.recv() {
                let (forget, next) = {
                    let mut queue = locked(&asked);
                    (std::mem::take(&mut queue.forget), queue.next())
                };
                if forget {
                    explorer.forget();
                }
                let said = next.and_then(|(ask, since)| match ask {
                    // Whoever pressed it does not wait any more, and the next one does.
                    Ask::Press(number, _) if since.elapsed() >= PATIENCE => {
                        Some(Said::Press(number, None))
                    }
                    ask => put(&mut explorer, ask),
                });
                if leave.load(Ordering::Acquire) == LEFT {
                    break;
                }
                // First that it is done, or it is taken for late when the answer is heard.
                let _ = tell.send(());
                if let Some(said) = said {
                    answer(said);
                }
            }
            drop(explorer);
            if leave.swap(GONE, Ordering::AcqRel) == LEFT {
                stuck.fetch_sub(1, Ordering::AcqRel);
            }
        };
        let name = std::thread::Builder::new().name("explorer-reader".into());
        name.spawn(run).ok()?;
        Some(Asker {
            queue,
            more,
            done,
            thread,
            open: 0,
            since: now,
            taken_back: false,
            left,
        })
    }
}

fn put(explorer: &mut impl Explorer, ask: Ask) -> Option<Said> {
    Some(match ask {
        Ask::Press(number, list) => Said::Press(number, explorer.list(list)),
        Ask::Ahead(number, list) => Said::Ahead(number, explorer.list(list)),
        Ask::Look(number, source) => Said::Look(number, explorer.front(source)),
        Ask::InputMethod(letter, window) => {
            Said::InputMethod(letter, explorer.has_input_method(window))
        }
        // Not in the queue.
        Ask::Forget => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Condvar, Mutex, PoisonError};

    const LIST: List = List { window: 1, view: 2 };

    #[test]
    fn a_press_is_next_and_of_the_rest_only_the_last() {
        let (mut queue, now) = (Queue::default(), Instant::now());
        let source = Source { window: 1, tab: 2 };
        for n in 0..100 {
            let new = n == 0;
            assert_eq!(queue.add(Ask::Ahead(n, LIST), now), new);
            assert_eq!(queue.add(Ask::Look(n, source), now), new);
            assert_eq!(queue.add(Ask::InputMethod(n, 1), now), new);
            assert_eq!(queue.add(Ask::Forget, now), new);
        }
        assert!(queue.add(Ask::Press(1, LIST), now) && queue.add(Ask::Press(2, LIST), now));
        assert!(queue.forget);
        let all: Vec<_> = std::iter::from_fn(|| queue.next()).map(|a| a.0).collect();
        let last = [
            Ask::Press(1, LIST),
            Ask::Press(2, LIST),
            Ask::Ahead(99, LIST),
            Ask::Look(99, source),
            Ask::InputMethod(99, 1),
        ];
        assert_eq!(all, last);
    }

    /// One that hangs for as long as it is told to, whatever is taken back.
    #[derive(Clone, Default)]
    struct Hung(Arc<(Mutex<bool>, Condvar)>, Arc<AtomicU32>);

    impl Hung {
        fn set(&self, hung: bool) {
            *self.0 .0.lock().unwrap_or_else(PoisonError::into_inner) = hung;
            self.0 .1.notify_all();
        }
    }

    impl Explorer for Hung {
        fn list(&mut self, _: List) -> Option<Reading> {
            let hung = self.0 .0.lock().unwrap();
            drop(self.0 .1.wait_while(hung, |hung| *hung).unwrap());
            None
        }

        fn front(&mut self, _: Source) -> Option<Reading> {
            None
        }

        fn has_input_method(&mut self, _: isize) -> bool {
            false
        }

        fn forget(&mut self) {
            self.1.fetch_add(1, Ordering::AcqRel);
        }
    }

    impl Way for Hung {
        type Explorer = Hung;

        fn open(&self) -> Hung {
            self.clone()
        }

        fn take_back(&self, thread: u32) {
            assert_ne!(thread, 0);
        }
    }

    #[test]
    fn what_holds_no_more_is_forgotten_also_if_nothing_is_asked_after_it() {
        let (hung, (said, hear)) = (Hung::default(), channel());
        let said = Mutex::new(said);
        let mut reader = Reader::new(hung.clone(), move |s| {
            let _ = said.lock().unwrap().send(s);
        });
        let (now, soon) = (Instant::now(), Duration::from_secs(5));
        reader.ask(Ask::Press(1, LIST), now);
        assert!(hear.recv_timeout(soon).is_ok());
        reader.ask(Ask::Forget, now);
        while hung.1.load(Ordering::Acquire) == 0 || reader.due().is_some() {
            assert!(now.elapsed() < soon);
            std::thread::sleep(Duration::from_millis(5));
            reader.count(now);
        }
        assert_eq!(hung.1.load(Ordering::Acquire), 1);
    }

    /// Only the first that is opened hangs.
    struct First(Hung, AtomicU32);

    impl Way for First {
        type Explorer = Hung;

        fn open(&self) -> Hung {
            match self.1.fetch_add(1, Ordering::AcqRel) {
                0 => self.0.clone(),
                _ => Hung::default(),
            }
        }

        fn take_back(&self, _: u32) {}
    }

    #[test]
    fn a_press_does_not_go_with_a_look_ahead_that_hangs() {
        let (hung, (said, hear)) = (Hung::default(), channel());
        hung.set(true);
        let said = Mutex::new(said);
        let mut reader = Reader::new(First(hung.clone(), AtomicU32::new(0)), move |s| {
            let _ = said.lock().unwrap().send(s);
        });
        let (mut now, soon) = (Instant::now(), Duration::from_secs(5));
        reader.ask(Ask::Ahead(1, LIST), now);
        // The thread is to have begun.
        std::thread::sleep(Duration::from_millis(50));
        now += PATIENCE;
        reader.tick(now);
        // One that nobody waits for any more, and one that somebody does.
        reader.ask(Ask::Press(2, LIST), now - PATIENCE);
        reader.ask(Ask::Press(3, LIST), now);
        now += GRACE;
        reader.tick(now);
        assert!(matches!(hear.recv_timeout(soon), Ok(Said::Press(3, _))));
        assert_eq!(reader.stuck.load(Ordering::Acquire), 1);
        hung.set(false);
        assert!(hear.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(reader.stuck.load(Ordering::Acquire), 0);
    }

    #[test]
    fn one_that_hangs_is_left_and_at_most_so_many_of_them() {
        let (hung, (said, hear)) = (Hung::default(), channel());
        let said = Mutex::new(said);
        let mut reader = Reader::new(hung.clone(), move |s| {
            let _ = said.lock().unwrap().send(s);
        });
        let mut now = Instant::now();
        let soon = Duration::from_secs(5);
        reader.ask(Ask::Press(1, LIST), now);
        assert!(matches!(hear.recv_timeout(soon), Ok(Said::Press(1, None))));

        hung.set(true);
        for number in 2..9 {
            reader.ask(Ask::Press(number, LIST), now);
            // The thread is to have begun.
            std::thread::sleep(Duration::from_millis(20));
            for _ in 0..2 {
                now = reader.due().unwrap();
                reader.tick(now);
            }
        }
        assert_eq!(reader.stuck.load(Ordering::Acquire), STUCK);
        assert!(hear.try_recv().is_err());

        hung.set(false);
        // The one that was not given up answers all it was asked; those that were say nothing.
        let mut heard = Vec::new();
        while let Ok(Said::Press(number, _)) = hear.recv_timeout(Duration::from_millis(300)) {
            heard.push(number);
        }
        assert_eq!(heard, [5, 6, 7, 8]);
        assert_eq!(reader.stuck.load(Ordering::Acquire), 0);
        reader.tick(now);
        assert_eq!(reader.due(), None);
    }
}

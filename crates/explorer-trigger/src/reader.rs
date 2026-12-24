//! Whoever asks File Explorer, on a thread of its own: it may not answer. A call that takes too long is given up, and where
//! even that does not help the thread is left alone and another one asks from then on.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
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

struct Asker {
    ask: Sender<Ask>,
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
        if asker.ask.send(ask).is_ok() {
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
                self.leave();
            } else {
                // Once more, from the start.
                (asker.since, asker.taken_back) = (now, false);
            }
        }
    }

    fn leave(&mut self) {
        if let Some(asker) = self.asker.take() {
            self.stuck.fetch_add(1, Ordering::AcqRel);
            if asker.left.swap(LEFT, Ordering::AcqRel) == GONE {
                self.stuck.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    fn start(&self, now: Instant) -> Option<Asker> {
        let (ask, asked) = channel();
        let (tell, done) = channel();
        let (thread, left) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(HERE)));
        let (way, answer) = (self.way.clone(), self.answer.clone());
        let (number, leave, stuck) = (thread.clone(), left.clone(), self.stuck.clone());
        let run = move || {
            number.store(crate::win::thread(), Ordering::Release);
            let mut explorer = way.open();
            while let Ok(ask) = asked.recv() {
                let said = put(&mut explorer, ask);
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
            ask,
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
        Ask::Forget => {
            explorer.forget();
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Condvar, Mutex, PoisonError};

    const LIST: List = List { window: 1, view: 2 };

    /// One that hangs for as long as it is told to, whatever is taken back.
    #[derive(Clone, Default)]
    struct Hung(Arc<(Mutex<bool>, Condvar)>);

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

        fn forget(&mut self) {}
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

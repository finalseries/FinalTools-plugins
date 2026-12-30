//! The [`Store`] on a thread of its own, so that a slow disk holds up no window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use super::store::{ChoiceFailure, Failure, NotCleared, Pick, State, Store};
use super::Changes;
use crate::diagnostics::{note, Event};

/// How often what cannot be read is tried again. SM-REQ-213 wants it within 10 seconds.
const AGAIN: Duration = Duration::from_secs(2);

pub enum Ask {
    /// All that is not kept yet, with a number for the answer, and with [`super::store::Ready::writes`] as it was heard
    /// last.
    Save(u64, Changes, u64),
    /// Something that only counts once it is kept, and is not wanted any more when it cannot be (SM-REQ-1029).
    Firm(u64, Changes),
    /// What could not be kept is not wanted any more. With [`super::store::Ready::writes`] as it was heard last:
    /// what a busy disk took in after that is taken back.
    Forget(u64),
    Choose(Pick),
    Reset,
    ClearKept,
    /// Says when all before it was done, and whether nothing is left to be kept. Tries that once more, which has an
    /// answer of its own.
    Finish(Sender<Result<(), Failure>>),
}

#[derive(Debug)]
pub enum Answer {
    State(State),
    Saved(u64, State, Result<(), Failure>),
    Firm(u64, State, Result<(), Failure>),
    Chosen(State, Result<Option<String>, ChoiceFailure>),
    Reset(State, Result<(), Failure>),
    KeptCleared(State, Result<(), NotCleared>),
}

#[derive(Clone)]
pub struct Keeper {
    asks: Sender<Ask>,
    /// See [`Store::given_up`]: a request waits behind a busy disk, and this does not.
    given_up: Arc<AtomicBool>,
}

impl Keeper {
    /// `open` reads the files, which is done on that thread too. The first answer says what was read.
    pub fn start(
        open: impl FnOnce() -> Store + Send + 'static,
        tell: impl Fn(Answer) + Send + 'static,
    ) -> Keeper {
        let (asks, rx) = channel();
        let given_up = Arc::new(AtomicBool::new(false));
        let of_store = given_up.clone();
        std::thread::spawn(move || {
            let mut store = open();
            store.given_up = of_store;
            tell(Answer::State(store.state()));
            work(store, &rx, &tell);
        });
        Keeper { asks, given_up }
    }

    pub fn ask(&self, ask: Ask) {
        if matches!(ask, Ask::Forget(_)) {
            self.given_up.store(true, Ordering::SeqCst);
        }
        let _ = self.asks.send(ask);
    }

    /// Waits, no longer than `limit`, until everything is kept. [`Failure::Late`] says that it may still be.
    pub fn finish(&self, limit: Duration) -> Result<(), Failure> {
        let (tx, rx) = channel();
        self.ask(Ask::Finish(tx));
        rx.recv_timeout(limit).unwrap_or(Err(Failure::Late))
    }
}

/// Keeps `changes`, or has them in `left`.
fn save(
    store: &mut Store,
    left: &mut Option<(u64, Changes)>,
    (serial, changes): (u64, Changes),
    tell: &dyn Fn(Answer),
) -> Result<(), Failure> {
    let result = store.save(&changes, now());
    if let Err(e) = result {
        note(Event::SettingsNotSaved(e.code()));
        *left = Some((serial, changes));
    }
    tell(Answer::Saved(serial, store.state(), result));
    result
}

fn now() -> i64 {
    crate::time::now()
}

fn work(mut store: Store, asks: &Receiver<Ask>, tell: &dyn Fn(Answer)) {
    // What could not be kept, with the number of its request.
    let mut left: Option<(u64, Changes)> = None;
    let mut next = None;
    loop {
        let ask = match next.take() {
            Some(ask) => ask,
            None if !store.is_waiting() => match asks.recv() {
                Ok(ask) => ask,
                Err(_) => return,
            },
            None => match asks.recv_timeout(AGAIN) {
                Ok(ask) => ask,
                Err(RecvTimeoutError::Timeout) => {
                    if store.retry() {
                        tell(Answer::State(store.state()));
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        match ask {
            Ask::Save(mut serial, mut changes, mut heard) => {
                // Of many in a row, each with all that is to be kept, the last will do (SM-EDGE-208).
                for later in asks.try_iter() {
                    match later {
                        Ask::Save(s, c, h) => (serial, changes, heard) = (s, c, h),
                        other => {
                            next = Some(other);
                            break;
                        }
                    }
                }
                left = None;
                store.heard(heard);
                let _ = save(&mut store, &mut left, (serial, changes), tell);
            }
            Ask::Firm(number, changes) => {
                let result = store.save_firmly(&changes, now());
                if let Err(e) = result {
                    note(Event::SettingsNotSaved(e.code()));
                }
                tell(Answer::Firm(number, store.state(), result));
            }
            Ask::Forget(heard) => {
                left = None;
                store.given_up.store(false, Ordering::SeqCst);
                if let Err(e) = store.take_back(heard) {
                    note(Event::SettingsNotSaved(e.code()));
                }
            }
            Ask::Choose(pick) => {
                let result = store.choose(pick, now());
                note(Event::SettingsChosen(match &result {
                    Ok(_) => 0,
                    Err(ChoiceFailure::NotKept(e) | ChoiceFailure::NotSaved(e)) => e.code(),
                }));
                tell(Answer::Chosen(store.state(), result));
            }
            Ask::Reset => {
                let result = store.reset(now());
                if result.is_ok() {
                    left = None;
                }
                note(Event::SettingsReset(result.err().map_or(0, Failure::code)));
                tell(Answer::Reset(store.state(), result));
            }
            Ask::ClearKept => {
                let result = store.clear_kept();
                tell(Answer::KeptCleared(store.state(), result));
            }
            Ask::Finish(done) => {
                let result = match left.take() {
                    Some(last) => save(&mut store, &mut left, last, tell),
                    None => Ok(()),
                };
                let _ = done.send(result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::{FILE, PREVIOUS};
    use super::super::{APPEARANCE, ITEMS};
    use super::*;
    use crate::disk::tests::Temp;
    use crate::disk::{Folder, Step};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn saved(folder: &Folder) -> usize {
        match Store::open(folder.clone(), &ITEMS, false).state() {
            State::Ready(ready) => ready.values[APPEARANCE],
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn of_a_hundred_changes_the_last_is_kept() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        let keeper = {
            let folder = folder.clone();
            Keeper::start(move || Store::open(folder, &ITEMS, false), |_| ())
        };
        for n in 1..=100 {
            keeper.ask(Ask::Save(
                n,
                Changes::from([(APPEARANCE, n as usize % 3)]),
                0,
            ));
        }
        keeper.finish(Duration::from_secs(10)).unwrap();
        assert_eq!(saved(&folder), 100 % 3);
    }

    #[test]
    fn what_failed_is_tried_again_at_the_end_unless_it_is_forgotten() {
        let temp = Temp::new();
        let full = Arc::new(AtomicBool::new(true));
        let is_full = full.clone();
        let folder = Folder::with_fault(&temp.0, move |step, _| {
            (step == Step::Write && is_full.load(Ordering::Relaxed))
                .then(|| std::io::Error::from_raw_os_error(112))
        });
        let start = || {
            let folder = folder.clone();
            Keeper::start(move || Store::open(folder, &ITEMS, false), |_| ())
        };
        let limit = Duration::from_secs(10);

        let keeper = start();
        keeper.ask(Ask::Save(1, Changes::from([(APPEARANCE, 2)]), 0));
        assert_eq!(keeper.finish(limit), Err(Failure::Full));
        full.store(false, Ordering::Relaxed);
        assert_eq!(keeper.finish(limit), Ok(()));
        assert_eq!(saved(&folder), 2);

        full.store(true, Ordering::Relaxed);
        let keeper = start();
        keeper.ask(Ask::Save(1, Changes::from([(APPEARANCE, 1)]), 0));
        keeper.ask(Ask::Forget(0));
        assert_eq!(keeper.finish(limit), Ok(()));
        full.store(false, Ordering::Relaxed);
        assert_eq!(keeper.finish(limit), Ok(()));
        assert_eq!(saved(&folder), 2);
    }

    /// A disk that is busy and then takes it after all.
    #[test]
    fn what_was_given_up_is_not_kept_by_a_disk_that_was_late() {
        let temp = Temp::new();
        Store::open(Folder::new(&temp.0), &ITEMS, false)
            .save(&Changes::from([(APPEARANCE, 1)]), 0)
            .unwrap();
        // Held where it writes the new content, and where it has put it in place already.
        for held in [FILE, PREVIOUS] {
            let (reached, is_reached) = channel();
            let (go, wait) = channel::<()>();
            let wait = std::sync::Mutex::new(wait);
            let folder = Folder::with_fault(&temp.0, move |step, name| {
                if step == Step::Write && name == held {
                    let _ = reached.send(());
                    let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10));
                }
                None
            });
            let keeper = Keeper::start(move || Store::open(folder, &ITEMS, false), |_| ());
            keeper.ask(Ask::Save(1, Changes::from([(APPEARANCE, 2)]), 0));
            is_reached.recv().unwrap();
            let late = keeper.finish(Duration::from_millis(50));
            assert_eq!(late, Err(Failure::Late));
            keeper.ask(Ask::Forget(0));
            drop(go);
            assert_eq!(keeper.finish(Duration::from_secs(10)), Ok(()));
            assert_eq!(saved(&Folder::new(&temp.0)), 1, "{held}");
        }

        // It was kept before it was given up, and nobody had heard of that.
        let folder = Folder::new(&temp.0);
        let of = folder.clone();
        let keeper = Keeper::start(move || Store::open(of, &ITEMS, false), |_| ());
        keeper.ask(Ask::Save(1, Changes::from([(APPEARANCE, 2)]), 0));
        keeper.finish(Duration::from_secs(10)).unwrap();
        assert_eq!(saved(&folder), 2);
        // And one more after it, of which nobody had heard either.
        keeper.ask(Ask::Save(2, Changes::from([(APPEARANCE, 0)]), 0));
        keeper.finish(Duration::from_secs(10)).unwrap();
        assert_eq!(saved(&folder), 0);
        keeper.ask(Ask::Forget(0));
        keeper.finish(Duration::from_secs(10)).unwrap();
        assert_eq!(saved(&folder), 1);
    }

    #[test]
    fn what_cannot_be_read_is_told_when_it_can_be() {
        let temp = Temp::new();
        let plain = Folder::new(&temp.0);
        Store::open(plain.clone(), &ITEMS, false)
            .save(&Changes::from([(APPEARANCE, 1)]), 0)
            .unwrap();
        let busy = Arc::new(AtomicBool::new(true));
        let is_busy = busy.clone();
        let folder = Folder::with_fault(&temp.0, move |step, _| {
            (step == Step::Read && is_busy.load(Ordering::Relaxed))
                .then(|| std::io::Error::from_raw_os_error(32))
        });
        let (tx, rx) = channel();
        let store = Store::open(folder, &ITEMS, false);
        assert!(matches!(store.state(), State::Busy));
        let _keeper = Keeper::start(|| store, move |a| tx.send(a).unwrap());
        assert!(matches!(rx.recv().unwrap(), Answer::State(State::Busy)));
        assert!(rx.recv_timeout(Duration::from_millis(2500)).is_err());
        busy.store(false, Ordering::Relaxed);
        match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            Answer::State(State::Ready(ready)) => assert_eq!(ready.values[APPEARANCE], 1),
            other => panic!("{other:?}"),
        }
    }
}

//! What there is to know of one process beyond the list, and what its program's file says. Each is asked once for a
//! process, on a thread of its own.

use std::collections::HashMap;
use std::hash::Hash;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use super::identity::Identity;
use super::outside::{Outside, LONG, SHORT};
use super::program::{self, Claims};
use super::sys::device;
use super::sys::file::{self, NotRead, Place, Unread};
use super::sys::plug::{self, Volume};
use super::sys::process::{Account, NotOpen, Process, Rights};
use crate::source::{Lack, Shown, LIMIT};

/// Answers questions one after the other, and keeps the answers.
pub struct Worker<K, V> {
    asks: Sender<K>,
    answers: Receiver<(K, V)>,
    all: HashMap<K, State<V>>,
}

struct State<V> {
    asked: Option<Instant>,
    is: Option<V>,
}

impl<K: Clone + Eq + Hash + Send + 'static, V: PartialEq + Send + 'static> Worker<K, V> {
    /// `instead` is the answer when `answer` breaks down.
    pub fn new(
        mut answer: impl FnMut(&K) -> V + Send + 'static,
        instead: impl Fn() -> V + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Worker<K, V> {
        let (asks, asked) = channel::<K>();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            let mut next = asked.recv().ok();
            let mut woke: Option<Instant> = None;
            while let Some(of) = next {
                let is = catch_unwind(AssertUnwindSafe(|| answer(&of)));
                if tell.send((of, is.unwrap_or_else(|_| instead()))).is_err() {
                    return;
                }
                next = asked.try_recv().ok();
                // Hundreds are asked about at once: whoever waits does not have to look at each by itself.
                let is_long = |woke: Instant| woke.elapsed() > Duration::from_millis(100);
                if next.is_none() || woke.is_none_or(is_long) {
                    wake();
                    woke = Some(Instant::now());
                }
                next = next.or_else(|| asked.recv().ok());
            }
        });
        Worker {
            asks,
            answers,
            all: HashMap::new(),
        }
    }

    /// Asks about all that are new or that `is_due` says of, and forgets those that are not there any more. One that was
    /// asked and has not answered is not asked again.
    pub fn want(
        &mut self,
        all: impl IntoIterator<Item = K>,
        is_due: impl Fn(&V) -> bool,
        now: Instant,
    ) {
        let mut before = std::mem::take(&mut self.all);
        for of in all {
            if self.all.contains_key(&of) {
                continue;
            }
            let mut state = before.remove(&of).unwrap_or(State {
                asked: None,
                is: None,
            });
            if state.asked.is_none() && state.is.as_ref().is_none_or(&is_due) {
                state.asked = self.asks.send(of.clone()).is_ok().then_some(now);
            }
            self.all.insert(of, state);
        }
    }

    /// Whether it was wanted the last time.
    pub fn knows(&self, of: &K) -> bool {
        self.all.contains_key(of)
    }

    /// Asks once more about one whose answer may be another by now.
    pub fn again(&mut self, of: &K, now: Instant) {
        if let Some(state) = self.all.get_mut(of).filter(|s| s.asked.is_none()) {
            state.asked = self.asks.send(of.clone()).is_ok().then_some(now);
        }
    }

    /// Takes in what has come. Whether anything is another than it was: what was refused mostly is again.
    pub fn look(&mut self) -> bool {
        let mut any = false;
        while let Ok((of, is)) = self.answers.try_recv() {
            if let Some(state) = self.all.get_mut(&of) {
                any |= state.is.as_ref() != Some(&is);
                *state = State {
                    asked: None,
                    is: Some(is),
                };
            }
        }
        any
    }

    pub fn shown(&self, of: &K, now: Instant) -> Shown<&V> {
        match self.all.get(of) {
            // What is known already stays while it is asked again, as long as that takes no longer than it may.
            Some(State {
                asked: Some(asked), ..
            }) if now.saturating_duration_since(*asked) >= LIMIT => {
                Shown::Unavailable(Lack::NoAnswer)
            }
            Some(State { is: Some(is), .. }) => Shown::Value(is),
            _ => Shown::Reading,
        }
    }

    /// When the first of those that were asked is late.
    pub fn changes_at(&self, now: Instant) -> Option<Instant> {
        let late = self.all.values().filter_map(|s| Some(s.asked? + LIMIT));
        late.filter(|late| *late > now).min()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity {
    Untrusted,
    Low,
    Medium,
    High,
    System,
    Protected,
}

impl Integrity {
    /// By the number of its level: one between two is of the lower.
    fn of(level: u32) -> Integrity {
        match level {
            0..0x1000 => Integrity::Untrusted,
            0x1000..0x2000 => Integrity::Low,
            0x2000..0x3000 => Integrity::Medium,
            0x3000..0x4000 => Integrity::High,
            0x4000..0x5000 => Integrity::System,
            _ => Integrity::Protected,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// As people write it.
    pub path: Shown<Outside>,
    /// By the name of the volume's device: the key of what its file says.
    pub native: Option<Vec<u16>>,
    pub command: Shown<Outside>,
    pub account: Shown<Outside>,
    pub integrity: Shown<Integrity>,
    /// Windows stops when it ends. Without an answer that is not known, and never "no" (SM-REQ-307).
    pub critical: Shown<bool>,
}

impl Details {
    pub fn lacking(lack: Lack) -> Details {
        Details {
            path: Shown::Unavailable(lack),
            native: None,
            command: Shown::Unavailable(lack),
            account: Shown::Unavailable(lack),
            integrity: Shown::Unavailable(lack),
            critical: Shown::Unavailable(lack),
        }
    }

    /// Something in it was refused, and may not be the next time (SM-REQ-327).
    pub fn is_due(&self) -> bool {
        matches!(self.path, Shown::Unavailable(_))
            || matches!(self.command, Shown::Unavailable(_))
            || matches!(self.account, Shown::Unavailable(_))
            || matches!(self.integrity, Shown::Unavailable(_))
            || matches!(self.critical, Shown::Unavailable(_))
    }
}

/// Reads the details. The names of accounts are kept: there are few of them.
#[derive(Default)]
pub struct DetailReader {
    names: HashMap<Account, String>,
    /// The letters of the volumes, and when they were read: many processes are asked about at once.
    volumes: Option<(Instant, Vec<Volume>)>,
}

impl DetailReader {
    pub fn read(&mut self, id: &Identity) -> Details {
        super::read("details", || self.ask(id)).unwrap_or_else(Details::lacking)
    }

    fn ask(&mut self, id: &Identity) -> Result<Details, Lack> {
        let process = match Process::open(id.pid, Rights::Look) {
            Ok(process) => process,
            Err(NotOpen::Gone) => return Err(Lack::Unknown),
            Err(NotOpen::Lack(lack)) => return Err(lack),
        };
        // What is read is of the one that is held: that has to be the one that was meant (SM-REQ-302).
        if Some(process.created()?) != id.created {
            return Err(Lack::Unknown);
        }
        let path = process.path();
        let is_new = |(at, _): &(Instant, _)| at.elapsed() < Duration::from_secs(1);
        if !self.volumes.as_ref().is_some_and(is_new) {
            self.volumes = Some((Instant::now(), plug::volumes().unwrap_or_default()));
        }
        let letter = |device: &str| {
            let of = self.volumes.iter().flat_map(|(_, all)| all);
            of.into_iter()
                .find(|v| v.device == device)
                .map(|v| v.letter)
        };
        let shown = |path: &Vec<u16>| Outside::new(&file::readable(path, letter), LONG);
        let token = process.token();
        let account = token.as_ref().map_err(|l| *l).and_then(|t| t.account());
        let integrity = token.as_ref().map_err(|l| *l).and_then(|t| t.integrity());
        let command = process.command();
        Ok(Details {
            path: path.as_ref().map(shown).map_err(|l| *l).into(),
            native: path.ok(),
            command: command.map(|c| Outside::new(&c, LONG)).into(),
            account: account.and_then(|a| self.name(a)).into(),
            integrity: integrity.map(Integrity::of).into(),
            critical: process.is_critical().into(),
        })
    }

    fn name(&mut self, account: Account) -> Result<Outside, Lack> {
        let name = match self.names.get(&account) {
            Some(name) => name.clone(),
            None => {
                let name = account.name()?;
                self.names.insert(account, name.clone());
                name
            }
        };
        Ok(Outside::of(&name, SHORT))
    }
}

/// What a program's file says of itself, or why it was not opened (SM-REQ-334).
#[derive(Clone, Debug, PartialEq)]
pub enum About {
    Said(Claims),
    Left(Unread),
    Unavailable(Lack),
}

impl About {
    /// Its disk may be awake by now, which is asked once an update like for all else.
    pub fn is_due(&self) -> bool {
        matches!(self, About::Left(Unread::Asleep | Unread::SleepUnknown))
    }
}

/// `power` says whether a file on the volume of that device may be read now.
pub fn about(path: &[u16], power: impl Fn(&str) -> device::Power) -> About {
    let volume = match file::place(path) {
        Place::Network => return About::Left(Unread::Network),
        // Nobody says whether reading from it would have something turn.
        Place::Other => return About::Left(Unread::SleepUnknown),
        Place::Volume(volume) => volume,
    };
    match power(&volume) {
        device::Power::Asleep => return About::Left(Unread::Asleep),
        device::Power::Unknown => return About::Left(Unread::SleepUnknown),
        device::Power::On => {}
    }
    match super::read("files", || Ok(file::open(path))) {
        Ok(Ok(file)) => About::Said(program::claims(&file)),
        Ok(Err(NotRead::Left(why))) => About::Left(why),
        Ok(Err(NotRead::Lack(lack))) | Err(lack) => About::Unavailable(lack),
    }
}

#[cfg(feature = "trial")]
mod trial {
    use super::super::Counters;
    use super::*;

    impl Counters for Details {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }

    impl Counters for Result<file::Program, NotRead> {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }

    impl Counters for HashMap<u32, Outside> {
        fn counters(&mut self) -> Vec<&mut u64> {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_worker_asks_once_and_forgets_what_is_gone() {
        let (go, wait) = channel::<()>();
        let (woken, wake) = channel();
        let count = Cell::new(0);
        let answer = move |of: &u32| {
            let _ = wait.recv();
            count.set(count.get() + 1);
            assert_ne!(*of, 13, "broken");
            of * 10 + count.get()
        };
        let mut worker = Worker::new(answer, || 0, move || woken.send(()).unwrap());
        let next = |worker: &mut Worker<u32, u32>| {
            go.send(()).unwrap();
            wake.recv().unwrap();
            worker.look()
        };
        let start = Instant::now();
        worker.want([1, 1], |_| false, start);
        worker.want([1, 2], |_| false, start);
        assert_eq!(worker.shown(&1, start), Shown::Reading);
        assert_eq!(worker.changes_at(start), Some(start + LIMIT));
        let late = Shown::Unavailable(Lack::NoAnswer);
        assert_eq!(worker.shown(&1, start + LIMIT), late);
        assert_eq!(worker.changes_at(start + LIMIT), None);
        assert!(next(&mut worker));
        assert!(next(&mut worker));
        assert_eq!(worker.shown(&1, start + LIMIT), Shown::Value(&11));
        assert_eq!(worker.shown(&2, start), Shown::Value(&22));
        // Asked again it keeps what it had, unless that takes too long.
        worker.want([1, 2, 13], |old| *old == 11, start);
        assert_eq!(worker.shown(&1, start), Shown::Value(&11));
        assert_eq!(worker.shown(&1, start + LIMIT), late);
        // Of two that come one after the other it may be told once.
        go.send(()).unwrap();
        while worker.shown(&13, start) == Shown::Reading {
            next(&mut worker);
        }
        assert_eq!(worker.shown(&1, start), Shown::Value(&13));
        assert_eq!(worker.shown(&13, start), Shown::Value(&0));
        while wake.try_recv().is_ok() {}
        // One that is gone by the time of its answer.
        worker.again(&2, start);
        worker.want([1], |_| false, start);
        assert!(!next(&mut worker));
        assert_eq!(worker.shown(&2, start), Shown::Reading);
    }

    #[test]
    fn a_file_is_left_alone_where_reading_it_would_do_something() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let asked = Cell::new(0);
        let about = |path: &str, power| {
            about(&units(path), |_| {
                asked.set(asked.get() + 1);
                power
            })
        };
        use device::Power::*;
        let disk = r"\Device\HarddiskVolume999\a.exe";
        assert_eq!(
            about(r"\Device\Mup\server\share\a.exe", On),
            About::Left(Unread::Network)
        );
        assert_eq!(
            about(r"\Device\CdRom0\a.exe", On),
            About::Left(Unread::SleepUnknown)
        );
        assert_eq!(asked.get(), 0);
        assert_eq!(about(disk, Asleep), About::Left(Unread::Asleep));
        assert_eq!(about(disk, Unknown), About::Left(Unread::SleepUnknown));
        assert!(about(disk, Asleep).is_due());
        assert_eq!(about(disk, On), About::Unavailable(Lack::NotProvided));
        assert!(!about(disk, On).is_due());
    }

    #[test]
    fn this_process_is_described() {
        let own = crate::system::own_process();
        let id = Identity {
            pid: own.id,
            created: Some(own.began),
            sequence: super::super::identity::Sequence::Unread,
        };
        let mut reader = DetailReader::default();
        let of = reader.read(&id);
        assert!(!of.is_due(), "{of:?}");
        let path = of.path.value().unwrap().shown();
        assert_eq!(path, std::env::current_exe().unwrap().to_str().unwrap());
        assert_eq!(of.critical, Shown::Value(false));
        let About::Said(claims) = about(&of.native.unwrap(), |_| device::Power::On) else {
            panic!("its file")
        };
        assert_eq!(claims.description, Shown::Value(Outside::default()));
        // The one that had the number before is not described as this one.
        let created = id.created.map(|c| c - 1);
        let old = reader.read(&Identity { created, ..id });
        assert_eq!(old, Details::lacking(Lack::Unknown));
    }
}

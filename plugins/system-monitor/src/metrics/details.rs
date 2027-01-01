//! What there is to know of one process beyond the list, and what its program's file says. Each is asked once for a
//! process, on a thread of its own.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::identity::Identity;
use super::outside::{Outside, LONG, SHORT};
use super::program::{self, Claims};
use super::sys::device;
use super::sys::file::{self, NotRead, Place, Unread};
use super::sys::plug::{self, Volume};
use super::sys::process::{Account, NotOpen, Process, Rights};
use crate::facts::{self, Facts};
use crate::source::{Lack, Shown, LIMIT};

/// Answers questions one after the other, and keeps the answers.
pub struct Worker<K, V> {
    queue: Arc<Queue<K>>,
    answers: Receiver<(K, u64, V)>,
    all: HashMap<K, State<V>>,
    /// How many questions there were. Each has its own number: an answer to an old one is none to the next.
    count: u64,
}

struct State<V> {
    asked: Option<(Instant, u64)>,
    is: Option<V>,
    /// It was too late when it was last looked at.
    was_late: bool,
}

impl<V> State<V> {
    fn is_late(&self, now: Instant) -> bool {
        self.asked
            .is_some_and(|(asked, _)| now.saturating_duration_since(asked) >= LIMIT)
    }
}

/// What is still to be asked. It is never longer than what is wanted, however long one answer takes.
struct Queue<K> {
    waiting: Mutex<Waiting<K>>,
    more: Condvar,
}

struct Waiting<K> {
    all: VecDeque<(K, u64)>,
    is_closed: bool,
}

impl<K> Queue<K> {
    fn with<T>(&self, to: impl FnOnce(&mut Waiting<K>) -> T) -> T {
        to(&mut self.waiting.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The next one, once there is one. None when nobody asks any more.
    fn next(&self) -> Option<(K, u64)> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if waiting.is_closed {
                return None;
            }
            if let Some(next) = waiting.all.pop_front() {
                return Some(next);
            }
            waiting = self
                .more
                .wait(waiting)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl<K, V> Drop for Worker<K, V> {
    fn drop(&mut self) {
        self.queue.with(|waiting| waiting.is_closed = true);
        self.queue.more.notify_one();
    }
}

impl<K: Clone + Eq + Hash + Send + 'static, V: PartialEq + Send + 'static> Worker<K, V> {
    /// `instead` is the answer when `answer` breaks down.
    pub fn new(
        mut answer: impl FnMut(&K) -> V + Send + 'static,
        instead: impl Fn() -> V + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Worker<K, V> {
        let queue = Arc::new(Queue {
            waiting: Mutex::new(Waiting {
                all: VecDeque::new(),
                is_closed: false,
            }),
            more: Condvar::new(),
        });
        let (tell, answers) = channel();
        let asked = queue.clone();
        std::thread::spawn(move || {
            let mut woke: Option<Instant> = None;
            while let Some((of, number)) = asked.next() {
                let is = catch_unwind(AssertUnwindSafe(|| answer(&of)));
                let is = is.unwrap_or_else(|_| instead());
                if tell.send((of, number, is)).is_err() {
                    return;
                }
                // Hundreds are asked about at once: whoever waits does not have to look at each by itself.
                let is_long = |woke: Instant| woke.elapsed() > Duration::from_millis(100);
                if asked.with(|waiting| waiting.all.is_empty()) || woke.is_none_or(is_long) {
                    wake();
                    woke = Some(Instant::now());
                }
            }
        });
        Worker {
            queue,
            answers,
            all: HashMap::new(),
            count: 0,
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
        let mut new = Vec::new();
        for of in all {
            if self.all.contains_key(&of) {
                continue;
            }
            let mut state = before.remove(&of).unwrap_or(State {
                asked: None,
                is: None,
                was_late: false,
            });
            if state.asked.is_none() && state.is.as_ref().is_none_or(&is_due) {
                self.count += 1;
                state.asked = Some((now, self.count));
                new.push((of.clone(), self.count));
            }
            self.all.insert(of, state);
        }
        self.queue.with(|waiting| {
            if !before.is_empty() {
                waiting.all.retain(|(of, _)| self.all.contains_key(of));
            }
            waiting.all.extend(new);
        });
        self.queue.more.notify_one();
    }

    /// Something was asked and is not answered yet.
    pub fn is_waiting(&self) -> bool {
        self.all.values().any(|state| state.asked.is_some())
    }

    /// Whether it was wanted the last time.
    pub fn knows(&self, of: &K) -> bool {
        self.all.contains_key(of)
    }

    /// Asks once more about one whose answer may be another by now.
    pub fn again(&mut self, of: &K, now: Instant) {
        if let Some(state) = self.all.get_mut(of).filter(|s| s.asked.is_none()) {
            self.count += 1;
            state.asked = Some((now, self.count));
            let next = (of.clone(), self.count);
            self.queue.with(|waiting| waiting.all.push_back(next));
            self.queue.more.notify_one();
        }
    }

    /// Takes in what has come, and what is late by now. Whether anything else is to be shown than before: what was refused
    /// mostly is again.
    pub fn look(&mut self, now: Instant) -> bool {
        let mut any = false;
        while let Ok((of, number, is)) = self.answers.try_recv() {
            let state = self.all.get_mut(&of);
            let is_its = |s: &&mut State<V>| s.asked.is_some_and(|(_, own)| own == number);
            if let Some(state) = state.filter(is_its) {
                any |= state.was_late || state.is.as_ref() != Some(&is);
                *state = State {
                    asked: None,
                    is: Some(is),
                    was_late: false,
                };
            }
        }
        for state in self.all.values_mut() {
            let is_late = state.is_late(now);
            any |= is_late != state.was_late;
            state.was_late = is_late;
        }
        any
    }

    pub fn shown(&self, of: &K, now: Instant) -> Shown<&V> {
        match self.all.get(of) {
            // What is known already stays while it is asked again, as long as that takes no longer than it may.
            Some(state) if state.is_late(now) => Shown::Unavailable(Lack::NoAnswer),
            Some(State { is: Some(is), .. }) => Shown::Value(is),
            _ => Shown::Reading,
        }
    }

    /// When the first of those that were asked is late.
    pub fn changes_at(&self, now: Instant) -> Option<Instant> {
        let late = self.all.values().filter_map(|s| Some(s.asked?.0 + LIMIT));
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
    /// Processes of one path have the same (SM-REQ-402).
    pub program: Option<Arc<[u16]>>,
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
            program: None,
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

/// The path as Windows compares two: letter by letter, whatever the language of the computer.
fn caseless(path: &[u16]) -> Arc<[u16]> {
    let mut out = Vec::with_capacity(path.len());
    for c in char::decode_utf16(path.iter().copied()) {
        match c {
            Ok(c) => {
                // Not one letter for two, as `SS` for `ß`: these are two names.
                let mut upper = c.to_uppercase();
                let c = upper.next().filter(|_| upper.next().is_none()).unwrap_or(c);
                out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            }
            Err(e) => out.push(e.unpaired_surrogate()),
        }
    }
    out.into()
}

/// The letters of the volumes, and when they were read: many processes are asked about at once.
#[derive(Default)]
pub struct Letters(Option<(Instant, Vec<Volume>)>);

impl Letters {
    /// A program's path as people write it.
    pub fn path(&mut self, native: &[u16]) -> Outside {
        let is_new = |(at, _): &(Instant, _)| at.elapsed() < Duration::from_secs(1);
        if !self.0.as_ref().is_some_and(is_new) {
            self.0 = Some((Instant::now(), plug::volumes().unwrap_or_default()));
        }
        let letter = |device: &str| {
            let of = self.0.iter().flat_map(|(_, all)| all);
            of.into_iter()
                .find(|v| v.device == device)
                .map(|v| v.letter)
        };
        Outside::new(&file::readable(native, letter), LONG)
    }
}

/// What processes of one path have in common (SM-REQ-402).
pub fn program(path: &Outside) -> Arc<[u16]> {
    caseless(path.kept())
}

/// Reads the details. The names of accounts are kept: there are few of them.
#[derive(Default)]
pub struct DetailReader {
    names: HashMap<Account, String>,
    letters: Letters,
}

impl DetailReader {
    pub fn read(&mut self, id: &Identity) -> Details {
        let own = super::read("details", "", || self.ask(id)).unwrap_or_else(Details::lacking);
        match facts::client::of(id) {
            Some(told) if own.is_due() => self.filled(own, told),
            _ => own,
        }
    }

    /// With what the service was told and this program was not.
    fn filled(&mut self, own: Details, told: Facts) -> Details {
        fn or<T>(own: Shown<T>, told: impl FnOnce() -> Result<T, Lack>) -> Shown<T> {
            match own {
                Shown::Unavailable(Lack::Administrator) => told().into(),
                own => own,
            }
        }
        let mut all = own;
        if let (Shown::Unavailable(Lack::Administrator), Ok(path)) = (&all.path, &told.path) {
            let shown = self.letters.path(path);
            all.program = Some(program(&shown));
            all.native = Some(path.clone());
            all.path = Shown::Value(shown);
        }
        all.path = or(all.path, || Err(told.path.err().unwrap_or(Lack::Unknown)));
        all.account = or(all.account, || told.account.and_then(|a| self.name(a)));
        all.integrity = or(all.integrity, || told.integrity.map(Integrity::of));
        all.critical = or(all.critical, || told.critical);
        all.command = or(all.command, || Err(Lack::Withheld));
        all
    }

    fn ask(&mut self, id: &Identity) -> Result<Details, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::processes::details(id) {
            return Ok(made);
        }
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
        let token = process.token();
        let account = token.as_ref().map_err(|l| *l).and_then(|t| t.account());
        let integrity = token.as_ref().map_err(|l| *l).and_then(|t| t.integrity());
        let command = process.command();
        let path_shown = path.as_ref().map(|p| self.letters.path(p));
        Ok(Details {
            program: path_shown.as_ref().ok().map(program),
            path: path_shown.map_err(|l| *l).into(),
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
    /// Its disk may be awake by now, or what refused it gone (SM-REQ-327). It is asked once an update like for all else.
    pub fn is_due(&self) -> bool {
        match self {
            About::Left(why) => matches!(why, Unread::Asleep | Unread::SleepUnknown),
            About::Unavailable(lack) => *lack != Lack::NotProvided,
            About::Said(_) => false,
        }
    }
}

/// `power` says whether a file on the volume of that device may be read now.
pub fn about(path: &[u16], power: impl Fn(&str) -> device::Power) -> About {
    #[cfg(feature = "trial")]
    if let Some(made) = crate::trial::processes::about(path) {
        return made;
    }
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
    match super::read("files", "", || Ok(file::open(path))) {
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
    use crate::metrics::sys::process::tests::account;

    fn told() -> Facts {
        Facts {
            path: Ok(r"\Device\HarddiskVolumeX\a.exe".encode_utf16().collect()),
            account: Ok(account(5, &[18])),
            integrity: Ok(0x4000),
            critical: Ok(true),
        }
    }

    #[test]
    fn what_was_refused_is_what_the_service_was_told() {
        let mut reader = DetailReader::default();
        let all = reader.filled(Details::lacking(Lack::Administrator), told());
        let path = all.path.value().unwrap();
        assert!(path.shown().ends_with("a.exe"));
        assert!(all.native.is_some() && all.program.is_some());
        assert!(matches!(all.account, Shown::Value(_)));
        assert_eq!(all.integrity, Shown::Value(Integrity::System));
        assert_eq!(all.critical, Shown::Value(true));
        // That is never asked for, and not said to take an administrator.
        assert_eq!(all.command, Shown::Unavailable(Lack::Withheld));
    }

    #[test]
    fn what_is_known_or_lacking_for_another_reason_stays() {
        let mut reader = DetailReader::default();
        let mut own = Details::lacking(Lack::Unreasonable);
        own.critical = Shown::Value(false);
        own.command = Shown::Value(Outside::of("a", LONG));
        assert_eq!(reader.filled(own.clone(), told()), own);
        // Refused to the service, too: then that is why.
        let refused = Facts {
            path: Err(Lack::Denied),
            integrity: Err(Lack::Denied),
            ..told()
        };
        let all = reader.filled(Details::lacking(Lack::Administrator), refused);
        assert_eq!(all.path, Shown::Unavailable(Lack::Denied));
        assert_eq!(all.integrity, Shown::Unavailable(Lack::Denied));
        assert!(all.native.is_none());
    }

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
        let start = Instant::now();
        let next = |worker: &mut Worker<u32, u32>| {
            go.send(()).unwrap();
            wake.recv().unwrap();
            worker.look(start)
        };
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
        while !worker.queue.with(|w| w.all.is_empty()) {
            std::thread::yield_now();
        }
        worker.want([1], |_| false, start);
        assert!(!next(&mut worker));
        assert_eq!(worker.shown(&2, start), Shown::Reading);
    }

    #[test]
    fn one_that_hangs_piles_up_nothing_and_its_late_answer_is_not_the_next_ones() {
        let (go, wait) = channel::<()>();
        let (woken, wake) = channel();
        let count = Cell::new(0);
        let answer = move |_: &u32| {
            let _ = wait.recv();
            count.set(count.get() + 1);
            count.get()
        };
        let mut worker = Worker::new(
            answer,
            || 0,
            move || {
                let _ = woken.send(());
            },
        );
        let start = Instant::now();
        worker.want([0], |_| false, start);
        // It is being asked and does not answer, while others come and go.
        while !worker.queue.with(|w| w.all.is_empty()) {
            std::thread::yield_now();
        }
        for n in 1..1000 {
            worker.want([n], |_| false, start);
        }
        assert_eq!(worker.queue.with(|w| w.all.len()), 1);
        // The first is there again, and what comes now was asked of the one before.
        worker.want([0], |_| false, start + LIMIT / 2);
        go.send(()).unwrap();
        wake.recv().unwrap();
        assert!(!worker.look(start));
        assert_eq!(worker.shown(&0, start), Shown::Reading);
        let late = start + LIMIT / 2 + LIMIT;
        assert_eq!(worker.changes_at(start), Some(late));
        // Being late is something new, and so is an answer after that although it says the same.
        assert!(worker.look(late));
        assert!(!worker.look(late));
        go.send(()).unwrap();
        wake.recv().unwrap();
        assert!(worker.look(late));
        assert_eq!(worker.shown(&0, late), Shown::Value(&2));
    }

    #[test]
    fn a_path_is_the_same_in_capitals_and_no_other_is() {
        let of = |text: &str| caseless(&text.encode_utf16().collect::<Vec<_>>());
        assert_eq!(of(r"C:\A\é中.exe"), of(r"c:\a\É中.EXE"));
        assert_ne!(of("straße.exe"), of("STRASSE.exe"));
        assert_ne!(of("a\u{200b}.exe"), of("a.exe"));
        assert_eq!(caseless(&[0xd800, 0x61])[..], [0xd800, 0x41]);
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

//! The list of processes: which are there, which of them are the same as before, and what each has used in between.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::identity::{Identity, Sequence};
use super::outside::{Outside, LONG};
use super::rate::{per_second, share, Span, Taken};
use super::sys::list::{self, Raw, Sequences};
use super::sys::title;
use crate::source::{Lack, Shown};

#[derive(Clone, Debug)]
pub struct Process {
    pub id: Identity,
    pub name: Arc<Outside>,
    /// The number of the one that started it: only [`parent`] says whether it is still that one.
    pub parent: u32,
    pub threads: u32,
    /// The private working set, in bytes.
    pub private: u64,
    /// Of all processors together, from 0 to 1.
    pub processor: Shown<f64>,
    /// Bytes a second, read, written and sent anywhere.
    pub moved: Shown<f64>,
    pub title: Shown<Outside>,
}

#[derive(Clone, Debug)]
pub struct List {
    pub all: Arc<Vec<Process>>,
    /// Windows gives its processes sequence numbers; without them nothing may be done to a tree of processes.
    pub has_sequences: bool,
}

/// The one that started `of`, if it is certain that it is still there (SM-REQ-306).
pub fn parent<'a>(of: &Process, all: &'a [Process]) -> Option<&'a Process> {
    let parent = all.iter().find(|p| p.id.pid == of.parent)?;
    of.id.has_parent(&parent.id).then_some(parent)
}

/// What a list says of a process that was in an earlier one.
#[derive(Clone, Copy, Debug)]
pub enum Found<'a> {
    There(&'a Process),
    /// It has ended, whoever has its number now.
    Gone,
    /// One has its number, and too little is known of it to say whether it is the same.
    Unsure,
}

pub fn find<'a>(id: &Identity, all: &'a [Process]) -> Found<'a> {
    match all.iter().find(|p| p.id.pid == id.pid) {
        Some(process) if process.id.is(id) => Found::There(process),
        Some(process) if !process.id.is_other(id) => Found::Unsure,
        _ => Found::Gone,
    }
}

/// Puts the numbers to the processes. They come from another list, so it was asked for before and after: one that is in
/// both with one number has been there all the while, and is the one in the list between. One that began or ended
/// meanwhile is left out, as if it had done so just after or just before.
///
/// Those that are in neither were there for less than that, or Windows does not tell of them: they are given back.
fn join(before: &Sequences, list: Vec<Raw>, after: &Sequences) -> (Vec<(Raw, Sequence)>, Vec<Raw>) {
    let (before, after) = match (before, after) {
        (Sequences::Of(before), Sequences::Of(after)) => (before, after),
        (Sequences::Unsupported, _) | (_, Sequences::Unsupported) => {
            let all = list.into_iter().map(|p| (p, Sequence::Unsupported));
            return (all.collect(), Vec::new());
        }
        _ => {
            let all = list.into_iter().map(|p| (p, Sequence::Unread));
            return (all.collect(), Vec::new());
        }
    };
    let (mut all, mut open) = (Vec::with_capacity(list.len()), Vec::new());
    for process in list {
        match (before.get(&process.pid), after.get(&process.pid)) {
            (Some(a), Some(b)) if a == b => all.push((process, Sequence::Known(*a))),
            (None, None) => open.push(process),
            _ => {}
        }
    }
    (all, open)
}

pub fn identity(of: &Raw, sequence: Sequence) -> Identity {
    Identity {
        pid: of.pid,
        created: (of.created != 0).then_some(of.created),
        sequence,
    }
}

/// All that run at one moment, each with its sequence number, and whether Windows has such numbers.
type Whole = (Vec<(Raw, Sequence)>, Taken, bool);

fn all() -> Result<Whole, Lack> {
    let before = list::sequences()?;
    let (raw, taken) = list::processes()?;
    let after = list::sequences()?;
    let (mut all, open) = join(&before, raw, &after);
    if !open.is_empty() {
        // Whoever is still there, and still without a number, is one Windows does not tell of.
        let (now, numbers) = (list::processes()?.0, list::sequences()?);
        let there: HashSet<_> = now.iter().map(|p| (p.pid, p.created)).collect();
        let Sequences::Of(numbers) = numbers else {
            return Err(Lack::Unreasonable);
        };
        let is_unread =
            |p: &Raw| there.contains(&(p.pid, p.created)) && !numbers.contains_key(&p.pid);
        all.extend(
            open.into_iter()
                .filter(is_unread)
                .map(|p| (p, Sequence::Unread)),
        );
    }
    Ok((all, taken, before != Sequences::Unsupported))
}

/// All that run now, for whoever does more with them than show them.
pub fn now() -> Result<Vec<(Raw, Sequence)>, Lack> {
    super::read("processes", "", all).map(|(all, ..)| all)
}

struct Seen {
    id: Identity,
    time: u64,
    moved: u64,
    name: Arc<Outside>,
}

/// What was there at the last reading.
#[derive(Default)]
struct Table {
    seen: HashMap<u32, Seen>,
    taken: Option<Taken>,
}

type Titles = Result<HashMap<u32, Outside>, Lack>;

impl Table {
    fn take(
        &mut self,
        list: Vec<(Raw, Sequence)>,
        taken: Taken,
        gap: Duration,
        processors: u32,
        own_session: Option<u32>,
        titles: &Titles,
    ) -> Vec<Process> {
        let span = self.taken.and_then(|before| taken.since(&before, gap));
        self.taken = Some(taken);
        // All processors at work are the whole.
        let many = f64::from(processors);
        let of_all = span.map(|s| Span {
            least: s.least * many,
            likely: s.likely * many,
            most: s.most * many,
        });
        let mut before = std::mem::take(&mut self.seen);
        let mut all = Vec::with_capacity(list.len());
        for (raw, sequence) in list {
            let id = identity(&raw, sequence);
            let old = before.remove(&raw.pid).filter(|old| old.id.is(&id));
            let (processor, moved) = match (&old, span, of_all) {
                _ if !id.is_known() => {
                    let lack = Shown::Unavailable(Lack::Unknown);
                    (lack, lack)
                }
                (Some(old), Some(span), Some(of_all)) => (
                    share(old.time, raw.time, of_all),
                    per_second(old.moved, raw.moved, span),
                ),
                _ => (Shown::Reading, Shown::Reading),
            };
            let name = match old {
                Some(old) if old.name.kept() == raw.name => old.name,
                _ => Arc::new(Outside::new(&raw.name, LONG)),
            };
            // Windows shows a program only the windows of its own session.
            let title = match (titles, own_session) {
                (_, Some(own)) if own != raw.session => Shown::Unavailable(Lack::NotProvided),
                (Ok(titles), _) => Shown::Value(titles.get(&raw.pid).cloned().unwrap_or_default()),
                (Err(lack), _) => Shown::Unavailable(*lack),
            };
            self.seen.insert(
                raw.pid,
                Seen {
                    id,
                    time: raw.time,
                    moved: raw.moved,
                    name: name.clone(),
                },
            );
            all.push(Process {
                id,
                name,
                parent: raw.parent,
                threads: raw.threads,
                private: raw.private,
                processor,
                moved,
                title,
            });
        }
        all
    }

    /// Nothing that comes next is to go on from what was before.
    fn forget(&mut self) {
        self.taken = None;
    }
}

/// The titles of windows, on a thread of its own: if they are late the rest is not (SM-REQ-341).
struct TitleReader {
    asks: Sender<()>,
    answers: Receiver<Titles>,
    is_asked: bool,
}

impl TitleReader {
    const LIMIT: Duration = Duration::from_millis(500);

    fn new(read: impl Fn() -> Titles + Send + 'static) -> TitleReader {
        let (asks, asked) = channel();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            for () in asked {
                if tell.send(read()).is_err() {
                    return;
                }
            }
        });
        TitleReader {
            asks,
            answers,
            is_asked: false,
        }
    }

    fn read(&mut self) -> Titles {
        // Both waits together are no longer than one.
        let until = Instant::now() + Self::LIMIT;
        let left = || until.saturating_duration_since(Instant::now());
        if self.is_asked {
            // Late as it is, it is of another list. The next may be asked for.
            if self.answers.recv_timeout(left()).is_err() {
                return Err(Lack::NoAnswer);
            }
        }
        self.is_asked = self.asks.send(()).is_ok();
        match self.answers.recv_timeout(left()) {
            Ok(titles) => {
                self.is_asked = false;
                titles
            }
            Err(_) => Err(Lack::NoAnswer),
        }
    }
}

/// Who was there before the titles were read.
enum Before {
    Numbers(HashMap<u32, u64>),
    /// When each began, where Windows does not say its numbers.
    Times(HashMap<u32, u64>),
}

impl Before {
    fn read() -> Result<Before, Lack> {
        Ok(match list::sequences()? {
            Sequences::Of(numbers) => Before::Numbers(numbers),
            Sequences::Unsupported | Sequences::Refused => {
                let all = list::processes()?.0.into_iter();
                Before::Times(all.map(|p| (p.pid, p.created)).collect())
            }
        })
    }

    /// What is to be shown in the place of a title that may be of the one that had the number before. None when it is
    /// its own.
    fn instead(&self, id: &Identity) -> Option<Shown<Outside>> {
        let (all, own) = match (self, id.sequence) {
            (Before::Numbers(all), Sequence::Known(own)) => (all, Some(own)),
            // This one alone does not say it, and nothing else was looked at.
            (Before::Numbers(_), _) => return Some(Shown::Unavailable(Lack::Unknown)),
            (Before::Times(all), _) => (all, id.created),
        };
        match own {
            None => Some(Shown::Unavailable(Lack::Unknown)),
            Some(own) => (all.get(&id.pid) != Some(&own)).then_some(Shown::Reading),
        }
    }
}

pub struct Reader {
    table: Table,
    /// None when nobody is shown a title.
    titles: Option<TitleReader>,
    own_session: Option<u32>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader {
            table: Table::default(),
            titles: Some(TitleReader::new(|| {
                super::read("titles", "", title::titles)
            })),
            own_session: None,
        }
    }
}

impl Reader {
    pub fn without_titles() -> Reader {
        Reader {
            table: Table::default(),
            titles: None,
            own_session: None,
        }
    }

    pub fn read(&mut self, gap: Duration) -> Result<List, Lack> {
        let mut titles = Err(Lack::Unknown);
        let mut before = Before::Times(HashMap::new());
        let read = super::read("processes", "", || {
            if let Some(reader) = &mut self.titles {
                before = Before::read()?;
                titles = reader.read();
            }
            all()
        });
        let (list, taken, has_sequences) = read.inspect_err(|_| self.table.forget())?;
        let own = std::process::id();
        let session = list
            .iter()
            .find(|(p, _)| p.pid == own)
            .map(|(p, _)| p.session);
        self.own_session = session.or(self.own_session);
        let count = list::processor_count();
        let mut all = self
            .table
            .take(list, taken, gap, count, self.own_session, &titles);
        // One that was not there before the titles were read could have been given another's.
        for process in &mut all {
            if matches!(process.title, Shown::Value(_)) {
                if let Some(instead) = before.instead(&process.id) {
                    process.title = instead;
                }
            }
        }
        Ok(List {
            all: Arc::new(all),
            has_sequences,
        })
    }
}

#[cfg(feature = "trial")]
impl super::Counters for Whole {
    fn counters(&mut self) -> Vec<&mut u64> {
        self.0
            .iter_mut()
            .flat_map(|(p, _)| [&mut p.time, &mut p.moved])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::rate::tests::{Clock, GAP};
    use super::*;

    fn raw(pid: u32, created: u64, time: u64, moved: u64) -> Raw {
        Raw {
            pid,
            created,
            time,
            moved,
            name: "a.exe".encode_utf16().collect(),
            ..Default::default()
        }
    }

    fn take(table: &mut Table, at: Taken, list: Vec<(Raw, Sequence)>) -> Vec<Process> {
        table.take(list, at, GAP, 2, None, &Ok(HashMap::new()))
    }

    const ODD: Shown<f64> = Shown::Unavailable(Lack::Unreasonable);
    use Sequence::*;

    #[test]
    fn rates_are_of_one_process_and_the_time_that_passed() {
        let (clock, mut table) = (Clock::start(), Table::default());
        let first = take(&mut table, clock.at(0), vec![(raw(4, 1, 0, 0), Known(1))]);
        assert_eq!(
            (first[0].processor, first[0].moved),
            (Shown::Reading, Shown::Reading)
        );
        // Two seconds later, half of the time of both processors.
        let used = raw(4, 1, 20_000_000, 3000);
        let then = take(&mut table, clock.at(2000), vec![(used, Known(1))]);
        assert_eq!(then[0].processor, Shown::Value(0.5));
        assert_eq!(then[0].moved, Shown::Value(1500.));
        assert!(Arc::ptr_eq(&first[0].name, &then[0].name));
        // Nothing done is a real 0.
        let same = raw(4, 1, 20_000_000, 3000);
        let then = take(&mut table, clock.at(3000), vec![(same, Known(1))]);
        assert_eq!(
            (then[0].processor, then[0].moved),
            (Shown::Value(0.), Shown::Value(0.))
        );
    }

    #[test]
    fn another_process_with_the_number_begins_anew() {
        let (clock, mut table) = (Clock::start(), Table::default());
        take(&mut table, clock.at(0), vec![(raw(4, 1, 0, 0), Known(1))]);
        for (n, (created, sequence)) in [(1, Known(2)), (9, Known(3)), (9, Unread)]
            .iter()
            .enumerate()
        {
            let other = raw(4, *created, 50, 50);
            let at = clock.at(1000 * (n as u64 + 1));
            let then = take(&mut table, at, vec![(other, *sequence)]);
            assert_eq!(
                (then[0].processor, then[0].moved),
                (Shown::Reading, Shown::Reading)
            );
        }
        // Unread twice is the same for what is only shown.
        let then = take(
            &mut table,
            clock.at(4000),
            vec![(raw(4, 9, 50, 50), Unread)],
        );
        assert_eq!(then[0].processor, Shown::Value(0.));
    }

    #[test]
    fn one_without_a_time_is_listed_and_has_no_rates() {
        let (clock, mut table) = (Clock::start(), Table::default());
        for n in 0..3 {
            let then = take(
                &mut table,
                clock.at(n * 1000),
                vec![(raw(4, 0, n, n), Known(1))],
            );
            assert_eq!(then[0].processor, Shown::Unavailable(Lack::Unknown));
            assert!(!then[0].id.is_known());
        }
    }

    #[test]
    fn what_goes_back_is_missing_once() {
        let (clock, mut table) = (Clock::start(), Table::default());
        let mut at = 0;
        let mut then = |time, moved| {
            at += 1000;
            let all = take(
                &mut table,
                clock.at(at),
                vec![(raw(4, 1, time, moved), Known(1))],
            );
            (all[0].processor, all[0].moved)
        };
        then(1000, 1000);
        assert_eq!(then(0, 500), (ODD, ODD));
        assert_eq!(then(0, 600), (Shown::Value(0.), Shown::Value(100.)));
        // 5 % over all that there is.
        assert_eq!(then(21_000_000, 600).0, ODD);
        assert_eq!(then(41_100_000, 600).0, Shown::Value(1.));
    }

    #[test]
    fn too_long_a_break_starts_over() {
        let (clock, mut table) = (Clock::start(), Table::default());
        let of = |n| vec![(raw(4, 1, n, n), Known(1))];
        take(&mut table, clock.at(0), of(0));
        let then = take(&mut table, clock.at(7000), of(9_000_000));
        assert_eq!(then[0].moved, Shown::Reading);
        let then = take(&mut table, clock.at(8000), of(9_000_100));
        assert_eq!(then[0].moved, Shown::Value(100.));
        table.forget();
        let then = take(&mut table, clock.at(9000), of(9_000_200));
        assert_eq!(then[0].moved, Shown::Reading);
    }

    #[test]
    fn a_number_is_put_only_to_the_process_it_is_of() {
        let of = |all: &[(u32, u64)]| Sequences::Of(all.iter().copied().collect());
        let list = || (1..=5).map(|pid| raw(pid, 1, 0, 0)).collect::<Vec<_>>();
        // 1 stays, 2 is another by then, 3 ends, 4 begins, 5 is in neither.
        let (all, open) = join(
            &of(&[(1, 10), (2, 20), (3, 30)]),
            list(),
            &of(&[(1, 10), (2, 21), (4, 40)]),
        );
        let all: Vec<_> = all.iter().map(|(p, s)| (p.pid, *s)).collect();
        assert_eq!(all, [(1, Known(10))]);
        assert_eq!(open.iter().map(|p| p.pid).collect::<Vec<_>>(), [5]);
        let (all, _) = join(&Sequences::Unsupported, list(), &Sequences::Unsupported);
        assert!(all.len() == 5 && all.iter().all(|(_, s)| *s == Unsupported));
        let (all, _) = join(&Sequences::Refused, list(), &of(&[]));
        assert!(all.len() == 5 && all.iter().all(|(_, s)| *s == Unread));
    }

    #[test]
    fn titles_that_are_late_hold_nothing_up() {
        let (go, wait) = channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        let mut reader = TitleReader::new(move || {
            let _ = wait.lock().unwrap().recv();
            Ok(HashMap::from([(1, Outside::default())]))
        });
        for _ in 0..2 {
            let began = std::time::Instant::now();
            assert_eq!(reader.read(), Err(Lack::NoAnswer));
            assert!(began.elapsed() < Duration::from_millis(700));
        }
        drop(go);
        assert!(reader.read().is_ok());
    }

    #[test]
    fn an_old_answer_and_a_new_one_are_waited_for_no_longer_than_one() {
        let (go, wait) = channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        let mut reader = TitleReader::new(move || {
            let _ = wait.lock().unwrap().recv();
            Ok(HashMap::new())
        });
        assert_eq!(reader.read(), Err(Lack::NoAnswer));
        // The old one comes while it is waited for, and the new one not at all.
        let began = Instant::now();
        let old = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            go.send(()).unwrap();
            go
        });
        assert_eq!(reader.read(), Err(Lack::NoAnswer));
        assert!(began.elapsed() < Duration::from_millis(850));
        drop(old.join().unwrap());
    }

    #[test]
    fn a_title_is_only_of_one_that_was_there_before() {
        let id = |created, sequence| Identity {
            pid: 7,
            created,
            sequence,
        };
        let new = Some(Shown::Reading);
        let unsure = Some(Shown::Unavailable(Lack::Unknown));
        let numbers = Before::Numbers(HashMap::from([(7, 5)]));
        assert_eq!(numbers.instead(&id(Some(1), Known(5))), None);
        assert_eq!(numbers.instead(&id(Some(1), Known(6))), new);
        assert_eq!(numbers.instead(&id(Some(1), Unread)), unsure);
        // Without numbers it goes by the time each began.
        let times = Before::Times(HashMap::from([(7, 1)]));
        for sequence in [Unsupported, Unread] {
            assert_eq!(times.instead(&id(Some(1), sequence)), None);
            assert_eq!(times.instead(&id(Some(2), sequence)), new);
            assert_eq!(times.instead(&id(None, sequence)), unsure);
        }
        assert_eq!(
            Before::Times(HashMap::new()).instead(&id(Some(1), Unread)),
            new
        );
    }

    #[test]
    fn this_computer_is_listed_whole() {
        let mut reader = Reader::default();
        let first = reader.read(GAP).unwrap();
        let own = first
            .all
            .iter()
            .find(|p| p.id.pid == std::process::id())
            .unwrap();
        assert!(own.id.is_known());
        assert_eq!(own.processor, Shown::Reading);
        // A test has no window of its own.
        assert_eq!(own.title, Shown::Value(Outside::default()));
        // Windows may have numbers and not say them, and then no parent is certain.
        let is_unread = own.id.sequence == Unread;
        assert_eq!(parent(own, &first.all).is_some(), !is_unread);
        std::thread::sleep(Duration::from_millis(50));
        let then = reader.read(GAP).unwrap();
        let now = then.all.iter().find(|p| p.id.is(&own.id)).unwrap();
        assert!(now.processor.value().is_some());
        assert_eq!(then.has_sequences, own.id.sequence != Unsupported);
        assert_eq!(own.id.may_decide(), matches!(own.id.sequence, Known(_)));
    }
}

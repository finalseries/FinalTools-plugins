//! The page of processes without its window (04): what is in it at one moment, and in [`table`] which rows that makes.

pub mod copy;
pub mod field;
pub mod names;
pub mod search;
pub mod table;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::metrics::cards::{Had, Load, Used};
use crate::metrics::details::{About, Details, Integrity};
use crate::metrics::hub::{had_of, used_of, Hub, Row};
use crate::metrics::identity::Identity;
use crate::metrics::outside::Outside;
use crate::metrics::processes::Process;
use crate::metrics::rate::{sum, Sum};
use crate::metrics::sys::card::{Engine, Kind};
use crate::metrics::sys::plug;
use crate::source::{Lack, Read, Shown};

/// One process, and all that is known of it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub of: Process,
    /// The one that started it, if it is certain that it is still there.
    pub parent: Option<(Identity, Arc<Outside>)>,
    pub private: Shown<u64>,
    pub threads: Shown<u32>,
    pub cards: Shown<Used>,
    /// What it has of each of them.
    pub had: Vec<Had>,
    /// The memory it has on the cards, in bytes: of the separate ones only their own, where there are any. A card that is
    /// a part of the processor has none to speak of, and there it is what that card uses in all.
    pub held: Sum,
    /// What the cards have of the computer's own memory for it.
    pub borrowed: Sum,
    /// Bytes a second, sent and received, as far as Windows counts them.
    pub traffic: Shown<f64>,
    pub details: Shown<Arc<Details>>,
    pub about: Shown<Arc<About>>,
}

impl Entry {
    pub fn id(&self) -> &Identity {
        &self.of.id
    }

    /// Processes of one program have the same, and only these: whose path is not known is alone (SM-REQ-402).
    pub fn program(&self) -> Option<&Arc<[u16]>> {
        let program = self.details.as_ref().value()?.program.as_ref()?;
        (!program.is_empty()).then_some(program)
    }

    pub fn text(&self, of: fn(&Details) -> &Shown<Outside>) -> Shown<&Outside> {
        self.details.as_ref().and_then(|d| of(d).as_ref())
    }

    pub fn integrity(&self) -> Shown<Integrity> {
        self.details.as_ref().and_then(|d| d.integrity)
    }

    /// What people know it by, and its file where that is something else. The first is only what the file says of itself,
    /// so the second is never left out.
    pub fn title(&self) -> (&Outside, Option<&Outside>) {
        let file: &Outside = &self.of.name;
        let said = match &self.about {
            Shown::Value(about) => match &**about {
                About::Said(claims) => claims.description.as_ref().value(),
                _ => None,
            },
            _ => None,
        };
        let is_a_name = |said: &&Outside| {
            // What cannot be seen is no name, and would be shown by its number.
            let is_blank = String::from_utf16_lossy(said.kept()).trim().is_empty();
            !is_blank && said.shown().to_lowercase() != file.shown().to_lowercase()
        };
        match said.filter(is_a_name) {
            Some(said) => (said, Some(file)),
            None => (file, None),
        }
    }

    /// What it has of the `n`th card.
    pub fn of_card(&self, n: u8) -> Shown<f64> {
        let none = Shown::Unavailable(Lack::NotProvided);
        let had = self.had.get(usize::from(n));
        had.map_or(none, |had| had.usage.map(|(share, _)| share))
    }

    /// The card it uses the most of, and what for. None if it uses none.
    pub fn engine(&self) -> Shown<Option<(usize, Engine)>> {
        let most = self.cards.and_then(|used| used.most);
        most.and_then(|(share, card)| match self.had.get(card) {
            Some(had) if share > 0. => had.usage.map(|(_, engine)| Some((card, engine))),
            _ => Shown::Value(None),
        })
    }

    /// Adds up what it has of each of `cards`.
    fn add_up(&mut self, cards: &[Card]) {
        let has_separate = cards.iter().any(|c| c.is_separate == Some(true));
        // One that says nothing now may be a separate one: it is not left out in silence.
        let of = cards.iter().zip(&self.had);
        let of = of.filter(|(card, _)| !has_separate || card.is_separate != Some(false));
        self.held = sum(of.map(|(_, had)| {
            let own = had.dedicated.map(|n| n as f64);
            match has_separate {
                true => own,
                false => own.and_then(|own| had.shared.map(|n| own + n as f64)),
            }
        }));
        self.borrowed = sum(self.had.iter().map(|had| had.shared.map(|n| n as f64)));
    }

    /// An administrator would see more of it.
    fn is_refused(&self) -> bool {
        let Shown::Value(details) = &self.details else {
            return matches!(self.details, Shown::Unavailable(Lack::Administrator));
        };
        let is = |of: &Shown<Outside>| matches!(of, Shown::Unavailable(Lack::Administrator));
        is(&details.path)
            || is(&details.command)
            || is(&details.account)
            || matches!(details.integrity, Shown::Unavailable(Lack::Administrator))
            || matches!(details.critical, Shown::Unavailable(Lack::Administrator))
    }

    /// The same with none of what changes from one moment to the next. That is still to come, or else `lack` is why there is
    /// nothing.
    pub fn without_now(&self, lack: Option<Lack>) -> Entry {
        fn none<T>(lack: Option<Lack>) -> Shown<T> {
            lack.map_or(Shown::Reading, Shown::Unavailable)
        }
        let lacking = |lack| Sum {
            sum: none(lack),
            missing: 0,
        };
        let mut entry = self.clone();
        entry.private = none(lack);
        entry.cards = none(lack);
        entry.traffic = none(lack);
        entry.had.fill(lack.map_or(Had::READING, Had::lacking));
        entry.held = lacking(lack);
        entry.borrowed = lacking(lack);
        entry.of.processor = none(lack);
        entry.of.moved = none(lack);
        entry.of.title = none(lack);
        entry.threads = none(lack);
        entry
    }
}

/// What the page has to know of a graphics card.
#[derive(Clone, Debug)]
pub struct Card {
    pub name: Outside,
    /// None as long as it is not known.
    pub is_separate: Option<bool>,
}

/// Where Windows does not say it, one with much memory of its own is no part of the processor.
pub fn is_separate(load: &Load) -> bool {
    match load.about.kind {
        Kind::Separate => true,
        Kind::BuiltIn => false,
        Kind::Unsaid => load.about.dedicated.is_some_and(|n| n >= 1 << 30),
    }
}

/// What the page shows until the next one comes.
#[derive(Debug)]
pub struct Snapshot {
    pub all: Vec<Arc<Entry>>,
    by: HashMap<u32, usize>,
    /// The names of the graphics cards, in the order of [`Used::most`].
    pub cards: Vec<Card>,
    /// How many of them say nothing now.
    pub cards_missing: usize,
    /// Of how many processes an administrator would see more.
    pub refused: usize,
    pub at: Instant,
    /// The same, for whoever puts one after the other.
    pub read: Read,
    /// The same by the clock, in milliseconds since 1970: only to be shown.
    pub clock: i64,
}

/// What became of a process.
#[derive(Clone, Copy, Debug)]
pub enum Found<'a> {
    There(&'a Arc<Entry>),
    Gone,
    /// One has its number, and it cannot be told whether it is the same.
    Unsure(&'a Arc<Entry>),
}

impl Snapshot {
    pub fn read(hub: &Hub, now: Instant) -> Shown<Snapshot> {
        hub.processes.shown(now).map(|list| {
            let cards = hub.cards(now);
            let hidden = private_hidden();
            let known = cards.as_ref().value().map_or(Vec::new(), |cards| {
                let known = |c: &Row<'_, plug::Card, Load>| Card {
                    name: c.of.name.clone(),
                    is_separate: c.shown.value().map(is_separate),
                };
                cards.iter().map(known).collect()
            });
            let entry = |of: &Process| {
                let had = cards.as_ref().map(|cards| had_of(cards, &of.id));
                let lacking = |lack| Sum {
                    sum: lack,
                    missing: 0,
                };
                let none = had.as_ref().and_then(|_| Shown::Reading);
                let mut entry = Entry {
                    of: of.clone(),
                    parent: None,
                    private: match hidden == Some(of.id.pid) {
                        true => Shown::Unavailable(Lack::Unreasonable),
                        false => Shown::Value(of.private),
                    },
                    threads: Shown::Value(of.threads),
                    cards: had.as_ref().map(|had| used_of(had)),
                    held: lacking(none),
                    borrowed: lacking(none),
                    had: had.value().unwrap_or_default(),
                    traffic: hub.traffic_of(&of.id, now),
                    details: hub.details(&of.id, now).map(Arc::clone),
                    about: hub.file(&of.id, now).map(Arc::clone),
                };
                if matches!(cards, Shown::Value(_)) {
                    entry.add_up(&known);
                }
                if !of.id.is_known() {
                    entry.held = lacking(Shown::Unavailable(Lack::Unknown));
                    entry.borrowed = entry.held;
                    entry.cards = Shown::Unavailable(Lack::Unknown);
                    entry.had.fill(Had::lacking(Lack::Unknown));
                    entry.traffic = Shown::Unavailable(Lack::Unknown);
                }
                entry
            };
            let all = list.all.iter().map(entry).collect();
            let at = hub.processes.read_at();
            let ago = now.saturating_duration_since(at).as_millis() as i64;
            let missing = cards.value().map_or(0, |cards| {
                let is_missing = |s: &Shown<_>| matches!(s, Shown::Unavailable(_));
                cards.iter().filter(|c| is_missing(&c.shown)).count()
            });
            let mut snapshot = Snapshot::new(all, known, missing, at, crate::time::now() - ago);
            if let Some(last) = hub.processes.last() {
                snapshot.read = Read { at, ..last };
            }
            snapshot
        })
    }

    pub fn new(
        mut all: Vec<Entry>,
        cards: Vec<Card>,
        cards_missing: usize,
        at: Instant,
        clock: i64,
    ) -> Snapshot {
        let by: HashMap<u32, usize> = all
            .iter()
            .enumerate()
            .map(|(n, e)| (e.id().pid, n))
            .collect();
        let parents = parents(&all, &by);
        for (n, parent) in parents.iter().enumerate() {
            all[n].parent = parent.map(|p| (all[p].of.id, all[p].of.name.clone()));
        }
        Snapshot {
            refused: all.iter().filter(|e| e.is_refused()).count(),
            all: all.into_iter().map(Arc::new).collect(),
            by,
            cards,
            cards_missing,
            at,
            read: Read {
                at,
                slept: 0,
                gap: Duration::from_secs(15),
            },
            clock,
        }
    }

    pub fn find(&self, id: &Identity) -> Found<'_> {
        match self.at(id.pid) {
            Some(entry) if entry.id().is(id) => Found::There(entry),
            Some(entry) if !entry.id().is_other(id) => Found::Unsure(entry),
            _ => Found::Gone,
        }
    }

    pub fn at(&self, pid: u32) -> Option<&Arc<Entry>> {
        self.by.get(&pid).map(|n| &self.all[*n])
    }

    pub fn place_of(&self, id: &Identity) -> Option<usize> {
        let place = *self.by.get(&id.pid)?;
        (self.all[place].id() == id).then_some(place)
    }
}

/// For tests: the process whose memory is not known.
fn private_hidden() -> Option<u32> {
    #[cfg(feature = "trial")]
    return crate::trial::number("private-hidden");
    #[cfg(not(feature = "trial"))]
    None
}

/// Who started whom, as far as it is certain. Where that goes round in a circle none of those in it has a parent
/// (SM-EDGE-406).
fn parents(all: &[Entry], by: &HashMap<u32, usize>) -> Vec<Option<usize>> {
    #[cfg(feature = "trial")]
    let given = crate::trial::parents();
    let parent = |e: &Entry| {
        #[cfg(feature = "trial")]
        if let Some(of) = given.get(&e.id().pid) {
            return by.get(of).copied();
        }
        let parent = *by.get(&e.of.parent)?;
        e.id().has_parent(all[parent].id()).then_some(parent)
    };
    let mut parents: Vec<Option<usize>> = all.iter().map(parent).collect();
    break_circles(&mut parents);
    parents
}

fn break_circles(parents: &mut [Option<usize>]) {
    // By which walk each was passed first.
    let mut passed = vec![usize::MAX; parents.len()];
    for start in 0..parents.len() {
        let mut at = Some(start);
        while let Some(n) = at.filter(|n| passed[*n] == usize::MAX) {
            passed[n] = start;
            at = parents[n];
        }
        // Back where this same walk has been: that is a circle.
        let mut round = at.filter(|n| passed[*n] == start);
        while let Some(n) = round {
            round = parents[n].take();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::metrics::identity::Sequence;
    use crate::metrics::program::Claims;

    pub fn id(pid: u32) -> Identity {
        Identity {
            pid,
            created: Some(1000 + u64::from(pid)),
            sequence: Sequence::Known(u64::from(pid)),
        }
    }

    pub fn outside(text: &str) -> Outside {
        Outside::of(text, 40_000)
    }

    /// A process of `name` in `C:\Apps`, started by `parent`.
    pub fn entry(pid: u32, name: &str, parent: u32) -> Entry {
        let path = format!(r"C:\Apps\{name}");
        let program: Vec<u16> = path.to_uppercase().encode_utf16().collect();
        Entry {
            of: Process {
                id: id(pid),
                name: Arc::new(outside(name)),
                parent,
                threads: 3,
                private: u64::from(pid) << 20,
                processor: Shown::Value(0.),
                moved: Shown::Value(0.),
                title: Shown::Value(Outside::default()),
            },
            parent: None,
            private: Shown::Value(u64::from(pid) << 20),
            threads: Shown::Value(3),
            cards: Shown::Value(Used {
                most: Shown::Value((0., 0)),
                missing: 0,
            }),
            had: vec![Had::NONE],
            held: Sum {
                sum: Shown::Value(0.),
                missing: 0,
            },
            borrowed: Sum {
                sum: Shown::Value(0.),
                missing: 0,
            },
            traffic: Shown::Value(0.),
            details: Shown::Value(Arc::new(Details {
                path: Shown::Value(outside(&path)),
                native: None,
                program: Some(program.into()),
                command: Shown::Value(outside(&format!("{name} --run"))),
                account: Shown::Value(outside(r"PC\somebody")),
                integrity: Shown::Value(Integrity::Medium),
                critical: Shown::Value(false),
            })),
            about: Shown::Unavailable(Lack::NotProvided),
        }
    }

    pub fn snapshot(all: Vec<Entry>) -> Arc<Snapshot> {
        Arc::new(Snapshot::new(
            all,
            vec![Card {
                name: outside("Card"),
                is_separate: Some(true),
            }],
            0,
            Instant::now(),
            0,
        ))
    }

    pub fn details(entry: &mut Entry, change: impl FnOnce(&mut Details)) {
        let mut details = entry.details.clone().value().unwrap().as_ref().clone();
        change(&mut details);
        entry.details = Shown::Value(Arc::new(details));
    }

    #[test]
    fn a_circle_has_no_parents_and_what_hangs_on_it_has() {
        let mut parents = [Some(1), Some(2), Some(0), Some(0), Some(3), None, Some(6)];
        break_circles(&mut parents);
        assert_eq!(parents, [None, None, None, Some(0), Some(3), None, None]);
    }

    #[test]
    fn whoever_has_the_number_of_a_parent_is_not_it() {
        let mut later = entry(5, "later.exe", 0);
        later.of.id.created = Some(9000);
        later.of.id.sequence = Sequence::Known(9000);
        let all = snapshot(vec![later, entry(7, "child.exe", 5), entry(8, "b.exe", 7)]);
        let parent = |pid| all.at(pid).unwrap().parent.as_ref().map(|p| p.0.pid);
        assert_eq!([parent(5), parent(7), parent(8)], [None, None, Some(7)]);
        assert!(matches!(all.find(&id(7)), Found::There(_)));
        assert!(matches!(all.find(&id(5)), Found::Gone));
        assert!(matches!(all.find(&id(6)), Found::Gone));
        let undated = Identity {
            created: None,
            ..id(7)
        };
        assert!(matches!(all.find(&undated), Found::Unsure(_)));
    }

    #[test]
    fn its_memory_on_the_cards_is_that_of_the_separate_ones_where_there_are_any() {
        let had = |dedicated, shared| Had {
            dedicated: Shown::Value(dedicated),
            shared: Shown::Value(shared),
            ..Had::NONE
        };
        let card = |is_separate| Card {
            name: outside("Card"),
            is_separate,
        };
        let sums = |had: Vec<Had>, cards: &[Card]| {
            let mut entry = entry(1, "a.exe", 0);
            entry.had = had;
            entry.add_up(cards);
            let known = |of: Sum| (of.sum.value(), of.missing);
            (known(entry.held), known(entry.borrowed))
        };
        let both = [card(Some(false)), card(Some(true))];
        assert_eq!(
            sums(vec![had(10, 20), had(300, 4)], &both),
            ((Some(300.), 0), (Some(24.), 0))
        );
        assert_eq!(
            sums(vec![had(10, 20)], &both[..1]),
            ((Some(30.), 0), (Some(20.), 0))
        );
        // One that says nothing is missing, and is no reason to have none at all.
        let asleep = Had::lacking(Lack::Asleep);
        assert_eq!(
            sums(vec![had(10, 20), asleep], &[both[0].clone(), card(None)]),
            ((Some(30.), 1), (Some(20.), 1))
        );
        assert_eq!(sums(vec![asleep], &[card(None)]), ((None, 1), (None, 1)));
    }

    #[test]
    fn the_file_is_named_beside_what_it_says_of_itself() {
        let title = |description: &str| {
            let mut entry = entry(1, "tool.exe", 0);
            let said = |text: &str| Shown::Value(outside(text));
            entry.about = Shown::Value(Arc::new(About::Said(Claims {
                description: said(description),
                company: said(""),
                version: said(""),
                icon: Shown::Value(None),
            })));
            let (first, second) = entry.title();
            (first.shown(), second.map(Outside::shown))
        };
        let alone = ("tool.exe".to_owned(), None);
        assert_eq!(title("Tool"), ("Tool".into(), Some("tool.exe".into())));
        assert_eq!(title(" "), alone);
        assert_eq!(title("TOOL.EXE"), alone);
    }
}

//! The rows of the list: which there are, in what order, which one the person has chosen and where the keyboard is. A
//! row is known by the process or the path it stands for, never by its place (SM-REQ-413 to 418).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::field::{Field, Group, Place};
use super::search::{Hit, Query};
use super::{Entry, Found, Snapshot};
use crate::metrics::identity::Identity;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Groups,
    List,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct How {
    pub view: View,
    pub sort: Field,
    /// The largest first.
    pub falling: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Process(Identity),
    /// The path its members have.
    Group(Arc<[u16]>),
}

#[derive(Clone, Debug)]
pub enum Of {
    Process(Arc<Entry>),
    Group(Arc<Group>),
}

/// Why a row is there while something is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Nothing is looked for.
    Always,
    Found(Hit),
    /// It is over one that was found, and was not itself (SM-REQ-429).
    Above,
    /// So many of a group were.
    Members(usize),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub key: Key,
    pub of: Of,
    /// How many are above it.
    pub level: usize,
    /// None when there is nothing below it.
    pub is_open: Option<bool>,
    pub has_ended: bool,
    pub seen: Seen,
}

impl Row {
    /// Whether what is done later can be done to the very same (SM-REQ-305).
    pub fn can_be_chosen(&self) -> bool {
        match &self.of {
            Of::Process(of) => of.id().is_known() && !self.has_ended,
            Of::Group(of) => of.members.len() > 1 && !self.has_ended,
        }
    }
}

/// What the person has opened and closed. Groups are closed until then, and trees open (SM-REQ-405).
#[derive(Clone, Debug, Default)]
struct Opened {
    /// While something is looked for all is open that has something found in it.
    is_search: bool,
    /// Those that are the other way.
    other: HashSet<Key>,
}

impl Opened {
    fn is_open(&self, key: &Key) -> bool {
        let usual = self.is_search || matches!(key, Key::Process(_));
        usual != self.other.contains(key)
    }

    fn set(&mut self, key: &Key, is_open: bool) {
        if self.is_open(key) != is_open && !self.other.remove(key) {
            self.other.insert(key.clone());
        }
    }
}

/// Why nothing is chosen any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Ended,
    /// It cannot be told any more whether it is the same.
    Unsure,
    /// It is not among those that are looked for.
    Unseen,
    /// The group is not one any more, or not in this view.
    Ungrouped,
}

/// Where the keyboard goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    By(isize),
    First,
    Last,
}

/// A key that is pressed right after the rows have moved was meant for those that were still to be seen.
const LATE: Duration = Duration::from_millis(50);

struct Looked {
    query: Query,
    opened: Opened,
    /// What there is to be shown of what was found, open or not.
    seen: HashSet<Key>,
}

/// The rows that were shown before, and the one of them the keyboard was at.
struct Before {
    until: Instant,
    rows: Arc<Vec<Row>>,
    at: usize,
}

pub struct Table {
    how: How,
    opened: Opened,
    looked: Option<Looked>,
    found: usize,
    snapshot: Option<Arc<Snapshot>>,
    rows: Arc<Vec<Row>>,
    before: Option<Before>,
    chosen: Option<Key>,
    /// The row the keyboard is at, and what it stood for.
    at: usize,
    at_key: Option<Key>,
}

impl Table {
    pub fn new(how: How) -> Table {
        Table {
            how,
            opened: Opened::default(),
            looked: None,
            found: 0,
            snapshot: None,
            rows: Arc::default(),
            before: None,
            chosen: None,
            at: 0,
            at_key: None,
        }
    }

    pub fn how(&self) -> How {
        self.how
    }

    pub fn rows(&self) -> &Arc<Vec<Row>> {
        &self.rows
    }

    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        self.snapshot.as_ref()
    }

    pub fn chosen(&self) -> Option<&Key> {
        self.chosen.as_ref()
    }

    /// The place of the keyboard.
    pub fn at(&self) -> usize {
        self.at
    }

    pub fn is_looking(&self) -> bool {
        self.looked.is_some()
    }

    /// How many processes were found of how many.
    pub fn count(&self) -> (usize, usize) {
        let all = self.snapshot.as_ref().map_or(0, |s| s.all.len());
        (self.found, all)
    }

    /// The row of the chosen one, wherever it is and if it can be seen.
    pub fn chosen_row(&self) -> Option<&Row> {
        let place = self.place_of(self.chosen.as_ref()?)?;
        self.rows.get(place)
    }

    pub fn place_of(&self, key: &Key) -> Option<usize> {
        self.rows.iter().position(|r| r.key == *key)
    }

    /// What the person chose as it is now.
    pub fn chosen_one(&self) -> Option<Of> {
        let snapshot = self.snapshot.as_ref()?;
        match self.chosen.as_ref()? {
            Key::Process(id) => match snapshot.find(id) {
                Found::There(entry) => Some(Of::Process(entry.clone())),
                _ => None,
            },
            Key::Group(program) => group(snapshot, program).map(|g| Of::Group(Arc::new(g))),
        }
    }

    /// What there is now. While the person is at the rows they stay where they are (SM-REQ-413). Without a snapshot
    /// nothing is known, and nothing is shown.
    pub fn take(
        &mut self,
        snapshot: Option<Arc<Snapshot>>,
        is_still: bool,
        now: Instant,
    ) -> Option<Lost> {
        let had_rows = self.snapshot.is_some() && !self.rows.is_empty();
        self.snapshot = snapshot;
        let Some(snapshot) = self.snapshot.clone() else {
            self.found = 0;
            if let Some(looked) = &mut self.looked {
                looked.seen.clear();
            }
            self.show(Vec::new(), now);
            return None;
        };
        let gone = |key: &Key| match key {
            Key::Process(id) => matches!(snapshot.find(id), Found::Gone),
            Key::Group(_) => false,
        };
        // Whoever has the number next has nothing of it.
        self.opened.other.retain(|key| !gone(key));
        if let Some(looked) = &mut self.looked {
            looked.opened.other.retain(|key| !gone(key));
        }
        if is_still && had_rows {
            self.hold(&snapshot);
        } else {
            self.arrange(now);
        }
        self.follow()
    }

    /// The same rows, with what is in them now. What is found is counted anew all the same.
    fn hold(&mut self, snapshot: &Arc<Snapshot>) {
        let found: Option<HashMap<Key, Seen>> = self.looked.is_some().then(|| {
            let rows = self.arranged(snapshot).into_iter();
            rows.map(|r| (r.key, r.seen)).collect()
        });
        let mut groups: HashMap<&Arc<[u16]>, Vec<Arc<Entry>>> = HashMap::new();
        for entry in &snapshot.all {
            if let Some(program) = entry.program() {
                groups.entry(program).or_default().push(entry.clone());
            }
        }
        let mut rows = self.rows.as_ref().clone();
        for row in &mut rows {
            match &row.key {
                Key::Process(id) => match snapshot.find(id) {
                    Found::There(entry) => row.of = Of::Process(entry.clone()),
                    Found::Unsure(entry) => {
                        row.of = Of::Process(entry.clone());
                        row.key = Key::Process(*entry.id());
                    }
                    Found::Gone => row.has_ended = true,
                },
                Key::Group(program) => match groups.remove(program) {
                    Some(members) => {
                        row.of = Of::Group(Arc::new(Group::new(program.clone(), members)));
                        row.has_ended = false;
                    }
                    None => row.has_ended = true,
                },
            }
            if let (Some(found), false) = (&found, row.has_ended) {
                row.seen = found.get(&row.key).copied().unwrap_or(Seen::Above);
            }
        }
        self.at_key = rows.get(self.at).map(|r| r.key.clone());
        self.rows = Arc::new(rows);
    }

    /// Lets go of the chosen one when it is not that one any more, or not to be seen because of a search. It never goes
    /// over to another.
    fn follow(&mut self) -> Option<Lost> {
        let (chosen, snapshot) = (self.chosen.as_ref()?, self.snapshot.as_ref()?);
        let lost = match chosen {
            Key::Process(id) => match snapshot.find(id) {
                Found::There(_) => None,
                Found::Gone => Some(Lost::Ended),
                Found::Unsure(_) => Some(Lost::Unsure),
            },
            Key::Group(program) => {
                let members = snapshot.all.iter().filter(|e| e.program() == Some(program));
                let is_one = self.how.view == View::Groups && members.count() > 1;
                (!is_one).then_some(Lost::Ungrouped)
            }
        };
        let is_unseen = |l: &Looked| !l.seen.contains(chosen);
        let unseen = self.looked.as_ref().is_some_and(is_unseen);
        let lost = lost.or(unseen.then_some(Lost::Unseen));
        if lost.is_some() {
            self.chosen = None;
        }
        lost
    }

    /// Puts all in the order that is wanted, at once.
    fn arrange(&mut self, now: Instant) {
        if let Some(snapshot) = self.snapshot.clone() {
            let rows = self.arranged(&snapshot);
            self.show(rows, now);
        }
    }

    /// All rows in the order that is wanted. What is found is counted, too.
    fn arranged(&mut self, snapshot: &Snapshot) -> Vec<Row> {
        let opened = match &self.looked {
            Some(looked) => &looked.opened,
            None => &self.opened,
        };
        let mut arranging = Arranging::new(snapshot, self.how, opened);
        if let Some(looked) = &self.looked {
            let hits = snapshot.all.iter().map(|e| looked.query.find(e)).collect();
            arranging.hits = Some(hits);
        }
        let rows = match self.how.view {
            View::Groups => arranging.groups(),
            View::List => arranging.list(),
            View::Tree => arranging.tree(),
        };
        let hits = arranging.hits.iter().flatten();
        self.found = hits.filter(|h| h.is_some()).count();
        let seen = arranging.seen;
        if let Some(looked) = &mut self.looked {
            looked.seen = seen;
        }
        rows
    }

    fn show(&mut self, rows: Vec<Row>, now: Instant) {
        let before = std::mem::replace(&mut self.rows, Arc::new(rows));
        let until = now + LATE;
        // More than once in the same moment: only the first of them was to be seen.
        if self.before.as_ref().is_none_or(|b| b.until != until) {
            self.before = Some(Before {
                until,
                rows: before,
                at: self.at,
            });
        }
        // The keyboard stays with what it was at. If that is under one that is closed it is at that one, and if it is
        // gone at what is in its place.
        let place = self.at_key.clone().and_then(|key| {
            let mut key = Some(key);
            while let Some(of) = key {
                if let Some(place) = self.place_of(&of) {
                    return Some(place);
                }
                key = self.above(&of);
            }
            None
        });
        let last = self.rows.len().saturating_sub(1);
        self.at = place.unwrap_or(self.at.min(last));
        self.at_key = self.rows.get(self.at).map(|r| r.key.clone());
    }

    /// What it is under in this view.
    fn above(&self, key: &Key) -> Option<Key> {
        let (Key::Process(id), Found::There(entry)) = (
            key,
            match key {
                Key::Process(id) => self.snapshot.as_ref()?.find(id),
                Key::Group(_) => return None,
            },
        ) else {
            return None;
        };
        match self.how.view {
            View::Groups => entry.program().cloned().map(Key::Group),
            View::List => None,
            View::Tree => entry
                .parent
                .as_ref()
                .filter(|(parent, _)| parent != id)
                .map(|(parent, _)| Key::Process(*parent)),
        }
    }

    pub fn set_how(&mut self, how: How, now: Instant) -> Option<Lost> {
        if self.how == how {
            return None;
        }
        let is_other_view = self.how.view != how.view;
        self.how = how;
        self.arrange(now);
        let lost = self.follow();
        if let (true, Some(chosen)) = (is_other_view, self.chosen.clone()) {
            self.reveal(&chosen, now);
        }
        lost
    }

    /// `query` is None when nothing is looked for any more: then all is open and closed as it was before.
    pub fn look_for(&mut self, query: Option<Query>, now: Instant) -> Option<Lost> {
        let was = self.looked.as_ref().map(|l| &l.query);
        if was == query.as_ref() {
            return None;
        }
        self.looked = query.map(|query| Looked {
            query,
            opened: Opened {
                is_search: true,
                other: HashSet::new(),
            },
            seen: HashSet::new(),
        });
        self.arrange(now);
        self.follow()
    }

    fn opened(&mut self) -> &mut Opened {
        match &mut self.looked {
            Some(looked) => &mut looked.opened,
            None => &mut self.opened,
        }
    }

    pub fn open(&mut self, key: &Key, is_open: bool, now: Instant) {
        self.opened().set(key, is_open);
        self.arrange(now);
    }

    /// Every one that has something below it in this view (SM-REQ-405).
    pub fn open_all(&mut self, is_open: bool, now: Instant) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let keys: HashSet<Key> = match self.how.view {
            View::Groups => {
                let mut members: HashMap<&Arc<[u16]>, usize> = HashMap::new();
                for program in snapshot.all.iter().filter_map(|e| e.program()) {
                    *members.entry(program).or_default() += 1;
                }
                // One that becomes a group later is closed like any other.
                let is = |(_, n): &(&Arc<[u16]>, usize)| *n > 1 || !is_open;
                let groups = members.into_iter().filter(is);
                groups
                    .map(|(program, _)| Key::Group(program.clone()))
                    .collect()
            }
            View::Tree => {
                let parents = snapshot.all.iter().filter_map(|e| e.parent.as_ref());
                parents.map(|(id, _)| Key::Process(*id)).collect()
            }
            View::List => return,
        };
        let opened = self.opened();
        keys.iter().for_each(|key| opened.set(key, is_open));
        self.arrange(now);
    }

    /// Opens what it is under, and brings the keyboard there. Whether it is to be seen then.
    fn reveal(&mut self, key: &Key, now: Instant) -> bool {
        let mut above = self.above(key);
        while let Some(of) = above {
            self.opened().set(&of, true);
            above = self.above(&of);
        }
        self.arrange(now);
        self.put_keyboard(key)
    }

    /// Chooses a process wherever it is, such as a parent (SM-REQ-423). Nothing is looked for any more. False when it is
    /// not there, and then nothing is chosen.
    pub fn choose_one(&mut self, id: &Identity, now: Instant) -> bool {
        self.looked = None;
        let key = Key::Process(*id);
        let is_there = self
            .snapshot
            .as_ref()
            .is_some_and(|s| matches!(s.find(id), Found::There(_)));
        if !is_there {
            self.chosen = None;
            self.arrange(now);
            return false;
        }
        self.chosen = Some(key.clone());
        self.reveal(&key, now)
    }

    /// A row was pressed: `key` is what was drawn there. Whether it could be chosen.
    pub fn press(&mut self, key: &Key) -> bool {
        self.put_keyboard(key);
        self.choose(key)
    }

    /// Whether it is there to be gone to.
    fn put_keyboard(&mut self, key: &Key) -> bool {
        let was = self.before.as_ref();
        let was = was.and_then(|b| b.rows.iter().position(|r| r.key == *key));
        if let (Some(before), Some(was)) = (&mut self.before, was) {
            before.at = was;
        }
        let Some(place) = self.place_of(key) else {
            return false;
        };
        if was.is_none() {
            // Who came to it has seen the rows as they are now.
            self.before = None;
        }
        self.at = place;
        self.at_key = Some(key.clone());
        true
    }

    /// Why it cannot be chosen.
    pub fn why_not(&self, key: &Key) -> Lost {
        let row = self.place_of(key).map(|n| &self.rows[n]);
        let is_gone = match (key, &self.snapshot) {
            (Key::Process(id), Some(snapshot)) => matches!(snapshot.find(id), Found::Gone),
            // Nothing is known of any.
            (_, None) => false,
            _ => row.is_none(),
        };
        if is_gone || row.is_some_and(|r| r.has_ended) {
            return Lost::Ended;
        }
        let is_unseen = |l: &Looked| !l.seen.contains(key);
        match row.is_none_or(Row::can_be_chosen) && self.looked.as_ref().is_some_and(is_unseen) {
            true => Lost::Unseen,
            false => Lost::Unsure,
        }
    }

    /// Chooses it if it can be, or else nothing.
    fn choose(&mut self, key: &Key) -> bool {
        self.chosen = None;
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let row = self.place_of(key).map(|n| &self.rows[n]);
        let can = match (row, key) {
            (Some(row), _) => row.can_be_chosen(),
            // It has moved out of sight since it was drawn.
            (None, Key::Process(id)) => {
                id.is_known() && matches!(snapshot.find(id), Found::There(_))
            }
            (None, Key::Group(_)) => false,
        };
        if can {
            self.chosen = Some(key.clone());
            // What cannot be seen because of a search is not chosen either.
            return self.follow().is_none();
        }
        false
    }

    /// The rows as the person saw them at `now`, and which the keyboard was at.
    fn seen(&self, now: Instant) -> (&Arc<Vec<Row>>, usize) {
        match &self.before {
            Some(before) if now < before.until => (&before.rows, before.at),
            _ => (&self.rows, self.at),
        }
    }

    /// The row a key is for that is pressed at `now`.
    pub fn row_seen(&self, now: Instant) -> Option<&Row> {
        let (rows, at) = self.seen(now);
        rows.get(at)
    }

    /// Moves the keyboard, and chooses the row it comes to. Whether that could be chosen; None when there is no row.
    pub fn go(&mut self, go: Go, now: Instant) -> Option<bool> {
        let (seen, at) = self.seen(now);
        let seen = seen.clone();
        let last = seen.len().checked_sub(1)?;
        let to = match go {
            Go::By(n) => at.saturating_add_signed(n).min(last),
            Go::First => 0,
            Go::Last => last,
        };
        Some(self.come(&seen[to].key.clone(), to))
    }

    fn come(&mut self, key: &Key, place: usize) -> bool {
        match self.place_of(key) {
            Some(_) => self.press(key),
            // It has gone since: the keyboard is where it was, and nothing is chosen.
            None => {
                if let Some(before) = &mut self.before {
                    before.at = place;
                }
                self.at = place.min(self.rows.len().saturating_sub(1));
                self.at_key = self.rows.get(self.at).map(|r| r.key.clone());
                self.chosen = None;
                false
            }
        }
    }

    /// The row the keyboard is at.
    pub fn row_at(&self) -> Option<&Row> {
        self.rows.get(self.at)
    }

    /// The key to the right: opens, or goes to the first below. The one to the left: closes, or goes to what it is under.
    /// Whether anything came of it.
    pub fn aside(&mut self, is_right: bool, now: Instant) -> bool {
        let (seen, at) = self.seen(now);
        let seen = seen.clone();
        let Some(row) = seen.get(at) else {
            return false;
        };
        let (key, level) = (row.key.clone(), row.level);
        match (is_right, row.is_open) {
            (true, Some(false)) => self.open(&key, true, now),
            (false, Some(true)) => self.open(&key, false, now),
            (true, Some(true)) => {
                let Some(below) = seen.get(at + 1) else {
                    return false;
                };
                self.come(&below.key, at + 1);
            }
            (false, _) if level > 0 => {
                let above = seen[..at].iter().rposition(|r| r.level < level);
                let Some(above) = above else { return false };
                self.come(&seen[above].key, above);
            }
            _ => return false,
        }
        true
    }
}

fn group(snapshot: &Snapshot, program: &Arc<[u16]>) -> Option<Group> {
    let of = snapshot.all.iter().filter(|e| e.program() == Some(program));
    let members: Vec<_> = of.cloned().collect();
    (!members.is_empty()).then(|| Group::new(program.clone(), members))
}

struct Arranging<'a> {
    all: &'a [Arc<Entry>],
    snapshot: &'a Snapshot,
    how: How,
    opened: &'a Opened,
    places: Vec<Place>,
    /// What was found, when something is looked for.
    hits: Option<Vec<Option<Hit>>>,
    seen: HashSet<Key>,
}

impl<'a> Arranging<'a> {
    fn new(snapshot: &'a Snapshot, how: How, opened: &'a Opened) -> Arranging<'a> {
        let places = snapshot.all.iter().map(|e| Place::of(e, how.sort));
        Arranging {
            all: &snapshot.all,
            snapshot,
            how,
            opened,
            places: places.collect(),
            hits: None,
            seen: HashSet::new(),
        }
    }

    fn sort(&self, all: &mut [usize]) {
        let by = |a: &usize, b: &usize| self.places[*a].cmp(&self.places[*b], self.how.falling);
        all.sort_by(by);
    }

    fn hit(&self, of: usize) -> Seen {
        match &self.hits {
            None => Seen::Always,
            Some(hits) => hits[of].map_or(Seen::Above, Seen::Found),
        }
    }

    fn row(&self, of: usize, level: usize, is_open: Option<bool>) -> Row {
        Row {
            key: Key::Process(*self.all[of].id()),
            of: Of::Process(self.all[of].clone()),
            level,
            is_open,
            has_ended: false,
            seen: self.hit(of),
        }
    }

    /// Those that were found, or all.
    fn found(&mut self) -> Vec<usize> {
        let is = |n: &usize| self.hits.as_ref().is_none_or(|hits| hits[*n].is_some());
        let found: Vec<usize> = (0..self.all.len()).filter(is).collect();
        if self.hits.is_some() {
            let keys = found.iter().map(|n| Key::Process(*self.all[*n].id()));
            self.seen.extend(keys);
        }
        found
    }

    fn list(&mut self) -> Vec<Row> {
        let mut found = self.found();
        self.sort(&mut found);
        found.into_iter().map(|n| self.row(n, 0, None)).collect()
    }

    fn groups(&mut self) -> Vec<Row> {
        let found = self.found();
        let mut programs: HashMap<&Arc<[u16]>, Vec<usize>> = HashMap::new();
        for (n, entry) in self.all.iter().enumerate() {
            if let Some(program) = entry.program() {
                programs.entry(program).or_default().push(n);
            }
        }
        programs.retain(|_, members| members.len() > 1);
        let mut below: HashMap<&Arc<[u16]>, Vec<usize>> = HashMap::new();
        let mut tops: Vec<(Place, Result<usize, Arc<Group>>)> = Vec::new();
        for n in found {
            let program = self.all[n].program();
            match program.filter(|p| programs.contains_key(p)) {
                Some(program) => below.entry(program).or_default().push(n),
                None => tops.push((self.places[n].clone(), Ok(n))),
            }
        }
        for program in below.keys() {
            let members = programs[program].iter().map(|n| self.all[*n].clone());
            let group = Group::new((*program).clone(), members.collect());
            let place = Place::of_group(&group, self.how.sort, self.how.falling);
            tops.push((place, Err(Arc::new(group))));
        }
        tops.sort_by(|a, b| a.0.cmp(&b.0, self.how.falling));
        let mut rows = Vec::new();
        for (_, top) in tops {
            let group = match top {
                Ok(n) => {
                    rows.push(self.row(n, 0, None));
                    continue;
                }
                Err(group) => group,
            };
            let mut members = below.remove(&group.program).unwrap_or_default();
            let key = Key::Group(group.program.clone());
            let is_open = self.opened.is_open(&key);
            if self.hits.is_some() {
                self.seen.insert(key.clone());
            }
            rows.push(Row {
                key,
                of: Of::Group(group),
                level: 0,
                is_open: Some(is_open),
                has_ended: false,
                seen: match self.hits {
                    Some(_) => Seen::Members(members.len()),
                    None => Seen::Always,
                },
            });
            if is_open {
                self.sort(&mut members);
                rows.extend(members.into_iter().map(|n| self.row(n, 1, None)));
            }
        }
        rows
    }

    fn tree(&mut self) -> Vec<Row> {
        let parent = |n: usize| {
            let (id, _) = self.all[n].parent.as_ref()?;
            self.snapshot.place_of(id)
        };
        let parents: Vec<Option<usize>> = (0..self.all.len()).map(parent).collect();
        // Those that were found, and all above them.
        let mut is_there = vec![self.hits.is_none(); self.all.len()];
        for n in self.found() {
            let mut at = Some(n);
            while let Some(n) = at.filter(|n| !is_there[*n]) {
                is_there[n] = true;
                at = parents[n];
            }
        }
        if self.hits.is_some() {
            let there = is_there.iter().enumerate().filter(|(_, is)| **is);
            let keys = there.map(|(n, _)| Key::Process(*self.all[n].id()));
            self.seen.extend(keys);
        }
        let mut below: Vec<Vec<usize>> = vec![Vec::new(); self.all.len()];
        let mut tops = Vec::new();
        for n in (0..self.all.len()).filter(|n| is_there[*n]) {
            match parents[n] {
                Some(parent) => below[parent].push(n),
                None => tops.push(n),
            }
        }
        let mut rows = Vec::new();
        // Not by a call within a call: there may be hundreds of levels.
        self.sort(&mut tops);
        let mut next: Vec<(usize, usize)> = tops.into_iter().rev().map(|n| (n, 0)).collect();
        while let Some((n, level)) = next.pop() {
            let mut children = std::mem::take(&mut below[n]);
            let is_open = self.opened.is_open(&Key::Process(*self.all[n].id()));
            let has_any = !children.is_empty();
            rows.push(self.row(n, level, has_any.then_some(is_open)));
            if is_open {
                self.sort(&mut children);
                next.extend(children.into_iter().rev().map(|n| (n, level + 1)));
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests;

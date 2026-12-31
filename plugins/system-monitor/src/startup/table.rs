//! The rows of the page: what is in their cells, in what order they are, which one the person has chosen and where the
//! keyboard is. A row is known by the place and the name of what it stands for, never by where it is (SM-REQ-708).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::SharedString;

use super::hub::Row;
use super::item::{Bad, Locked, Program, State as Is};
use super::sys::lack_by;
use super::{Key, Origin};
use crate::metrics::details::About;
use crate::metrics::outside::Outside;
use crate::metrics::program::Claims;
use crate::processes::field::{Cell, Part, State};
use crate::processes::search::Query;
use crate::processes::table::Go;
use crate::source::{Lack, Shown};
use crate::words::{self, Word};
use crate::{system, time};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    State,
    Scope,
    Source,
    Path,
    // Only of the one that is looked at closer.
    Command,
    Place,
    Since,
    Description,
    Company,
    Version,
}

use Field::*;

pub const COLUMNS: [Field; 5] = [Name, State, Scope, Source, Path];

/// All, in the order in which they are read of one (SM-REQ-706).
pub const ALL: [Field; 11] = [
    Name,
    State,
    Since,
    Scope,
    Source,
    Place,
    Command,
    Path,
    Description,
    Company,
    Version,
];

impl Field {
    pub fn name(self) -> Word {
        match self {
            Name => words::OF_NAME,
            State => words::STARTUP_STATE,
            Scope => words::STARTUP_SCOPE,
            Source => words::STARTUP_SOURCE,
            Path => words::STARTUP_PATH,
            Command => words::STARTUP_COMMAND,
            Place => words::STARTUP_PLACE,
            Since => words::STARTUP_SINCE,
            Description => words::OF_DESCRIPTION,
            Company => words::OF_COMPANY,
            Version => words::VERSION,
        }
    }

    /// Its name among the controls.
    pub fn key(self) -> &'static str {
        match self {
            Name => "name",
            State => "state",
            Scope => "scope",
            Source => "source",
            Path => "path",
            Command => "command",
            Place => "place",
            Since => "since",
            Description => "description",
            Company => "company",
            Version => "version",
        }
    }

    pub fn is_claim(self) -> bool {
        matches!(self, Description | Company | Version)
    }

    /// What another program says, and not this one.
    pub fn is_of_others(self) -> bool {
        matches!(self, Name | Path | Command | Place) || self.is_claim()
    }
}

pub fn scope(of: Origin) -> Word {
    match of.is_machine() {
        true => words::SCOPE_MACHINE,
        false => words::SCOPE_USER,
    }
}

pub fn source(of: Origin) -> Word {
    match of {
        Origin::UserRun | Origin::MachineRun => words::SOURCE_RUN,
        Origin::MachineRun32 => words::SOURCE_RUN_32,
        Origin::UserFolder => words::SOURCE_FOLDER,
        Origin::MachineFolder => words::SOURCE_FOLDER_ALL,
        Origin::Tasks => words::SOURCE_PACKAGE,
    }
}

fn claim(row: &Row, part: fn(&Claims) -> &Shown<Outside>) -> Cell {
    if row.is_missing() {
        return vec![Part::Own(words::STARTUP_MISSING.text())];
    }
    if matches!(&row.item.program, Program::Unsure) {
        return vec![Part::Own(words::UNSURE.text())];
    }
    let about = match &row.about {
        Shown::Value(about) => about,
        Shown::Reading => return vec![Part::State(State::Reading)],
        Shown::Unavailable(lack) => return vec![Part::State(State::Unavailable(*lack))],
    };
    vec![match &**about {
        About::Said(claims) => match part(claims) {
            Shown::Value(text) => Part::Outside(text.clone()),
            Shown::Reading => Part::State(State::Reading),
            Shown::Unavailable(lack) => Part::State(State::Unavailable(*lack)),
        },
        About::Left(left) => Part::State(State::NotRead(*left)),
        About::Unavailable(lack) => Part::State(State::Unavailable(*lack)),
    }]
}

pub fn cell(row: &Row, field: Field) -> Cell {
    let item = &row.item;
    let own = |word: Word| vec![Part::Own(word.text())];
    match field {
        Name => vec![Part::Outside(item.name.clone())],
        State => match item.state {
            Is::On => own(words::STATE_ON),
            Is::Off => own(words::STATE_OFF),
            Is::Managed => own(words::STATE_MANAGED),
            Is::Unsure => own(words::UNSURE),
            Is::Unavailable(code) => vec![Part::State(State::Unavailable(lack_by(code)))],
        },
        Scope => own(scope(item.key.origin)),
        Source => own(source(item.key.origin)),
        Path => match &item.program {
            Program::Known { path, .. } => vec![Part::Outside(path.clone())],
            Program::Unsure => own(words::UNSURE),
        },
        Command => match (&item.command, item.key.origin) {
            (Some(command), _) => vec![Part::Outside(command.clone())],
            (None, Origin::Tasks) => own(words::COMMAND_OF_PACKAGE),
            (None, _) if item.bad.is_some() || item.is_damaged => own(words::COMMAND_NONE),
            (None, _) => vec![Part::State(State::Unavailable(Lack::Unknown))],
        },
        Place => match item.key.origin {
            Origin::Tasks => own(words::PLACE_PACKAGE),
            _ => vec![Part::Outside(row.place.as_ref().clone())],
        },
        Since => match (row.by_us, item.state) {
            (Some(at), _) => vec![Part::Own(time::text(system::local(at)).into())],
            (None, Is::Off) => own(words::SINCE_OTHER),
            (None, Is::On) => own(words::SINCE_NONE),
            // Whether it is off at all is not known, or not this person's to say.
            (None, _) => cell(row, State),
        },
        Description => claim(row, |c| &c.description),
        Company => claim(row, |c| &c.company),
        Version => claim(row, |c| &c.version),
    }
}

/// What is said beside the name, as short as it is in a list.
pub fn beside_name(row: &Row) -> Vec<Word> {
    let mut all = Vec::new();
    if row.by_us.is_some() {
        all.push(words::BY_US);
    }
    if row.item.bad.is_some() {
        all.push(words::STARTUP_BAD);
    }
    if row.item.is_damaged {
        all.push(words::STARTUP_DAMAGED);
    }
    if row.is_missing() {
        all.push(words::STARTUP_MISSING);
    }
    if row.item.is_passed {
        all.push(words::STARTUP_PASSED);
    }
    all
}

/// What there is to know of it beyond its cells, in whole sentences.
pub fn notes(row: &Row) -> Vec<Word> {
    let item = &row.item;
    let bad = item.bad.map(|bad| match bad {
        Bad::NotText => words::BAD_NOT_TEXT,
        Bad::Empty => words::BAD_EMPTY,
        Bad::NoName => words::BAD_NO_NAME,
    });
    let all = [
        bad,
        item.is_damaged.then_some(words::DAMAGED_WHAT),
        row.is_missing().then_some(words::MISSING_WHAT),
        item.is_long().then_some(words::LONG_WHAT),
        item.is_passed.then_some(words::PASSED_WHAT),
    ];
    all.into_iter().flatten().collect()
}

/// Nobody can say that it is started the next time, although it is switched on (SM-REQ-711).
pub fn is_doubtful(row: &Row) -> bool {
    !notes(row).is_empty()
}

/// Why it cannot be switched here.
pub fn why_locked(of: Locked) -> SharedString {
    let word = match of {
        Locked::Machine => words::LOCKED_MACHINE,
        Locked::Package => words::LOCKED_PACKAGE,
        Locked::Bad => words::LOCKED_BAD,
        Locked::Name => words::LOCKED_NAME,
        Locked::Unsure => words::LOCKED_UNSURE,
        Locked::Unavailable => words::LOCKED_UNAVAILABLE,
        Locked::NotRead(why) => {
            let why = why.map_or(State::Unavailable(Lack::Unknown), State::NotRead);
            return words::LOCKED_NOT_READ.with(&[&why.whole()]);
        }
    };
    word.text()
}

/// What it is put in order by. None of what has no value is before anything that has one, whatever the order.
fn sorted(row: &Row, by: Field) -> Option<(usize, String)> {
    let small = |of: &Outside| (0, of.shown().to_lowercase());
    let own = |place: usize| (place, String::new());
    let origin = row.item.key.origin;
    Some(match by {
        State => own(match row.item.state {
            Is::On => 0,
            Is::Off => 1,
            Is::Managed => 2,
            Is::Unsure => 3,
            Is::Unavailable(_) => return None,
        }),
        Scope => own(origin.is_machine().into()),
        Source => {
            let place = |of: &Origin| source(*of) == source(origin);
            own(Origin::ALL.iter().position(place).unwrap_or_default())
        }
        Path => match &row.item.program {
            Program::Known { path, .. } => small(path),
            Program::Unsure => return None,
        },
        _ => small(&row.item.name),
    })
}

fn arranged(mut rows: Vec<Row>, by: Field, falling: bool) -> Vec<Row> {
    let mut all: Vec<_> = rows
        .drain(..)
        .map(|row| (sorted(&row, by), sorted(&row, Name), row))
        .collect();
    all.sort_by(|a, b| {
        let first = match (&a.0, &b.0) {
            (Some(a), Some(b)) if falling => b.cmp(a),
            (Some(a), Some(b)) => a.cmp(b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };
        // Two that look the same stay where they are from one time to the next.
        let then = || a.1.cmp(&b.1).then_with(|| a.2.item.key.cmp(&b.2.item.key));
        first.then_with(then)
    });
    all.into_iter().map(|(_, _, row)| row).collect()
}

fn is_found(query: &Query, row: &Row) -> bool {
    let is = |of: &Shown<Outside>| matches!(of, Shown::Value(of) if query.is_in(of));
    let claims = match &row.about {
        Shown::Value(about) => match &**about {
            About::Said(claims) => is(&claims.description) || is(&claims.company),
            _ => false,
        },
        _ => false,
    };
    let path = match &row.item.program {
        Program::Known { path, .. } => query.is_in(path),
        Program::Unsure => false,
    };
    claims || path || query.is_in(&row.item.name)
}

#[derive(Clone, Debug)]
pub struct Listed {
    pub row: Row,
    /// It stays until the rows may move again (SM-REQ-413).
    pub is_gone: bool,
}

impl Listed {
    pub fn key(&self) -> &Key {
        &self.row.item.key
    }
}

/// Why nothing is chosen any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Gone,
    Unseen,
}

/// A key that is pressed right after the rows have moved was meant for those that were still to be seen.
const LATE: Duration = Duration::from_millis(50);

struct Before {
    until: Instant,
    rows: Arc<Vec<Listed>>,
    at: usize,
}

pub struct Table {
    by: Field,
    falling: bool,
    query: Option<Query>,
    /// All there are, found or not.
    all: Vec<Row>,
    rows: Arc<Vec<Listed>>,
    before: Option<Before>,
    chosen: Option<Key>,
    at: usize,
    at_key: Option<Key>,
}

impl Default for Table {
    fn default() -> Table {
        Table {
            by: Name,
            falling: false,
            query: None,
            all: Vec::new(),
            rows: Arc::default(),
            before: None,
            chosen: None,
            at: 0,
            at_key: None,
        }
    }
}

impl Table {
    pub fn rows(&self) -> &Arc<Vec<Listed>> {
        &self.rows
    }

    pub fn order(&self) -> (Field, bool) {
        (self.by, self.falling)
    }

    pub fn chosen(&self) -> Option<&Key> {
        self.chosen.as_ref()
    }

    /// The chosen one as it is now.
    pub fn chosen_row(&self) -> Option<&Row> {
        let chosen = self.chosen.as_ref()?;
        self.all.iter().find(|r| r.item.key == *chosen)
    }

    pub fn find(&self, key: &Key) -> Option<&Row> {
        self.all.iter().find(|r| r.item.key == *key)
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn row_at(&self) -> Option<&Listed> {
        self.rows.get(self.at)
    }

    pub fn is_looking(&self) -> bool {
        self.query.is_some()
    }

    /// How many were found of how many.
    pub fn count(&self) -> (usize, usize) {
        let found = |query: &Query| self.all.iter().filter(|r| is_found(query, r)).count();
        let all = self.all.len();
        (self.query.as_ref().map_or(all, found), all)
    }

    /// What there is now. While the person is at the rows they stay where they are, with what is in them now.
    pub fn take(&mut self, all: Vec<Row>, is_still: bool, now: Instant) -> Option<Lost> {
        self.all = all;
        if is_still && !self.rows.is_empty() {
            let new: HashMap<&Key, &Row> = self.all.iter().map(|r| (&r.item.key, r)).collect();
            let rows = self.rows.iter().map(|was| match new.get(was.key()) {
                Some(row) => Listed {
                    row: (*row).clone(),
                    is_gone: false,
                },
                None => Listed {
                    row: was.row.clone(),
                    is_gone: true,
                },
            });
            self.rows = Arc::new(rows.collect());
        } else {
            self.arrange(now);
        }
        self.follow()
    }

    pub fn look_for(&mut self, query: Option<Query>, now: Instant) -> Option<Lost> {
        if self.query == query {
            return None;
        }
        self.query = query;
        self.arrange(now);
        self.follow()
    }

    /// By this column; the other way round if it was already.
    pub fn sort_by(&mut self, by: Field, now: Instant) {
        self.falling = self.by == by && !self.falling;
        self.by = by;
        self.arrange(now);
    }

    /// Lets go of what was chosen when it is not there, or not to be seen because of a search. Never for another.
    fn follow(&mut self) -> Option<Lost> {
        self.chosen.as_ref()?;
        let lost = match (self.chosen_row(), &self.query) {
            (None, _) => Lost::Gone,
            (Some(row), Some(query)) if !is_found(query, row) => Lost::Unseen,
            _ => return None,
        };
        self.chosen = None;
        Some(lost)
    }

    fn arrange(&mut self, now: Instant) {
        let is_shown = |row: &&Row| self.query.as_ref().is_none_or(|q| is_found(q, row));
        let rows: Vec<Row> = self.all.iter().filter(is_shown).cloned().collect();
        let rows = arranged(rows, self.by, self.falling).into_iter();
        let rows = rows.map(|row| Listed {
            row,
            is_gone: false,
        });
        let before = std::mem::replace(&mut self.rows, Arc::new(rows.collect()));
        let until = now + LATE;
        if self.before.as_ref().is_none_or(|b| b.until != until) {
            self.before = Some(Before {
                until,
                rows: before,
                at: self.at,
            });
        }
        // The keyboard stays with what it was at, or is at what is in its place.
        let place = self.at_key.as_ref().and_then(|key| self.place_of(key));
        let last = self.rows.len().saturating_sub(1);
        self.at = place.unwrap_or(self.at.min(last));
        self.at_key = self.row_at().map(|r| r.key().clone());
    }

    fn place_of(&self, key: &Key) -> Option<usize> {
        self.rows.iter().position(|r| r.key() == key)
    }

    /// A row was pressed: `key` is what was drawn there. Whether it could be chosen.
    pub fn press(&mut self, key: &Key) -> bool {
        self.chosen = None;
        let Some(place) = self.place_of(key) else {
            return false;
        };
        let seen = self.before.as_mut();
        let was = seen.and_then(|before| {
            let was = before.rows.iter().position(|r| r.key() == key)?;
            before.at = was;
            Some(was)
        });
        if was.is_none() {
            // Who came to it has seen the rows as they are now.
            self.before = None;
        }
        self.at = place;
        self.at_key = Some(key.clone());
        if !self.rows[place].is_gone {
            self.chosen = Some(key.clone());
        }
        self.follow().is_none() && self.chosen.is_some()
    }

    fn seen(&self, now: Instant) -> (&Arc<Vec<Listed>>, usize) {
        match &self.before {
            Some(before) if now < before.until => (&before.rows, before.at),
            _ => (&self.rows, self.at),
        }
    }

    /// What a key is for that is pressed at `now`.
    pub fn key_seen(&self, now: Instant) -> Option<Key> {
        let (rows, at) = self.seen(now);
        rows.get(at).map(|r| r.key().clone())
    }

    /// Moves the keyboard, and chooses the row it comes to. Whether that could be chosen; None when there is no row.
    pub fn go(&mut self, go: Go, now: Instant) -> Option<bool> {
        let (seen, at) = self.seen(now);
        let last = seen.len().checked_sub(1)?;
        let to = match go {
            Go::By(n) => at.saturating_add_signed(n).min(last),
            Go::First => 0,
            Go::Last => last,
        };
        let key = seen[to].key().clone();
        Some(self.press(&key))
    }
}

/// So that two of one name are not taken for each other wherever one is spoken of.
pub fn name_of(key: &Key, name: &Outside) -> String {
    let of = words::BESIDE.with(&[&place_name(key.origin)]);
    match name.is_empty() {
        true => format!("{}{of}", words::BLANK.text()),
        false => format!("{}{of}", name.within()),
    }
}

pub fn place_name(of: Origin) -> String {
    words::PLACE_IS
        .with(&[&scope(of).text(), &source(of).text()])
        .to_string()
}

#[cfg(test)]
pub mod tests {
    use super::super::item::Item;
    use super::super::switch::{self, Saved, BINARY};
    use super::super::What;
    use super::*;
    use crate::metrics::outside::LONG;

    pub fn row(origin: Origin, name: &str, state: Is) -> Row {
        let units: Vec<u16> = name.encode_utf16().collect();
        let of = |text: String| Outside::of(&text, LONG);
        let saved = match state {
            Is::Off => Saved::Value(BINARY, switch::off(9).to_vec()),
            _ => Saved::None,
        };
        Row {
            item: Arc::new(Item {
                key: Key::new(origin, &units),
                name: Outside::new(&units, LONG),
                what: What::Value(1, units.iter().flat_map(|u| u.to_le_bytes()).collect()),
                saved: Ok(saved),
                state,
                command: Some(of(format!(r"C:\Apps\{name}.exe --secret"))),
                bad: None,
                is_damaged: false,
                program: Program::Known {
                    path: of(format!(r"C:\Apps\{name}.exe")),
                    native: None,
                },
                is_passed: false,
            }),
            by_us: None,
            about: Shown::Reading,
            ask: None,
            place: Arc::new(of(r"HKCU\Run".into())),
        }
    }

    fn names(table: &Table) -> Vec<String> {
        let rows = table.rows().iter();
        rows.map(|r| r.row.item.name.shown()).collect()
    }

    fn three() -> Vec<Row> {
        vec![
            row(Origin::MachineRun, "beta", Is::On),
            row(Origin::UserRun, "Alpha", Is::Off),
            row(Origin::UserFolder, "gamma.lnk", Is::Unavailable(5)),
        ]
    }

    fn key(origin: Origin, name: &str) -> Key {
        Key::new(origin, &name.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn what_has_no_value_is_last_whatever_the_order() {
        let now = Instant::now();
        let mut table = Table::default();
        table.take(three(), false, now);
        assert_eq!(names(&table), ["Alpha", "beta", "gamma.lnk"]);
        table.sort_by(Name, now);
        assert_eq!(names(&table), ["gamma.lnk", "beta", "Alpha"]);
        table.sort_by(State, now);
        assert_eq!(names(&table), ["beta", "Alpha", "gamma.lnk"]);
        table.sort_by(State, now);
        assert_eq!(names(&table), ["Alpha", "beta", "gamma.lnk"]);
        table.sort_by(Scope, now);
        assert_eq!(names(&table), ["Alpha", "gamma.lnk", "beta"]);
    }

    /// Not to have been switched off is said only of what is on.
    #[test]
    fn since_when_it_is_off_is_not_said_when_nobody_knows_whether_it_is() {
        for state in [Is::Unsure, Is::Unavailable(5), Is::Managed] {
            let row = row(Origin::UserRun, "a", state);
            assert_eq!(cell(&row, Since), cell(&row, State), "{state:?}");
        }
        for (state, word) in [(Is::On, words::SINCE_NONE), (Is::Off, words::SINCE_OTHER)] {
            let row = row(Origin::UserRun, "a", state);
            assert_eq!(cell(&row, Since), vec![Part::Own(word.text())]);
        }
    }

    #[test]
    fn what_is_started_is_not_looked_through() {
        let now = Instant::now();
        let mut table = Table::default();
        table.take(three(), false, now);
        table.look_for(Query::new("secret", false), now);
        assert_eq!((table.count(), table.rows().len()), ((0, 3), 0));
        table.look_for(Query::new(r"apps\be", false), now);
        assert_eq!(names(&table), ["beta"]);
        table.look_for(None, now);
        assert_eq!(table.count(), (3, 3));
    }

    #[test]
    fn two_of_one_name_are_two() {
        let now = Instant::now();
        let mut table = Table::default();
        let same = |state| {
            vec![
                row(Origin::UserRun, "same", state),
                row(Origin::MachineRun, "same", Is::On),
            ]
        };
        table.take(same(Is::On), false, now);
        let machine = key(Origin::MachineRun, "same");
        assert!(table.press(&machine));
        table.take(same(Is::Off), false, now);
        assert_eq!(table.chosen_row().unwrap().item.key, machine);
        assert_eq!(table.chosen_row().unwrap().item.state, Is::On);
    }

    #[test]
    fn what_is_chosen_goes_with_it_and_never_to_another() {
        let mut now = Instant::now();
        let mut table = Table::default();
        table.take(three(), false, now);
        assert!(table.press(&key(Origin::MachineRun, "beta")));
        let without = || three().split_off(1);
        assert_eq!(table.take(without(), false, now), Some(Lost::Gone));
        assert_eq!(table.chosen(), None);
        now += LATE;
        assert_eq!(table.go(Go::First, now), Some(true));
        let looked = table.look_for(Query::new("gamma", false), now);
        assert_eq!(looked, Some(Lost::Unseen));
        assert_eq!(table.chosen(), None);
    }

    #[test]
    fn while_the_person_is_at_the_rows_they_stay_and_what_is_in_them_does_not() {
        let now = Instant::now();
        let mut table = Table::default();
        table.take(three(), false, now);
        let new = vec![
            row(Origin::UserRun, "Alpha", Is::On),
            row(Origin::UserRun, "aaa", Is::On),
            row(Origin::UserFolder, "gamma.lnk", Is::Off),
        ];
        table.take(new.clone(), true, now);
        assert_eq!(names(&table), ["Alpha", "beta", "gamma.lnk"]);
        assert_eq!(table.rows()[0].row.item.state, Is::On);
        assert!(table.rows()[1].is_gone);
        assert!(!table.press(&key(Origin::MachineRun, "beta")));
        assert_eq!(table.chosen(), None);
        table.take(new, false, now);
        assert_eq!(names(&table), ["aaa", "Alpha", "gamma.lnk"]);
    }

    #[test]
    fn a_key_right_after_the_rows_moved_is_for_what_was_there() {
        let start = Instant::now();
        let mut table = Table::default();
        table.take(three(), false, start);
        let now = start + LATE * 2;
        assert_eq!(table.go(Go::First, now), Some(true));
        let mut more = three();
        more.push(row(Origin::UserRun, "aaa", Is::On));
        table.take(more, false, now);
        table.go(Go::By(1), now + LATE / 2);
        assert_eq!(table.chosen(), Some(&key(Origin::MachineRun, "beta")));
    }

    #[test]
    fn a_thousand_take_no_time() {
        let all = || (0..1000).map(|n| row(Origin::UserRun, &format!("name {n}"), Is::On));
        let mut table = Table::default();
        let begin = Instant::now();
        table.take(all().collect(), false, begin);
        table.look_for(Query::new("99", false), begin);
        assert_eq!(table.rows().len(), 19);
        assert!(begin.elapsed() < Duration::from_millis(500));
    }
}

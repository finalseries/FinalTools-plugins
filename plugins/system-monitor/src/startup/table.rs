//! The rows of the page: what is in their cells, and where that puts them in the order. A row is known by the place and the
//! name of what it stands for, never by where it is (SM-REQ-708).

use std::cmp::Ordering;

use gpui::SharedString;

use super::hub::Row;
use super::item::{Bad, Locked, Program, State as Is};
use super::sys::lack_by;
use super::{Key, Origin};
use crate::listing::{self, Listable};
use crate::metrics::details::About;
use crate::metrics::outside::Outside;
use crate::metrics::program::Claims;
use crate::processes::field::{Cell, Part, State};
use crate::processes::search::Query;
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

pub type Table = listing::Table<Row>;

impl Default for Table {
    fn default() -> Table {
        Table::new(Name, false)
    }
}

impl Listable for Row {
    type Key = Key;
    type Field = Field;
    type Order = (usize, String);
    type Query = Query;
    type Group = ();

    fn key(&self) -> &Key {
        &self.item.key
    }

    fn order(&self, by: Field) -> Option<(usize, String)> {
        sorted(self, by)
    }

    fn settle(&self, other: &Row) -> Ordering {
        let name = sorted(self, Name).cmp(&sorted(other, Name));
        name.then_with(|| self.key().cmp(other.key()))
    }

    fn is_found(&self, query: &Query) -> bool {
        is_found(query, self)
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
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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
        table.take(three(), |_| false, false, now);
        assert_eq!(names(&table), ["Alpha", "beta", "gamma.lnk"]);
        table.sort(Name, true, now);
        assert_eq!(names(&table), ["gamma.lnk", "beta", "Alpha"]);
        table.sort(State, false, now);
        assert_eq!(names(&table), ["beta", "Alpha", "gamma.lnk"]);
        table.sort(State, true, now);
        assert_eq!(names(&table), ["Alpha", "beta", "gamma.lnk"]);
        table.sort(Scope, false, now);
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
        table.take(three(), |_| false, false, now);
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
        table.take(same(Is::On), |_| false, false, now);
        let machine = key(Origin::MachineRun, "same");
        assert!(table.press(&machine));
        table.take(same(Is::Off), |_| false, false, now);
        assert_eq!(table.chosen_row().unwrap().item.key, machine);
        assert_eq!(table.chosen_row().unwrap().item.state, Is::On);
    }

    #[test]
    fn a_thousand_take_no_time() {
        let all = || (0..1000).map(|n| row(Origin::UserRun, &format!("name {n}"), Is::On));
        let mut table = Table::default();
        let begin = Instant::now();
        table.take(all().collect(), |_| false, false, begin);
        table.look_for(Query::new("99", false), begin);
        assert_eq!(table.rows().len(), 19);
        assert!(begin.elapsed() < Duration::from_millis(500));
    }
}

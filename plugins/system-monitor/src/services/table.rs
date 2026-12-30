//! The rows of the page of services: what is in their cells, and where that puts them in the order.

use std::cmp::Ordering;
use std::sync::Arc;

use super::hub::Row;
use super::{Config, Is, Key, Start};
use crate::listing::{self, Listable};
use crate::metrics::details::About;
use crate::metrics::outside::Outside;
use crate::metrics::program::Claims;
use crate::processes::field::{Cell, Part, State as Lacking};
use crate::processes::search::Query as Text;
use crate::source::{Lack, Shown};
use crate::startup::item::Program;
use crate::words::{self, Word};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Display,
    Name,
    State,
    Start,
    Pid,
    Process,
    // Only of the one that is looked at closer.
    Trigger,
    About,
    Command,
    Path,
    Account,
    Kind,
    Description,
    Company,
    Version,
}

use Field::*;

pub const COLUMNS: [Field; 6] = [Display, Name, State, Start, Pid, Process];

/// All, in the order in which they are read of one (SM-REQ-805).
pub const ALL: [Field; 15] = [
    Display,
    Name,
    State,
    Start,
    Trigger,
    Pid,
    Process,
    Kind,
    About,
    Command,
    Path,
    Account,
    Description,
    Company,
    Version,
];

impl Field {
    pub const fn name(self) -> Word {
        match self {
            Display => words::SERVICE_DISPLAY,
            Name => words::SERVICE_NAME,
            State => words::SERVICE_STATE,
            Start => words::SERVICE_START,
            Pid => words::OF_PID,
            Process => words::OF_HOST,
            Trigger => words::SERVICE_TRIGGER,
            About => words::SERVICE_ABOUT,
            Command => words::SERVICE_COMMAND,
            Path => words::STARTUP_PATH,
            Account => words::SERVICE_ACCOUNT,
            Kind => words::SERVICE_KIND,
            Description => words::OF_DESCRIPTION,
            Company => words::OF_COMPANY,
            Version => words::VERSION,
        }
    }

    /// Its name among the controls, and in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Display => "display",
            Name => "name",
            State => "state",
            Start => "start",
            Pid => "pid",
            Process => "process",
            Trigger => "trigger",
            About => "about",
            Command => "command",
            Path => "path",
            Account => "account",
            Kind => "kind",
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
        matches!(
            self,
            Display | Name | Process | About | Command | Path | Account
        ) || self.is_claim()
    }

    /// Never in the clipboard (SM-REQ-837).
    pub fn is_private(self) -> bool {
        matches!(self, Command | Account)
    }
}

pub fn state(is: Is) -> Result<Word, u32> {
    Ok(match is {
        Is::Running => words::SERVICE_RUNNING,
        Is::Stopped => words::SERVICE_STOPPED,
        Is::Starting => words::SERVICE_STARTING,
        Is::Stopping => words::SERVICE_STOPPING,
        Is::Resuming => words::SERVICE_RESUMING,
        Is::Pausing => words::SERVICE_PAUSING,
        Is::Paused => words::SERVICE_PAUSED,
        Is::Odd(number) => return Err(number),
    })
}

/// What Windows does not have as far as is known, and what it said (SM-EDGE-803).
pub fn odd(number: u32, with_number: bool) -> Cell {
    let mut cell = vec![Part::State(Lacking::Unavailable(Lack::Unreasonable))];
    if with_number {
        let raw = words::RAW_VALUE.with(&[&number.to_string()]);
        cell.push(Part::Own(words::BESIDE.with(&[&raw])));
    }
    cell
}

fn config<T>(
    of: &Row,
    part: impl Fn(&Config) -> &Result<T, Lack>,
    cell: impl Fn(&T) -> Cell,
) -> Cell {
    vec![Part::State(match &of.config {
        Shown::Value(config) => match part(config) {
            Ok(value) => return cell(value),
            Err(lack) => Lacking::Unavailable(*lack),
        },
        Shown::Reading => Lacking::Reading,
        Shown::Unavailable(lack) => Lacking::Unavailable(*lack),
    })]
}

/// What the file says of itself, which is only looked at of the one that is looked at closer.
fn claim(row: &Row, about: &Shown<Arc<About>>, part: fn(&Claims) -> &Shown<Outside>) -> Cell {
    let is_known = |config: &Config| match &config.program {
        Ok(Program::Unsure) => Some(vec![Part::Own(words::UNSURE.text())]),
        Err(lack) => Some(vec![Part::State(Lacking::Unavailable(*lack))]),
        Ok(Program::Known { .. }) => None,
    };
    let about = match &row.config {
        Shown::Value(config) => match is_known(config) {
            Some(cell) => return cell,
            None => about,
        },
        Shown::Reading => return vec![Part::State(Lacking::Reading)],
        Shown::Unavailable(lack) => return vec![Part::State(Lacking::Unavailable(*lack))],
    };
    vec![match about {
        Shown::Value(about) => match &**about {
            self::About::Said(claims) => match part(claims) {
                Shown::Value(text) => Part::Outside(text.clone()),
                Shown::Reading => Part::State(Lacking::Reading),
                Shown::Unavailable(lack) => Part::State(Lacking::Unavailable(*lack)),
            },
            self::About::Left(left) => Part::State(Lacking::NotRead(*left)),
            self::About::Unavailable(lack) => Part::State(Lacking::Unavailable(*lack)),
        },
        Shown::Reading => Part::State(Lacking::Reading),
        Shown::Unavailable(lack) => Part::State(Lacking::Unavailable(*lack)),
    }]
}

/// `closer`: what its file says, of one that is looked at closer. Then there is room for more, too.
pub fn cell(row: &Row, field: Field, closer: Option<&Shown<Arc<About>>>) -> Cell {
    let is_closer = closer.is_some();
    let claim = |part| match closer {
        Some(about) => claim(row, about, part),
        None => vec![Part::State(Lacking::Reading)],
    };
    let own = |word: Word| vec![Part::Own(word.text())];
    let text = |of: &Outside| vec![Part::Outside(of.clone())];
    match field {
        // Without a name of that kind the other stands for it, and that is said (SM-EDGE-807).
        Display if row.of.display.is_empty() => {
            let mut cell = text(&row.of.name);
            cell.push(Part::Own(words::BESIDE.with(&[&words::NO_DISPLAY.text()])));
            cell
        }
        Display => text(&row.of.display),
        Name => text(&row.of.name),
        State => state(row.of.is).map_or_else(|number| odd(number, is_closer), own),
        Start => config(
            row,
            |c| &c.start,
            |start| match start {
                self::Start::Automatic => own(words::START_AUTOMATIC),
                self::Start::Late => own(words::START_LATE),
                self::Start::Manual => own(words::START_MANUAL),
                self::Start::Disabled => own(words::START_DISABLED),
                self::Start::Odd(number) => odd(*number, is_closer),
            },
        ),
        Trigger => config(
            row,
            |c| &c.has_trigger,
            |has| match has {
                true => own(words::HAS_TRIGGER),
                false => own(words::HAS_NO_TRIGGER),
            },
        ),
        Pid => row.of.host.pid_cell(),
        Process => row.of.host.name_cell(),
        About => config(row, |c| &c.description, text),
        Command => config(row, |c| &c.command, text),
        Account => config(row, |c| &c.account, text),
        Path => config(
            row,
            |c| &c.program,
            |program| match program {
                Program::Known { path, .. } => text(path),
                Program::Unsure => own(words::UNSURE),
            },
        ),
        Kind => own(match row.of.kind & 0x30 {
            0x10 => words::KIND_OWN,
            0x20 => words::KIND_SHARED,
            _ => words::KIND_EITHER,
        }),
        Description => claim(|c| &c.description),
        Company => claim(|c| &c.company),
        Version => claim(|c| &c.version),
    }
}

/// It may run although it is not started by itself (SM-REQ-804).
pub fn has_trigger(row: &Row) -> bool {
    matches!(&row.config, Shown::Value(config) if config.has_trigger == Ok(true))
}

/// What a service is called where nothing else says so.
pub fn name_of(of: &super::Service) -> &Outside {
    match of.display.is_empty() {
        true => &of.name,
        false => &of.display,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Only {
    #[default]
    All,
    Running,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub text: Option<Text>,
    pub only: Only,
}

impl Query {
    /// None when nothing is looked for.
    pub fn new(text: &str, only: Only) -> Option<Query> {
        let text = Text::new(text, false);
        (text.is_some() || only != Only::All).then_some(Query { text, only })
    }
}

fn is_in(text: &Text, row: &Row) -> bool {
    let of = &row.of;
    let is_named = text.is_in(&of.display) || text.is_in(&of.name);
    let process = of.host.name().is_some_and(|name| text.is_in(name));
    let config = match &row.config {
        Shown::Value(config) => {
            let path = match &config.program {
                Ok(Program::Known { path, .. }) => text.is_in(path),
                _ => false,
            };
            path || config.description.as_ref().is_ok_and(|d| text.is_in(d))
        }
        _ => false,
    };
    is_named || process || config || text.is_number(of.host.pid())
}

/// None of what has no value is before anything that has one.
fn order(row: &Row, by: Field) -> Option<(u64, String)> {
    let small = |of: &Outside| Some((0, of.shown().to_lowercase()));
    let own = |place: u64| Some((place, String::new()));
    match by {
        Name => small(&row.of.name),
        State => own(match row.of.is {
            Is::Running => 0,
            Is::Starting => 1,
            Is::Resuming => 2,
            Is::Pausing => 3,
            Is::Paused => 4,
            Is::Stopping => 5,
            Is::Stopped => 6,
            Is::Odd(_) => return None,
        }),
        Start => match row.config.as_ref().value()?.start.ok()? {
            self::Start::Automatic => own(0),
            self::Start::Late => own(1),
            self::Start::Manual => own(2),
            self::Start::Disabled => own(3),
            self::Start::Odd(_) => None,
        },
        Pid => own(row.of.host.pid()?.into()),
        Process => small(row.of.host.name()?),
        _ => small(name_of(&row.of)),
    }
}

pub type Table = listing::Table<Row>;

impl Listable for Row {
    type Key = Key;
    type Field = Field;
    type Order = (u64, String);
    type Query = Query;

    fn key(&self) -> &Key {
        &self.of.key
    }

    fn order(&self, by: Field) -> Option<(u64, String)> {
        order(self, by)
    }

    fn settle(&self, other: &Row) -> Ordering {
        self.of.key.cmp(&other.of.key)
    }

    fn is_found(&self, query: &Query) -> bool {
        let is_kind = match query.only {
            Only::All => true,
            Only::Running => self.of.is == Is::Running,
            Only::Stopped => self.of.is == Is::Stopped,
        };
        is_kind && query.text.as_ref().is_none_or(|text| is_in(text, self))
    }
}

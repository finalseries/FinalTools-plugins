//! What there is to see of a process, one thing at a time: what is in its cell, and where that puts it in the order.

use std::cmp::Ordering;
use std::sync::Arc;

use gpui::SharedString;

use super::Entry;
use crate::metrics::cards::Used;
use crate::metrics::details::{About, Integrity as Level};
use crate::metrics::identity::Identity;
use crate::metrics::outside::Outside;
use crate::metrics::program::Claims;
use crate::metrics::rate::{sum, Sum};
use crate::metrics::sys::card::Engine as For;
use crate::metrics::sys::file::Unread;
use crate::source::{Lack, Shown};
use crate::words::{self, Word};
use crate::{system, time};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Pid,
    Processor,
    Private,
    Moved,
    Traffic,
    Cards,
    Video,
    Engine,
    /// What it has of one card, by its place among them.
    OfCard(u8),
    Borrowed,
    Created,
    Parent,
    Path,
    Account,
    Integrity,
    Title,
    Threads,
    Description,
    Company,
    // Only of the one that is looked at closer.
    Version,
    Critical,
    Command,
}

use Field::*;

/// Of so many cards each can have a column of its own. The settings are the same on every computer, so there is an end to it;
/// what is used of any more is in the column of all cards.
pub const CARDS: usize = 4;

/// Those that may be columns, in their order. The command line is none of them (SM-REQ-406).
pub const COLUMNS: [Field; 23] = [
    Name,
    Pid,
    Processor,
    Private,
    Moved,
    Traffic,
    Cards,
    Video,
    Engine,
    OfCard(0),
    OfCard(1),
    OfCard(2),
    OfCard(3),
    Borrowed,
    Title,
    Path,
    Account,
    Parent,
    Created,
    Threads,
    Description,
    Company,
    Integrity,
];

/// All, in the order in which they are read of one process (SM-REQ-309).
pub const ALL: [Field; 26] = [
    Name,
    Pid,
    Created,
    Processor,
    Private,
    Moved,
    Traffic,
    Cards,
    OfCard(0),
    OfCard(1),
    OfCard(2),
    OfCard(3),
    Engine,
    Video,
    Borrowed,
    Threads,
    Path,
    Command,
    Parent,
    Title,
    Account,
    Integrity,
    Critical,
    Description,
    Company,
    Version,
];

impl Field {
    pub const fn name(self) -> Word {
        match self {
            Name => words::OF_NAME,
            Pid => words::OF_PID,
            Processor => words::OF_PROCESSOR,
            Private => words::OF_PRIVATE,
            Moved => words::MOVED,
            Traffic => words::OF_TRAFFIC,
            Cards => words::OF_CARDS,
            Video => words::OF_VIDEO,
            Engine => words::OF_ENGINE,
            OfCard(0) => words::OF_CARD_0,
            OfCard(1) => words::OF_CARD_1,
            OfCard(2) => words::OF_CARD_2,
            OfCard(_) => words::OF_CARD_3,
            Borrowed => words::OF_BORROWED,
            Created => words::OF_CREATED,
            Parent => words::OF_PARENT,
            Path => words::OF_PATH,
            Account => words::OF_ACCOUNT,
            Integrity => words::OF_INTEGRITY,
            Title => words::OF_TITLE,
            Threads => words::OF_THREADS,
            Description => words::OF_DESCRIPTION,
            Company => words::OF_COMPANY,
            Version => words::VERSION,
            Critical => words::OF_CRITICAL,
            Command => words::OF_COMMAND,
        }
    }

    /// Above its column, where there is little room.
    pub fn title(self) -> Word {
        match self {
            Pid => words::OF_PID_SHORT,
            Private => words::MEMORY,
            other => other.name(),
        }
    }

    /// What there is to know about its values, for whoever does not.
    pub fn what(self) -> Option<Word> {
        Some(match self {
            Processor => words::PROCESSOR_WHAT,
            Private => words::PRIVATE_WHAT,
            Moved => words::MOVED_WHAT,
            Traffic => words::OF_TRAFFIC_WHAT,
            Cards => words::OF_CARDS_WHAT,
            Video => words::OF_VIDEO_WHAT,
            Engine => words::OF_ENGINE_WHAT,
            OfCard(_) => words::CARD_WHAT,
            Borrowed => words::OF_BORROWED_WHAT,
            Description | Company | Version => words::CLAIMS_WHAT,
            Command => words::COMMAND_WHAT,
            _ => return None,
        })
    }

    /// Its name in files and among the controls.
    pub fn key(self) -> &'static str {
        match self {
            Name => "name",
            Pid => "pid",
            Processor => "processor",
            Private => "memory",
            Moved => "moved",
            Traffic => "network",
            Cards => "cards",
            Video => "video",
            Engine => "engine",
            OfCard(0) => "card0",
            OfCard(1) => "card1",
            OfCard(2) => "card2",
            OfCard(_) => "card3",
            Borrowed => "shared",
            Created => "created",
            Parent => "parent",
            Path => "path",
            Account => "account",
            Integrity => "integrity",
            Title => "title",
            Threads => "threads",
            Description => "description",
            Company => "company",
            Version => "version",
            Critical => "critical",
            Command => "command",
        }
    }

    /// The largest comes first when it is chosen (SM-REQ-409).
    pub fn is_number(self) -> bool {
        matches!(
            self,
            Pid | Processor
                | Private
                | Moved
                | Traffic
                | Cards
                | Video
                | OfCard(_)
                | Borrowed
                | Created
                | Threads
                | Integrity
        )
    }

    /// Never in the clipboard with the rest (SM-REQ-435).
    pub fn is_private(self) -> bool {
        matches!(self, Command | Account | Title)
    }

    /// What it is changes as long as the process runs, and there is none of it afterwards (SM-REQ-422).
    pub fn is_of_now(self) -> bool {
        matches!(self, Threads | Title | Engine) || self.is_measured()
    }

    /// How much it is of something, from nothing on.
    pub fn is_measured(self) -> bool {
        matches!(
            self,
            Processor | Private | Moved | Traffic | Cards | Video | OfCard(_) | Borrowed
        )
    }

    /// Only of use where there are several cards.
    pub fn is_of_one_card(self) -> bool {
        matches!(self, OfCard(_))
    }

    /// What another program says, and not this one.
    pub fn is_of_others(self) -> bool {
        matches!(
            self,
            Name | Parent | Path | Account | Title | Description | Company | Version | Command
        )
    }
}

/// Something this program says in the place of a value (SM-REQ-322, 334).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Reading,
    Unavailable(Lack),
    NotRead(Unread),
    Ended,
    NoParent,
    /// Of groups, which have no such thing.
    None,
    /// The same of anything else.
    NotApplicable,
    /// Of a service: it is stopped.
    NotRunning,
    /// Windows gives no process for it.
    NoProcess,
    /// It has a number, and which process that is cannot be told.
    Unsure,
    /// Of a service that is not there any more.
    Removed,
    /// A device that was unplugged, or is not connected any more.
    Gone,
    /// Of the sum of the network: there is nothing to add.
    NoHardware,
}

impl State {
    /// As short as it is in a list, and in the clipboard.
    pub fn text(self) -> SharedString {
        match self {
            State::Reading => words::READING.text(),
            State::Unavailable(_) => words::UNAVAILABLE.text(),
            State::NotRead(_) => words::NOT_READ.text(),
            State::Ended => words::ENDED.text(),
            State::NoParent => words::NO_PARENT.text(),
            State::None | State::NotApplicable => words::NOT_OF_GROUPS.text(),
            State::NotRunning => words::NOT_RUNNING.text(),
            State::NoProcess => words::NO_PROCESS.text(),
            State::Unsure => words::UNSURE_PROCESS.text(),
            State::Removed => words::SERVICE_GONE.text(),
            State::Gone => words::DEVICE_GONE.text(),
            State::NoHardware => words::NO_HARDWARE.text(),
        }
    }

    /// With the reason.
    pub fn whole(self) -> SharedString {
        match self {
            State::Reading => words::READING_WHY.text(),
            State::Unavailable(lack) => words::UNAVAILABLE_WHY.with(&[&why(lack).text()]),
            State::NotRead(left) => {
                let why = match left {
                    Unread::Network => words::LEFT_NETWORK,
                    Unread::Asleep => words::LACK_ASLEEP,
                    Unread::SleepUnknown => words::LACK_SLEEP_UNKNOWN,
                    Unread::NotHere => words::LEFT_NOT_HERE,
                };
                words::NOT_READ_WHY.with(&[&why.text()])
            }
            other => other.text(),
        }
    }
}

pub fn why(lack: Lack) -> Word {
    match lack {
        Lack::Administrator => words::LACK_ADMINISTRATOR,
        Lack::Denied => words::LACK_DENIED,
        Lack::NoAnswer => words::NO_ANSWER,
        Lack::Asleep => words::LACK_ASLEEP,
        Lack::SleepUnknown => words::LACK_SLEEP_UNKNOWN,
        Lack::Unused => words::LACK_UNUSED,
        Lack::NotProvided => words::LACK_NOT_PROVIDED,
        Lack::NotInstalled => words::LACK_NOT_INSTALLED,
        Lack::Withheld => words::LACK_WITHHELD,
        Lack::Unreasonable => words::LACK_UNREASONABLE,
        Lack::Unknown => words::LACK_UNKNOWN,
    }
}

/// What is in a cell, one after the other. Who says it is kept apart: this program, or another (SM-REQ-338).
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Own(SharedString),
    Outside(Outside),
    State(State),
    /// So many members of a group are not in what is before it.
    Missing(usize),
    /// This program's own, of less weight than what is beside it.
    Small(SharedString),
    /// The same where there is no room for it: it is there for the pointer, a screen reader and the clipboard.
    Unseen(SharedString),
    /// So many are in it, behind its name.
    Members(usize),
}

/// The same wherever there is room for it.
pub fn missing(count: usize) -> SharedString {
    let missing = words::MISSING.with(&[&count.to_string()]);
    words::BESIDE.with(&[&missing])
}

pub fn members(count: usize) -> SharedString {
    words::BESIDE.with(&[&words::MEMBERS.with(&[&count.to_string()])])
}

pub type Cell = Vec<Part>;

fn outside(of: Shown<&Outside>) -> Cell {
    vec![match of {
        Shown::Value(text) => Part::Outside(text.clone()),
        Shown::Reading => Part::State(State::Reading),
        Shown::Unavailable(lack) => Part::State(State::Unavailable(lack)),
    }]
}

fn own<T>(of: Shown<T>, text: impl FnOnce(T) -> SharedString) -> Cell {
    vec![match of {
        Shown::Value(value) => Part::Own(text(value)),
        Shown::Reading => Part::State(State::Reading),
        Shown::Unavailable(lack) => Part::State(State::Unavailable(lack)),
    }]
}

/// Of the whole computer. What is there and too little to be shown is not 0.
pub fn percent(share: f64) -> SharedString {
    match rounded(share) {
        Tenths::None => "0%".into(),
        Tenths::Less => "<0.1%".into(),
        Tenths::Of(n) => format!("{}.{}%", n / 10, n % 10).into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tenths {
    None,
    Less,
    Of(u32),
}

/// By what is shown, so that two that look the same stay where they are from one update to the next (SM-REQ-411).
fn rounded(share: f64) -> Tenths {
    match (share * 1000.).round() as u32 {
        0 if share <= 0. => Tenths::None,
        0 => Tenths::Less,
        n => Tenths::Of(n),
    }
}

/// As Windows counts them: 1 KB is 1024 B.
pub fn bytes(count: f64) -> String {
    let mut count = count.max(0.);
    if count < 1023.5 {
        return format!("{count:.0} B");
    }
    for unit in ["KB", "MB", "GB"] {
        count /= 1024.;
        if count < 1023.5 {
            return short(count, unit);
        }
    }
    short(count / 1024., "TB")
}

/// Of a number that is long already nobody needs the tenths.
fn short(count: f64, unit: &str) -> String {
    match count < 99.95 {
        true => format!("{count:.1} {unit}"),
        false => format!("{count:.0} {unit}"),
    }
}

pub fn a_second(count: f64) -> SharedString {
    format!("{}/s", bytes(count)).into()
}

pub fn created(of: &Entry) -> Shown<SharedString> {
    created_at(of.id())
}

/// When it began, with the date and to the second.
pub fn created_at(of: &Identity) -> Shown<SharedString> {
    // From 1601 to 1970, in tenths of microseconds.
    const EPOCH: i64 = 116_444_736_000_000_000;
    let created = of.created.ok_or(Lack::Unknown);
    let text = |created: u64| {
        let since = (created as i64).saturating_sub(EPOCH) / 10_000;
        time::text(system::local(since)).into()
    };
    created.map(text).into()
}

fn integrity(of: Level) -> Word {
    match of {
        Level::Untrusted => words::INTEGRITY_UNTRUSTED,
        Level::Low => words::INTEGRITY_LOW,
        Level::Medium => words::INTEGRITY_MEDIUM,
        Level::High => words::INTEGRITY_HIGH,
        Level::System => words::INTEGRITY_SYSTEM,
        Level::Protected => words::INTEGRITY_PROTECTED,
    }
}

/// How much of the busiest card, and which one that is, where there are several (SM-REQ-319).
fn of_cards(used: Shown<(f64, usize)>, cards: usize) -> Cell {
    let mut cell = own(used, |(share, _)| percent(share));
    if let (Shown::Value((share, card)), true) = (used, cards > 1) {
        if share > 0. {
            let which = words::SPACED.with(&[&card_name(card)]);
            cell.push(Part::Unseen(which));
        }
    }
    cell
}

/// They are counted as Windows' own task manager does it.
pub fn card_name(card: usize) -> SharedString {
    words::CARD_NUMBER.with(&[&card.to_string()])
}

pub fn engine_name(of: For) -> Word {
    match of {
        For::Draw => words::ENGINE_DRAW,
        For::Copy => words::ENGINE_COPY,
        For::Encode => words::ENGINE_ENCODE,
        For::Decode => words::ENGINE_DECODE,
        For::Other => words::ENGINE_OTHER,
    }
}

/// What it has the busiest card do.
fn of_engine(of: Shown<Option<(usize, For)>>, cards: usize) -> Cell {
    own(of, |of| match of {
        None => words::ENGINE_NONE.text(),
        Some((card, engine)) => {
            let engine = engine_name(engine).text();
            match cards > 1 {
                true => words::ON_CARD.with(&[&card_name(card), &engine]),
                false => engine,
            }
        }
    })
}

/// With how many of its parts are not in it (SM-REQ-326).
fn with_missing(mut cell: Cell, missing: usize) -> Cell {
    let is_known = !cell.iter().any(|p| matches!(p, Part::State(_)));
    if missing > 0 && is_known {
        cell.push(Part::Missing(missing));
    }
    cell
}

fn size(of: Sum) -> Cell {
    with_missing(own(of.sum, |n| bytes(n).into()), of.missing)
}

fn claim(of: &Shown<Arc<About>>, part: fn(&Claims) -> &Shown<Outside>) -> Cell {
    match of {
        Shown::Value(about) => match &**about {
            About::Said(claims) => outside(part(claims).as_ref()),
            About::Left(left) => vec![Part::State(State::NotRead(*left))],
            About::Unavailable(lack) => vec![Part::State(State::Unavailable(*lack))],
        },
        Shown::Reading => vec![Part::State(State::Reading)],
        Shown::Unavailable(lack) => vec![Part::State(State::Unavailable(*lack))],
    }
}

/// What is in the cell of a process.
pub fn cell(of: &Entry, field: Field, cards: usize, has_ended: bool) -> Cell {
    if has_ended && field.is_of_now() {
        return vec![Part::State(State::Ended)];
    }
    let number = |n: u32| n.to_string().into();
    match field {
        Name => outside(Shown::Value(&of.of.name)),
        Pid => vec![Part::Own(number(of.id().pid))],
        Processor => own(of.of.processor, percent),
        Private => own(of.private, |n| bytes(n as f64).into()),
        Moved => own(of.of.moved, a_second),
        Traffic => own(of.traffic, a_second),
        Cards => of_cards(of.cards.and_then(|used| used.most), cards),
        Video => size(of.held),
        Engine => of_engine(of.engine(), cards),
        OfCard(n) => own(of.of_card(n), percent),
        Borrowed => size(of.borrowed),
        Created => own(created(of), |text| text),
        Parent => match &of.parent {
            Some((id, name)) => vec![
                Part::Outside(name.as_ref().clone()),
                Part::Own(words::NUMBER_IS.with(&[&id.pid.to_string()])),
            ],
            None => vec![Part::State(State::NoParent)],
        },
        Path => outside(of.text(|d| &d.path)),
        Command => outside(of.text(|d| &d.command)),
        Account => outside(of.text(|d| &d.account)),
        Integrity => own(of.integrity(), |of| integrity(of).text()),
        Title => outside(of.of.title.as_ref()),
        Threads => own(of.threads, number),
        Critical => {
            let is = of.details.as_ref().and_then(|d| d.critical);
            let is = match is {
                Shown::Value(true) => words::YES,
                Shown::Value(false) => words::NO,
                Shown::Reading => return vec![Part::State(State::Reading)],
                Shown::Unavailable(lack) => {
                    // That it cannot be told is the answer (SM-REQ-307), and why is said beside it.
                    return vec![
                        Part::Own(words::UNSURE.text()),
                        Part::State(State::Unavailable(lack)),
                    ];
                }
            };
            vec![Part::Own(is.text())]
        }
        Description => claim(&of.about, |c| &c.description),
        Company => claim(&of.about, |c| &c.company),
        Version => claim(&of.about, |c| &c.version),
    }
}

/// The processes of one path, and what they have together.
#[derive(Debug)]
pub struct Group {
    pub program: Arc<[u16]>,
    /// By their numbers.
    pub members: Vec<Arc<Entry>>,
    processor: Sum,
    private: Sum,
    moved: Sum,
    traffic: Sum,
    cards: Used,
    /// The highest of each card.
    each: Vec<Used>,
    held: Sum,
    borrowed: Sum,
    /// Of the one that has the most of a card.
    engine: Shown<Option<(usize, For)>>,
}

/// The highest of them, which of them has it, and how many say nothing.
fn highest<T: Copy>(of: impl Iterator<Item = Shown<(f64, T)>> + Clone) -> (Shown<(f64, T)>, usize) {
    let shares = sum(of.clone().map(|one| one.map(|(share, _)| share)));
    let most = of.filter_map(Shown::value);
    let most = most.reduce(|a, b| if b.0 > a.0 { b } else { a });
    let most = match (most, shares.sum) {
        (Some(most), _) => Shown::Value(most),
        (None, Shown::Reading) => Shown::Reading,
        (None, Shown::Unavailable(lack)) => Shown::Unavailable(lack),
        (None, Shown::Value(_)) => Shown::Unavailable(Lack::Unknown),
    };
    (most, shares.missing)
}

/// What the members have together of something that may be missing in some of them already.
fn together(of: impl Iterator<Item = Sum> + Clone) -> Sum {
    let all = sum(of.clone().map(|one| one.sum));
    let missing = of.filter(|one| one.missing > 0 || one.sum.value().is_none());
    Sum {
        sum: all.sum,
        missing: missing.count(),
    }
}

impl Group {
    pub fn new(program: Arc<[u16]>, mut members: Vec<Arc<Entry>>) -> Group {
        members.sort_by_key(|m| m.id().pid);
        let add = |of: fn(&Entry) -> Shown<f64>| sum(members.iter().map(|m| of(m)));
        let most = |m: &Arc<Entry>| m.cards.and_then(|used| used.most);
        let busiest = members
            .iter()
            .map(|m| most(m).map(|(share, card)| (share, (card, m.engine().value().flatten()))));
        let (of_all, missing) = highest(busiest);
        let count = members.iter().map(|m| m.had.len()).max().unwrap_or(0);
        let each = (0..count).map(|n| {
            let (most, missing) =
                highest(members.iter().map(|m| m.of_card(n as u8).map(|s| (s, n))));
            Used { most, missing }
        });
        Group {
            processor: add(|m| m.of.processor),
            private: add(|m| m.private.map(|n| n as f64)),
            moved: add(|m| m.of.moved),
            traffic: add(|m| m.traffic),
            cards: Used {
                most: of_all.map(|(share, (card, _))| (share, card)),
                missing,
            },
            each: each.collect(),
            held: together(members.iter().map(|m| m.held)),
            borrowed: together(members.iter().map(|m| m.borrowed)),
            engine: of_all.map(|(_, (_, engine))| engine),
            program,
            members,
        }
    }

    pub fn name(&self) -> &Outside {
        &self.members[0].of.name
    }

    fn of_card(&self, n: u8) -> Used {
        self.each.get(usize::from(n)).copied().unwrap_or(Used {
            most: Shown::Unavailable(Lack::NotProvided),
            missing: 0,
        })
    }

    fn sum_of(&self, field: Field) -> Shown<f64> {
        match field {
            Processor => self.processor.sum,
            Private => self.private.sum,
            Moved => self.moved.sum,
            Traffic => self.traffic.sum,
            Video => self.held.sum,
            Borrowed => self.borrowed.sum,
            OfCard(n) => self.of_card(n).most.map(|(share, _)| share),
            _ => self.cards.most.map(|(share, _)| share),
        }
    }
}

/// What is between a part and the one before it, where all of a cell is one text: a state after an answer says why.
pub fn before(cell: &Cell, n: usize) -> SharedString {
    match (n.checked_sub(1).map(|n| &cell[n]), &cell[n]) {
        // Not after the name of what it is the state of. One language: the colon of either is looked for.
        (Some(Part::Own(text)), Part::State(_)) if !text.ends_with([' ', '\u{ff1a}']) => {
            words::AND.text()
        }
        _ => SharedString::default(),
    }
}

/// What is in the cell of a group: what its members have together, and how many of them are not in it (SM-REQ-403).
pub fn cell_of_group(of: &Group, field: Field, cards: usize, has_ended: bool) -> Cell {
    if has_ended && field.is_of_now() {
        return vec![Part::State(State::Ended)];
    }
    match field {
        Name => vec![
            Part::Outside(of.name().clone()),
            Part::Members(of.members.len()),
        ],
        Path => outside(of.members[0].text(|d| &d.path)),
        Processor => with_missing(own(of.processor.sum, percent), of.processor.missing),
        Private => with_missing(own(of.private.sum, |n| bytes(n).into()), of.private.missing),
        Moved => with_missing(own(of.moved.sum, a_second), of.moved.missing),
        Traffic => with_missing(own(of.traffic.sum, a_second), of.traffic.missing),
        Cards => highest_of(of_cards(of.cards.most, cards), of.cards.missing),
        Video => size(of.held),
        Engine => of_engine(of.engine, cards),
        OfCard(n) => {
            let used = of.of_card(n);
            highest_of(own(used.most, |(share, _)| percent(share)), used.missing)
        }
        Borrowed => size(of.borrowed),
        _ => vec![Part::State(State::None)],
    }
}

/// It is said that this is no sum (SM-REQ-403).
fn highest_of(mut cell: Cell, missing: usize) -> Cell {
    if matches!(&cell[0], Part::Own(text) if *text != percent(0.)) {
        cell.insert(0, Part::Small(words::HIGHEST.text()));
    }
    with_missing(cell, missing)
}

/// How much that is, for what is drawn beside it. None where there is no such number.
pub fn amount(of: &Entry, field: Field) -> Option<f64> {
    let number = match field {
        Processor => of.of.processor,
        Private => of.private.map(|n| n as f64),
        Moved => of.of.moved,
        Traffic => of.traffic,
        Cards => of.cards.and_then(|used| used.most).map(|(share, _)| share),
        Video => of.held.sum,
        OfCard(n) => of.of_card(n),
        Borrowed => of.borrowed.sum,
        _ => return None,
    };
    number.value()
}

pub fn amount_of_group(of: &Group, field: Field) -> Option<f64> {
    field.is_measured().then(|| of.sum_of(field).value())?
}

/// By what a row is before another one.
#[derive(Clone, Debug)]
pub struct Place {
    by: Shown<By>,
    /// Of a group the lowest.
    pid: u32,
    created: Option<u64>,
}

#[derive(Clone, Debug)]
enum By {
    Whole(u64),
    Number(f64),
    Share(Tenths),
    Text(String),
}

impl By {
    fn cmp(&self, other: &By) -> Ordering {
        match (self, other) {
            (By::Whole(a), By::Whole(b)) => a.cmp(b),
            (By::Number(a), By::Number(b)) => a.total_cmp(b),
            (By::Share(a), By::Share(b)) => a.cmp(b),
            (By::Text(a), By::Text(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

fn text(of: Shown<&Outside>) -> Shown<By> {
    of.map(|text| By::Text(text.shown().to_lowercase()))
}

impl Place {
    pub fn of(of: &Entry, field: Field) -> Place {
        let known = |by| Shown::Value(by);
        let by = match field {
            Name => text(Shown::Value(of.title().0)),
            Pid => known(By::Whole(of.id().pid.into())),
            Processor => of.of.processor.map(|n| By::Share(rounded(n))),
            Private => of.private.map(|n| By::Number(n as f64)),
            Moved => of.of.moved.map(By::Number),
            Traffic => of.traffic.map(By::Number),
            Cards => {
                let used = of.cards.and_then(|used| used.most);
                used.map(|(share, _)| By::Share(rounded(share)))
            }
            Video => of.held.sum.map(By::Number),
            OfCard(n) => of.of_card(n).map(|share| By::Share(rounded(share))),
            Borrowed => of.borrowed.sum.map(By::Number),
            // By what is there to be read, and those without any are the last.
            Engine => of.engine().and_then(|used| match used {
                Some((card, engine)) => {
                    let name = engine_name(engine).text();
                    known(By::Text(format!("{card} {name}")))
                }
                None => Shown::Unavailable(Lack::Unused),
            }),
            Created => Shown::from(of.id().created.ok_or(Lack::Unknown)).map(By::Whole),
            Parent => match &of.parent {
                Some((_, name)) => text(Shown::Value(name)),
                None => Shown::Unavailable(Lack::Unknown),
            },
            Path => text(of.text(|d| &d.path)),
            Account => text(of.text(|d| &d.account)),
            Integrity => of.integrity().map(|of| By::Whole(of as u64)),
            Title => text(of.of.title.as_ref()),
            Threads => of.threads.map(|n| By::Whole(n.into())),
            Description | Company | Version | Critical | Command => {
                match cell(of, field, 0, false).first() {
                    Some(Part::Outside(of)) => text(Shown::Value(of)),
                    _ => Shown::Unavailable(Lack::Unknown),
                }
            }
        };
        Place {
            by,
            pid: of.id().pid,
            created: of.id().created,
        }
    }

    /// Where a group has nothing of its own there, the member stands for it that is first in that order (SM-REQ-412).
    pub fn of_group(of: &Group, field: Field, falling: bool) -> Place {
        let first = of.members[0].id();
        let by = if field.is_measured() {
            of.sum_of(field).map(|n| match field {
                Processor | Cards | OfCard(_) => By::Share(rounded(n)),
                _ => By::Number(n),
            })
        } else {
            let places = of.members.iter().map(|m| Place::of(m, field));
            let best = places.min_by(|a, b| a.cmp(b, falling));
            best.expect("a group has members").by
        };
        Place {
            by,
            pid: first.pid,
            created: first.created,
        }
    }

    pub fn cmp(&self, other: &Place, falling: bool) -> Ordering {
        crate::metrics::rate::order(&self.by, &other.by, falling, By::cmp)
            .then_with(|| self.pid.cmp(&other.pid))
            .then_with(|| self.created.cmp(&other.created))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{details, entry, outside as text_of};
    use super::*;

    fn said(cell: Cell) -> String {
        let part = |part: Part| match part {
            Part::Own(text) => text.to_string(),
            Part::Missing(count) => missing(count).to_string(),
            Part::Outside(text) => text.shown(),
            Part::State(state) => format!("<{}>", state.text()),
            Part::Small(text) | Part::Unseen(text) => text.to_string(),
            Part::Members(count) => members(count).to_string(),
        };
        cell.into_iter().map(part).collect()
    }

    #[test]
    fn a_little_is_not_nothing_and_numbers_are_short() {
        let all = [0., 0.0001, 0.0005, 0.0123, 0.9999, 1.];
        let all: Vec<_> = all.map(|n| percent(n).to_string()).into();
        assert_eq!(all, ["0%", "<0.1%", "0.1%", "1.2%", "100.0%", "100.0%"]);
        let all = [0., 1023., 1024., 1_047_552., 1048576. * 1.25, 5e12];
        let all: Vec<_> = all.map(bytes).into();
        assert_eq!(
            all,
            ["0 B", "1023 B", "1.0 KB", "1023 KB", "1.2 MB", "4.5 TB"]
        );
    }

    #[test]
    fn a_group_says_what_is_missing_in_its_sums() {
        let mut members = [4, 2, 3].map(|n| entry(n, "a.exe", 0));
        members[0].private = Shown::Unavailable(Lack::Denied);
        for (n, member) in members.iter_mut().enumerate() {
            member.of.processor = Shown::Value(0.1);
            member.of.moved = Shown::Reading;
            member.cards = Shown::Value(Used {
                most: Shown::Value((n as f64 / 10., n)),
                missing: 0,
            });
        }
        let group = Group::new([1, 2].into(), members.map(Arc::new).into());
        let of = |field| said(cell_of_group(&group, field, 3, false));
        assert_eq!(of(Name), "a.exe（3 个进程）");
        assert_eq!(of(Processor), "30.0%");
        assert_eq!(of(Private), "5.0 MB（有 1 项没有计入）");
        assert_eq!(of(Moved), "<读取中>");
        assert_eq!(of(Cards), "最高 20.0% GPU 2");
        assert_eq!(of(Pid), "<不适用>");
        assert_eq!(said(cell_of_group(&group, Cards, 3, true)), "<已结束>");
    }

    #[test]
    fn what_has_no_value_is_last_either_way_and_0_is_not() {
        let mut all = [5, 4, 3, 2, 1].map(|n| entry(n, "a.exe", 0));
        all[0].of.processor = Shown::Value(0.);
        all[1].of.processor = Shown::Unavailable(Lack::Denied);
        all[2].of.processor = Shown::Value(0.50001);
        all[3].of.processor = Shown::Reading;
        all[4].of.processor = Shown::Value(0.5);
        let sorted = |falling: bool| {
            let mut places = all.each_ref().map(|e| Place::of(e, Processor));
            places.sort_by(|a, b| a.cmp(b, falling));
            places.map(|p| p.pid)
        };
        assert_eq!(sorted(true), [1, 3, 5, 2, 4]);
        assert_eq!(sorted(false), [5, 1, 3, 2, 4]);
    }

    #[test]
    fn a_group_is_where_its_first_member_would_be() {
        let mut members = [2, 7].map(|n| entry(n, "a.exe", 0));
        details(&mut members[0], |d| {
            d.account = Shown::Unavailable(Lack::Denied)
        });
        details(&mut members[1], |d| {
            d.account = Shown::Value(text_of("Mia"))
        });
        let group = Group::new([1].into(), members.map(Arc::new).into());
        let mut other = entry(5, "b.exe", 0);
        details(&mut other, |d| d.account = Shown::Value(text_of("lea")));
        for (field, falling, is) in [
            (Pid, true, Ordering::Less),
            (Pid, false, Ordering::Less),
            (Account, true, Ordering::Less),
            (Account, false, Ordering::Greater),
            (Name, false, Ordering::Less),
        ] {
            let own = Place::of_group(&group, field, falling);
            let is_now = own.cmp(&Place::of(&other, field), falling);
            assert_eq!(is_now, is, "{field:?} {falling}");
        }
    }

    #[test]
    fn every_column_is_there_once_and_the_command_line_is_none() {
        assert!(!COLUMNS.contains(&Command));
        for (n, field) in ALL.iter().enumerate() {
            assert!(!ALL[..n].contains(field));
            let has_ended = cell(&entry(1, "a", 0), *field, 0, true);
            let is_gone = has_ended == [Part::State(State::Ended)];
            assert_eq!(is_gone, field.is_of_now(), "{field:?}");
        }
        assert!(COLUMNS.iter().all(|c| ALL.contains(c)));
    }
}

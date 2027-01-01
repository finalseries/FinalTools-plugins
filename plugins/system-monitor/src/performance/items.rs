//! One thing that can be chosen on the page, and what it is called.

use std::ops::Deref;
use std::time::Instant;

use gpui::SharedString;
use lang::Lang;

use super::series::{Series, Why};
use crate::metrics::outside::Outside;
use crate::metrics::sys::card::Engine;
use crate::metrics::sys::plug::Plugged;
use crate::processes::field::{Cell, Part, State};
use crate::source::Read;
use crate::words::{self, Word};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Processors,
    Memory,
    Disk,
    Network,
    Card,
    Battery,
}

/// What makes it the same one. It is never the name (SM-REQ-633, SM-EDGE-602).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Processors,
    Memory,
    Disk(Plugged),
    /// Of all interfaces that are hardware.
    Total,
    /// And whether it is hardware.
    Network((u64, u128), bool),
    Card(Plugged),
    Battery,
}

/// Where a value is on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The one that says the most, in large.
    First,
    /// Beside it.
    Main,
    /// On the button that shows the curve of it.
    Engine(Engine),
    /// Below, with what never changes.
    Rest,
}

/// What an item is called on this page: what it is and which of them, in a few words, and then as its maker calls it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub title: Cell,
    pub side: Option<SharedString>,
    pub model: Cell,
}

/// One value and what it is of.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub name: SharedString,
    pub cell: Cell,
    /// What there is to know about it.
    pub what: Option<Word>,
    /// It is the same as long as the device is there, and is still known of one that is gone.
    stays: bool,
    pub place: Place,
}

/// All that is said of an item, in one language. An [`Item`] has that of the one that is shown.
#[derive(Clone)]
pub struct Told {
    pub face: Face,
    /// What the list says of it.
    pub main: Cell,
    pub facts: Vec<Fact>,
}

/// Which of two that is.
pub(super) fn language() -> usize {
    match lang::current() {
        Lang::Zh => 0,
        Lang::En => 1,
    }
}

#[derive(Clone)]
pub struct Item {
    pub id: u32,
    pub key: Key,
    /// As it says it is called.
    pub name: Option<Outside>,
    /// Which one of that name it was. 0 while its name is not known, or if it is this program's.
    pub number: u32,
    pub gone: Option<Instant>,
    /// In each language: what is stopped is read no more, and nor is what is gone.
    pub(super) told: [Told; 2],
    /// Of a card: how much memory of its own and of the computer's there is for it at most, in bytes.
    pub most: [Option<f64>; 2],
    /// And its place among the cards, by which it is numbered.
    pub card: Option<usize>,
    /// What its engines are for, as it said when it last answered: what is kept of them can be seen all the same.
    pub engines: Vec<Engine>,
    /// Of each line, why there is no value now.
    pub now: Vec<Option<Why>>,
    pub series: Series,
    /// The last reading that is in the series.
    pub noted: Option<Instant>,
}

impl Class {
    pub const ALL: [Class; 6] = [
        Class::Processors,
        Class::Memory,
        Class::Disk,
        Class::Network,
        Class::Card,
        Class::Battery,
    ];

    pub fn name(self) -> Word {
        match self {
            Class::Processors => words::PROCESSOR,
            Class::Memory => words::MEMORY,
            Class::Disk => words::DISK,
            Class::Network => words::NETWORK,
            Class::Card => words::CARD,
            Class::Battery => words::BATTERY,
        }
    }

    /// Of an item without a name of its own.
    pub fn name_of_one(self, key: &Key) -> Word {
        match key {
            Key::Total => words::NETWORK_TOTAL,
            _ => self.name(),
        }
    }

    /// There may be several, or none.
    pub fn has_title(self) -> bool {
        !matches!(self, Class::Processors | Class::Memory)
    }

    /// Where the state of its list is.
    pub(super) fn list(self) -> Option<usize> {
        match self {
            Class::Disk => Some(0),
            Class::Network => Some(1),
            Class::Card => Some(2),
            Class::Battery => Some(3),
            _ => None,
        }
    }

    pub(super) fn none(self) -> Option<Word> {
        match self {
            Class::Disk => Some(words::NO_DISK),
            Class::Network => Some(words::NO_NETWORK),
            Class::Card => Some(words::NO_CARD),
            Class::Battery => Some(words::NO_BATTERY),
            _ => None,
        }
    }
}

impl Fact {
    pub fn new(name: SharedString, cell: Cell) -> Fact {
        Fact {
            name,
            cell,
            what: None,
            stays: false,
            place: Place::Rest,
        }
    }

    pub fn about(mut self, what: Word) -> Fact {
        self.what = Some(what);
        self
    }

    pub fn stays(mut self) -> Fact {
        self.stays = true;
        self
    }

    pub fn at(mut self, place: Place) -> Fact {
        self.place = place;
        self
    }
}

impl Deref for Item {
    type Target = Told;

    fn deref(&self) -> &Told {
        &self.told[language()]
    }
}

impl Item {
    pub fn class(&self) -> Class {
        match self.key {
            Key::Processors => Class::Processors,
            Key::Memory => Class::Memory,
            Key::Disk(_) => Class::Disk,
            Key::Total | Key::Network(..) => Class::Network,
            Key::Card(_) => Class::Card,
            Key::Battery => Class::Battery,
        }
    }

    /// It waits for those before it, and has neither name nor number yet. Of a card it is not even known whether it is one.
    pub(super) fn is_unsure(&self) -> bool {
        matches!(self.class(), Class::Disk | Class::Card) && self.number == 0
    }

    pub fn is_virtual(&self) -> bool {
        matches!(self.key, Key::Network(_, false))
    }

    /// Where it belongs in the list: the sum before what is in it, and that before the others.
    pub(super) fn rank(&self) -> (Class, u8) {
        let within = match self.key {
            Key::Network(_, true) => 1,
            Key::Network(_, false) => 2,
            _ => 0,
        };
        (self.class(), within)
    }

    /// The reading, if it is one that is not in the series yet.
    pub(super) fn unread(&mut self, last: Option<Read>) -> Option<Read> {
        let read = last?;
        (self.noted.replace(read.at) != Some(read.at)).then_some(read)
    }

    /// Its values are of the past, and nothing is said in their place but that (SM-EDGE-601).
    pub(super) fn is_gone_now(&mut self) {
        let gone = || vec![Part::State(State::Gone)];
        let told = &mut self.told[language()];
        told.main = gone();
        let of_now = told.facts.iter_mut().filter(|f| !f.stays);
        of_now.for_each(|f| f.cell = gone());
        self.now.iter_mut().for_each(|now| *now = Some(Why::Gone));
    }
}

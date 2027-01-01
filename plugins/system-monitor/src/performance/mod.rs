//! The page of the computer as a whole without its window (06): which items there are, what they say now, and what was read
//! of each. [`series`] has what a reading says about the time, [`plot`] where that is drawn, [`units`] how it is written.

pub mod items;
pub mod most;
pub mod plot;
pub mod series;
#[cfg(test)]
pub mod tests;
pub mod units;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::SharedString;
use lang::Lang;

use crate::metrics::cards::Load;
use crate::metrics::computer::{Battery, Charge, Networks, Processors};
use crate::metrics::disks::{Disk, Kind, Space};
use crate::metrics::hub::{Hub, Row};
use crate::metrics::outside::Outside;
use crate::metrics::rate::Sum;
use crate::metrics::sys::card::Engine;
use crate::metrics::sys::computer::Memory;
use crate::metrics::sys::plug::{Plugged, Volume};
use crate::processes::field::{card_name, engine_name, Cell, Part, State};
use crate::processes::is_separate;
use crate::source::{Lack, Read, Shown};
use crate::words::{self, Word};
use items::{Class, Face, Fact, Item, Key, Place, Told};
use series::{Point, Series, Summary, Why, KEPT};
use units::{bits_a_second, bytes, bytes_a_second, count, degrees, percent};

/// How long the curves are (SM-REQ-617).
pub const RANGES: [Duration; 2] = [Duration::from_secs(60), KEPT];

/// How the values of a curve are written, and what is at its top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Share,
    Rate,
    Size,
}

impl Axis {
    pub fn text(self, value: f64) -> SharedString {
        match self {
            Axis::Share => percent(value),
            Axis::Rate => bytes_a_second(value),
            Axis::Size => bytes(value),
        }
    }

    /// For values up to this (SM-REQ-623, 624).
    pub fn top(self, most: f64) -> f64 {
        const K: f64 = 1024.;
        match self {
            Axis::Share => 1.,
            Axis::Rate => units::top(most, 100. * K),
            Axis::Size => units::top(most, 100. * K * K),
        }
    }
}

/// One chart: what it is of, and its lines by their places in the readings, each with its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub name: SharedString,
    pub lines: Vec<(usize, SharedString)>,
    pub axis: Axis,
    /// What is at the top, where that is known: more there cannot be.
    pub most: Option<f64>,
    pub part: Chapter,
}

/// What a chart is beside the others of its item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chapter {
    Main,
    /// One of many that are alike.
    Each,
    /// What is told besides.
    Side,
}

/// Which curves of an item there are: one for all of it, one for each of its parts (SM-REQ-604), or that of one engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Whole,
    Each,
    Engine(Engine),
}

/// Those of a card, in the order in which they are among its lines.
pub const ENGINES: [Engine; 5] = [
    Engine::Draw,
    Engine::Copy,
    Engine::Encode,
    Engine::Decode,
    Engine::Other,
];
/// Where the first of them is there.
const ENGINE_LINE: usize = 3;

/// What a row of the list is.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Class(Class),
    /// By its number.
    Item(u32),
    /// What is said where there is nothing to be chosen.
    Note(Class, SharedString),
    /// So many interfaces that are no hardware, and whether they are shown.
    Virtual(usize),
}

#[derive(Clone)]
pub struct Model {
    /// By class, and in each in the order in which they came.
    items: Vec<Item>,
    chosen: u32,
    /// The number the next item gets, which no other has as long as this program runs.
    next: u32,
    /// How many had each name. None is for those whose name is not known.
    names: HashMap<(Class, Option<Outside>), u32>,
    /// Why it is not known which disks, interfaces, cards or battery there are.
    lists: [Shown<()>; 4],
    /// Volumes of which it is not known where they are.
    lost: [Vec<Fact>; 2],
    /// The place of each logical processor among the lines, by its group and its number there.
    seats: Vec<(u16, u16)>,
    /// When what is shown was put together. It is the right end of all curves.
    at: Instant,
    /// What was chosen is gone since the last time this was asked.
    told: Option<String>,
}

impl Default for Model {
    fn default() -> Model {
        Model {
            items: Vec::new(),
            chosen: 0,
            next: 0,
            names: HashMap::new(),
            lists: [Shown::Reading; 4],
            lost: Default::default(),
            seats: Vec::new(),
            at: Instant::now(),
            told: None,
        }
    }
}

fn why<T>(of: &Shown<T>) -> Why {
    match of {
        Shown::Unavailable(lack) => Why::Lack(*lack),
        _ => Why::Reading,
    }
}

fn point(of: Shown<f64>) -> Point {
    match of {
        Shown::Value(value) => Ok(value),
        other => Err(why(&other)),
    }
}

fn state(of: Why) -> State {
    match of {
        Why::Lack(lack) => State::Unavailable(lack),
        Why::Gone => State::Gone,
        Why::NoHardware => State::NoHardware,
        Why::Reading | Why::Slept | Why::Apart => State::Reading,
    }
}

fn cell<T>(of: Shown<T>, text: impl FnOnce(T) -> SharedString) -> Cell {
    vec![match of {
        Shown::Value(value) => Part::Own(text(value)),
        other => Part::State(state(why(&other))),
    }]
}

/// Several, each with a word before it.
fn both(parts: [(Word, Cell); 2]) -> Cell {
    let mut all = Vec::new();
    for (n, (word, cell)) in parts.into_iter().enumerate() {
        if n > 0 {
            all.push(Part::Own(words::SPACE.text()));
        }
        all.push(Part::Own(word.text()));
        all.extend(cell);
    }
    all
}

/// A value, and what is said behind it in small.
fn with_small<T>(of: Shown<T>, text: impl FnOnce(T) -> (SharedString, SharedString)) -> Cell {
    match of {
        Shown::Value(value) => {
            let (text, small) = text(value);
            vec![Part::Own(text), Part::Small(small)]
        }
        other => cell(other, |_| SharedString::default()),
    }
}

/// In bytes and in bits a second (SM-REQ-608).
fn flow(of: Shown<f64>) -> Cell {
    let small = |n| words::BESIDE.with(&[&bits_a_second(n)]);
    with_small(of, |n| (bytes_a_second(n), small(n)))
}

/// Each with a dot before it. What there is no value of is only said where it is the first.
fn dotted(parts: impl IntoIterator<Item = Cell>) -> Cell {
    let is_state = |cell: &Cell| matches!(cell[..], [Part::State(_)]);
    let mut all: Cell = Vec::new();
    for part in parts {
        if all.is_empty() {
            all = part;
            if is_state(&all) {
                return all;
            }
        } else if !is_state(&part) {
            all.push(Part::Own(words::DOT.text()));
            all.extend(part);
        }
    }
    all
}

fn with_missing(mut cell: Cell, missing: usize) -> Cell {
    // Where there is no sum at all, that says it.
    if missing > 0 && matches!(cell[..], [Part::Own(_), ..]) {
        cell.push(Part::Missing(missing));
    }
    cell
}

fn letter(of: &Volume) -> SharedString {
    words::VOLUME.with(&[&of.letter.to_string()])
}

/// The disks a volume is on, what there is to say of it, and its letter.
type OnDisks = (Vec<Plugged>, Fact, char);

impl Model {
    /// Takes down what has been read since the last time, whether anybody looks or not (SM-REQ-618).
    pub fn note(&mut self, hub: &Hub, now: Instant) {
        self.note_processors(hub.processors.shown(now), hub.processors.last(), now);
        self.note_one(Key::Memory, hub.memory.last(), now, || {
            let of = hub.memory.shown(now);
            let share = |part: fn(&Memory) -> f64| point(of.map(part));
            vec![
                share(|m| m.used() as f64 / m.total as f64),
                share(|m| m.committed as f64 / m.limit.max(1) as f64),
            ]
        });
        self.note_networks(hub.network.shown(now), hub.network.last(), now);
        self.note_disks(&hub.disks_there(now), now);
        self.note_cards(&hub.cards_there(now), now);
        let battery = hub.battery.shown(now);
        self.lists[3] = battery.map(|_| ());
        if let Shown::Value(battery) = battery {
            match battery {
                Some(_) => _ = self.item(Key::Battery, now),
                None => self.are_there(Class::Battery, |_| false, now),
            }
        }
        // What nobody can see any more, and what nothing is left of that could be shown again.
        let chosen = self.chosen;
        self.items.retain(|i| {
            let is_old = |gone: Instant| now.saturating_duration_since(gone) > KEPT;
            i.id == chosen || !i.gone.is_some_and(|gone| is_old(gone) || i.is_unsure())
        });
        // Also of one that is gone, or whose source is silent: nothing new comes there that would push it out.
        self.items.iter_mut().for_each(|i| i.series.forget(now));
    }

    /// The item, which comes to the end of its class if it is new or was out of sight.
    fn item(&mut self, key: Key, now: Instant) -> &mut Item {
        let chosen = self.chosen;
        let known = self.items.iter().position(|i| i.key == key);
        let place = match known {
            Some(place) if self.items[place].gone.is_none() => return &mut self.items[place],
            Some(place) => {
                let mut item = self.items.remove(place);
                item.gone = None;
                item.series.was_gone(
                    now,
                    match item.key {
                        Key::Total => Why::NoHardware,
                        _ => Why::Gone,
                    },
                );
                match item.id == chosen {
                    // It is still where it was.
                    true => {
                        self.items.insert(place, item);
                        place
                    }
                    false => self.add(item),
                }
            }
            None => {
                let id = self.next;
                self.next += 1;
                self.add(Item::new(id, key, now))
            }
        };
        &mut self.items[place]
    }

    fn add(&mut self, item: Item) -> usize {
        let place = self.items.partition_point(|i| i.rank() <= item.rank());
        self.items.insert(place, item);
        place
    }

    fn note_one(
        &mut self,
        key: Key,
        last: Option<Read>,
        now: Instant,
        points: impl FnOnce() -> Vec<Point>,
    ) {
        let item = self.item(key, now);
        if let Some(read) = item.unread(last) {
            item.series.push(read, points(), 0);
        }
    }

    fn note_processors(&mut self, of: Shown<&Processors>, last: Option<Read>, now: Instant) {
        if let Shown::Value(of) = of {
            for (group, each) in of.each.iter().enumerate() {
                let known = self.seats.iter().filter(|s| s.0 == group as u16).count();
                let new = (known..each.len()).map(|n| (group as u16, n as u16));
                self.seats.extend(new);
            }
        }
        let seats = self.seats.clone();
        self.note_one(Key::Processors, last, now, || {
            let all = point(of.and_then(|p| p.all));
            let each = seats
                .iter()
                .map(|seat| point(of.and_then(|p| of_seat(p, *seat))));
            std::iter::once(all).chain(each).collect()
        });
    }

    fn note_networks(&mut self, of: Shown<&Networks>, last: Option<Read>, now: Instant) {
        self.lists[1] = of.map(|_| ());
        let Shown::Value(all) = of else {
            let is_network = |i: &&mut Item| i.class() == Class::Network && i.gone.is_none();
            for item in self.items.iter_mut().filter(is_network) {
                if let Some(read) = item.unread(last) {
                    item.series.push(read, vec![Err(why(&of)); 2], 0);
                }
            }
            return;
        };
        if all.each.is_empty() {
            self.are_there(Class::Network, |_| false, now);
            return;
        }
        let has_hardware = all.each.iter().any(|n| n.is_hardware);
        let total = self.item(Key::Total, now);
        if let Some(read) = total.unread(last) {
            let of = |sum: Sum| match has_hardware {
                true => point(sum.sum),
                false => Err(Why::NoHardware),
            };
            let missing = match has_hardware {
                true => all.received.missing.max(all.sent.missing) as u32,
                false => 0,
            };
            total
                .series
                .push(read, vec![of(all.received), of(all.sent)], missing);
        }
        for network in &all.each {
            let key = Key::Network(network.key, network.is_hardware);
            let item = self.item(key, now);
            if let Some(read) = item.unread(last) {
                item.series
                    .push(read, vec![point(network.received), point(network.sent)], 0);
            }
            let id = item.id;
            self.name(id, Some(&network.name));
        }
        let is_there = |key: &Key| match key {
            Key::Network(of, is_hardware) => all
                .each
                .iter()
                .any(|n| (n.key, n.is_hardware) == (*of, *is_hardware)),
            _ => true,
        };
        self.are_there(Class::Network, is_there, now);
    }

    fn note_disks(&mut self, all: &[Row<'_, Plugged, Disk>], now: Instant) {
        let mut is_waited_for = false;
        for row in all {
            let item = self.item(Key::Disk(row.of.clone()), now);
            if let Some(read) = item.unread(row.last) {
                let of = |part: fn(&Disk) -> Shown<f64>| point(row.shown.and_then(part));
                let points = vec![of(|d| d.active), of(|d| d.read), of(|d| d.written)];
                item.series.push(read, points, 0);
            }
            let id = item.id;
            let name = row.shown.value().and_then(|d| d.name.as_ref().value());
            // Of several with one name the first in the list has the first number.
            is_waited_for |= row.last.is_none() && matches!(row.shown, Shown::Reading);
            if !is_waited_for {
                self.name(id, name);
            }
        }
        let is_there = |key: &Key| matches!(key, Key::Disk(of) if all.iter().any(|r| r.of == of));
        self.are_there(Class::Disk, is_there, now);
    }

    fn note_cards(&mut self, all: &[Row<'_, crate::metrics::sys::plug::Card, Load>], now: Instant) {
        let mut is_waited_for = false;
        for row in all {
            let key = Key::Card(row.of.plugged.clone());
            // Before the first answer it is not known whether it is one at all. Those after it are not shown before that is
            // known, so that they have the same order and numbers at every start. What they say is kept meanwhile.
            let is_silent = row.last.is_none() && matches!(row.shown, Shown::Reading);
            is_waited_for |= is_silent;
            let is_gone = |i: &Item| i.key == key && i.gone.is_some();
            if is_silent && self.items.iter().any(is_gone) {
                continue;
            }
            let item = self.item(key, now);
            if let Some(read) = item.unread(row.last) {
                item.series.push(read, points_of_card(row.shown), 0);
            }
            let id = item.id;
            if !is_waited_for {
                self.name(id, Some(&row.of.name));
            }
        }
        let is_there =
            |key: &Key| matches!(key, Key::Card(of) if all.iter().any(|r| r.of.plugged == *of));
        self.are_there(Class::Card, is_there, now);
    }

    /// Those of the class that are not there any more are gone (SM-EDGE-601).
    fn are_there(&mut self, class: Class, is_there: impl Fn(&Key) -> bool, now: Instant) {
        let chosen = self.chosen;
        let mut told = None;
        for item in self.items.iter_mut().filter(|i| i.class() == class) {
            if item.gone.is_none() && !is_there(&item.key) {
                item.gone = Some(now);
                if item.id == chosen {
                    told = Some(item.id);
                }
            }
        }
        if let Some(id) = told {
            self.told = Some(self.plain_name(id));
        }
    }

    /// The first of a name has the number 1, and no other ever has the same again (SM-EDGE-603).
    fn name(&mut self, id: u32, name: Option<&Outside>) {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        if item.number > 0 && (name.is_none() || item.name.as_ref() == name) {
            return;
        }
        item.name = name.cloned();
        let count = self.names.entry((item.class(), item.name.clone()));
        let count = count.or_default();
        *count += 1;
        item.number = *count;
    }

    /// Puts together what is shown from now on.
    pub fn look(&mut self, hub: &Hub, now: Instant) {
        self.at = now;
        for language in [Lang::Zh, Lang::En] {
            lang::with(language, || self.look_in_language(hub, now));
        }
    }

    fn look_in_language(&mut self, hub: &Hub, now: Instant) {
        self.lists[0] = hub.list_of_disks(now);
        self.lists[2] = hub.list_of_cards(now);
        let (list_of_volumes, volumes) = self.volumes(hub, now);
        let disks = hub.disks_there(now);
        let cards = hub.cards_there(now);
        let running = hub.memory.shown(now).map(|m| *m);
        if cards.iter().any(|r| r.last.is_none()) && self.lists[2] == Shown::Value(()) {
            self.lists[2] = Shown::Reading;
        }
        for n in 0..self.items.len() {
            let item = &self.items[n];
            // Of the sum it is said that there is nothing to add.
            let is_gone = item.gone.is_some() && item.key != Key::Total;
            if is_gone {
                self.items[n].is_gone_now();
                continue;
            }
            let (main, facts, points) = match &item.key {
                Key::Processors => {
                    let of = hub.processors.shown(now);
                    of_processors(of, running, &self.seats)
                }
                Key::Memory => of_memory(running),
                Key::Disk(key) => {
                    let of = disks.iter().find(|r| r.of == key);
                    let of = of.map_or(Shown::Reading, |r| r.shown);
                    let (main, mut facts, points) = of_disk(of);
                    facts.extend(volumes.iter().filter(|v| v.0.contains(key)).map(|v| {
                        let others = v.0.iter().filter(|d| *d != key);
                        let mut fact = v.1.clone();
                        // The names stay what they are: they are of others, wherever they are shown or copied to.
                        for (n, other) in others.enumerate() {
                            let word = match n {
                                0 => words::VOLUME_SPANS,
                                _ => words::LIST,
                            };
                            fact.cell.push(Part::Own(word.text()));
                            fact.cell.extend(self.title_of_disk(other));
                        }
                        fact
                    }));
                    let has_none = !volumes.iter().any(|v| v.0.contains(key));
                    // Only when it is known where all of them are (SM-REQ-607).
                    if has_none {
                        let none = match list_of_volumes {
                            Shown::Value(_) if self.lost().is_empty() => {
                                vec![Part::Own(words::NO_LETTER.text())]
                            }
                            Shown::Value(_) => vec![Part::Own(words::LETTER_UNSURE.text())],
                            other => vec![Part::State(state(why(&other)))],
                        };
                        facts.push(Fact::new(words::VOLUMES.text(), none));
                    }
                    (main, facts, points)
                }
                Key::Total => of_total(hub.network.shown(now)),
                Key::Network(key, is_hardware) => {
                    let of = hub.network.shown(now);
                    let of = of.map(|all| all.each.iter().find(|n| n.key == *key));
                    let rate = |part: fn(&crate::metrics::computer::Network) -> Shown<f64>| {
                        of.and_then(|n| n.map_or(Shown::Reading, part))
                    };
                    of_network(rate(|n| n.received), rate(|n| n.sent), *is_hardware)
                }
                Key::Card(key) => {
                    let of = cards.iter().find(|r| r.of.plugged == *key);
                    let known = &self.items[n].engines;
                    of_card(of.map_or(Shown::Reading, |r| r.shown), known)
                }
                Key::Battery => {
                    let of = hub.battery.shown(now);
                    of_battery(of.and_then(|b| b.map_or(Shown::Reading, Shown::Value)))
                }
            };
            let face = self.face_of(&self.items[n], hub, now, &volumes);
            let item = &mut self.items[n];
            if let Key::Card(key) = &item.key {
                let of = cards.iter().find(|r| r.of.plugged == *key);
                item.card = cards.iter().position(|r| r.of.plugged == *key);
                if let Some(load) = of.and_then(|r| r.shown.value()) {
                    let about = &load.about;
                    item.engines = load.engines.iter().map(|(engine, _)| *engine).collect();
                    item.most = [about.dedicated, about.shared].map(|n| n.map(|n| n as f64));
                }
            }
            item.told[items::language()] = Told { face, main, facts };
            item.now = points.into_iter().map(Result::err).collect();
        }
    }

    /// By what it is known here. What is not known now is as it was.
    fn face_of(&self, of: &Item, hub: &Hub, now: Instant, volumes: &[OnDisks]) -> Face {
        let own = |text: SharedString| vec![Part::Own(text)];
        let mut face = Face {
            title: own(of.class().name_of_one(&of.key).text()),
            side: None,
            model: self.title(of),
        };
        match &of.key {
            Key::Processors => {
                let chip = hub.processors.shown(now).map(|p| p.chip.name.clone());
                face.model = match chip.value() {
                    Some(name) => name.map_or(Vec::new(), |name| vec![Part::Outside(name)]),
                    None => of.face.model.clone(),
                };
            }
            Key::Memory => {
                let total = hub.memory.shown(now).map(|m| bytes(m.total as f64));
                face.model = total.value().map_or(Vec::new(), own);
            }
            Key::Disk(key) => {
                let all = hub.disks_there(now);
                let disk = all.iter().find(|r| r.of == key);
                let number = disk.and_then(|r| r.shown.and_then(|d| d.number).value());
                match number {
                    Some(n) => face.title = own(words::DISK_NUMBER.with(&[&n.to_string()])),
                    None if !of.face.title.is_empty() => face.title = of.face.title.clone(),
                    None => (),
                }
                let letters = volumes.iter().filter(|v| v.0.contains(key));
                let letters: Vec<_> = letters.map(|v| format!("{}:", v.2)).collect();
                face.side = (!letters.is_empty()).then(|| letters.join(" ").into());
            }
            Key::Total => {
                let of = hub.network.shown(now).value();
                let count = of.map(|all| all.each.iter().filter(|n| n.is_hardware).count());
                let text = |n: usize| own(words::TOTAL_OF.with(&[&n.to_string()]));
                face.model = count.map_or(Vec::new(), text);
            }
            Key::Network(key, _) => {
                let all = hub.network.shown(now).value();
                let one = all.and_then(|all| all.each.iter().find(|n| n.key == *key));
                let kind = one.map(|n| n.kind.clone()).filter(|kind| !kind.is_empty());
                face.title = face.model;
                face.model = kind.map_or(Vec::new(), |kind| vec![Part::Outside(kind)]);
            }
            Key::Card(key) => {
                let all = hub.cards_there(now);
                let place = all.iter().position(|r| r.of.plugged == *key);
                if let Some(n) = place {
                    face.title = own(card_name(n));
                    let load = all[n].shown.value();
                    face.side =
                        load.map_or(of.face.side.clone(), |load| Some(kind_of_card(load).text()));
                }
            }
            Key::Battery => face.model.clear(),
        }
        face
    }

    /// Each volume with a letter and the disks it is on. Those of which that is not known are in `lost`, with the reason.
    fn volumes(&mut self, hub: &Hub, now: Instant) -> (Shown<()>, Vec<OnDisks>) {
        self.lost[items::language()].clear();
        let mut all = Vec::new();
        let rows = hub.volumes(now);
        let list = rows.as_ref().map(|_| ());
        for row in rows.value().unwrap_or_default() {
            let space = of_space(row.shown);
            match hub.disks_of(row.of) {
                Some(on) => all.push((on, Fact::new(letter(row.of), space), row.of.letter)),
                None => {
                    let cell = match row.shown {
                        // It says why itself.
                        Shown::Value(of) if of.free.value().is_none() => space,
                        Shown::Value(_) => {
                            let why = State::Unavailable(Lack::Unknown);
                            space.into_iter().chain([Part::State(why)]).collect()
                        }
                        other => vec![Part::State(state(why(&other)))],
                    };
                    self.lost[items::language()].push(Fact::new(letter(row.of), cell));
                }
            }
        }
        (list, all)
    }

    fn title_of_disk(&self, of: &Plugged) -> Cell {
        let of = self.items.iter().find(|i| i.key == Key::Disk(of.clone()));
        of.map_or_else(|| vec![Part::Own(words::DISK.text())], |i| self.title(i))
    }

    /// Of one that is not chosen, up to `at`.
    pub fn stretches_of(
        &self,
        key: &Key,
        line: usize,
        range: Duration,
        at: Instant,
    ) -> Vec<series::Stretch> {
        let item = self.items.iter().find(|i| i.key == *key);
        item.map_or(Vec::new(), |i| i.series.stretches(line, range, at, None))
    }

    pub fn at(&self) -> Instant {
        self.at
    }

    pub fn chosen(&self) -> Option<&Item> {
        self.get(self.chosen)
    }

    pub fn get(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The one that was gone goes out of the list with it. Whether it is another.
    pub fn choose(&mut self, id: u32) -> bool {
        if self.chosen == id || !self.items.iter().any(|i| i.id == id) {
            return false;
        }
        self.chosen = id;
        true
    }

    /// The one that was chosen is gone, once: its name.
    pub fn take_told(&mut self) -> Option<String> {
        self.told.take()
    }

    /// The name, and a number of this program's if another has or had the same (SM-EDGE-603).
    pub fn title(&self, of: &Item) -> Cell {
        let mut title = match (&of.name, of.class().name_of_one(&of.key)) {
            (Some(name), _) => vec![Part::Outside(name.clone())],
            (None, word) => vec![Part::Own(word.text())],
        };
        let count = self.names.get(&(of.class(), of.name.clone()));
        if of.number > 0 && count.is_some_and(|count| *count > 1) {
            title.push(Part::Own(words::NUMBER_IS.with(&[&of.number.to_string()])));
        }
        title
    }

    /// For a place among this program's own words.
    fn plain_name(&self, id: u32) -> String {
        let title = self.get(id).map_or(Vec::new(), |i| self.title(i));
        let part = |part: &Part| match part {
            Part::Outside(of) => of.within(),
            Part::Own(text) => text.to_string(),
            _ => String::new(),
        };
        title.iter().map(part).collect()
    }

    /// The rows of the list, in the order of the classes whatever the load is (SM-REQ-601).
    pub fn rows(&self, with_virtual: bool) -> Vec<Entry> {
        let mut rows = Vec::new();
        for class in Class::ALL {
            let is_seen = |i: &&Item| !i.is_unsure() && (i.gone.is_none() || i.id == self.chosen);
            let mut all = self
                .items
                .iter()
                .filter(|i| i.class() == class)
                .filter(is_seen)
                .peekable();
            if class.has_title() {
                rows.push(Entry::Class(class));
            }
            if all.peek().is_none() {
                let is_waiting = |i: &Item| i.class() == class && i.is_unsure();
                let note = match self.items.iter().any(is_waiting) {
                    true => Some(words::READING.text()),
                    false => self.none_of(class),
                };
                if let Some(note) = note {
                    rows.push(Entry::Note(class, note));
                }
                continue;
            }
            let (own, others): (Vec<&Item>, Vec<&Item>) = all.partition(|i| !i.is_virtual());
            rows.extend(own.iter().map(|i| Entry::Item(i.id)));
            if !others.is_empty() {
                let count = others.iter().filter(|i| i.gone.is_none()).count();
                rows.push(Entry::Virtual(count));
                // What is chosen is never out of sight.
                let others = others
                    .iter()
                    .filter(|i| with_virtual || i.id == self.chosen);
                rows.extend(others.map(|i| Entry::Item(i.id)));
            }
            if let Some(why) = self.list_lack(class) {
                rows.push(Entry::Note(class, why));
            }
        }
        rows
    }

    /// Why the list of a class may be out of date.
    fn list_lack(&self, class: Class) -> Option<SharedString> {
        match class.list().map(|n| self.lists[n])? {
            // There is only one, which says it itself.
            _ if class == Class::Battery => None,
            Shown::Unavailable(lack) => Some(State::Unavailable(lack).whole()),
            _ => None,
        }
    }

    /// What is said in the place of the items of a class (SM-REQ-613).
    fn none_of(&self, class: Class) -> Option<SharedString> {
        match class.list().map(|n| self.lists[n]) {
            Some(Shown::Reading) => Some(words::READING.text()),
            Some(Shown::Unavailable(lack)) => Some(State::Unavailable(lack).whole()),
            _ => class.none().map(Word::text),
        }
    }

    /// Volumes that are on no disk that is known.
    pub fn lost(&self) -> &[Fact] {
        &self.lost[items::language()]
    }

    pub fn charts(&self, of: &Item, view: View) -> Vec<Chart> {
        let one = |name: Word, line, axis| Chart {
            name: name.text(),
            lines: vec![(line, name.text())],
            axis,
            most: None,
            part: Chapter::Main,
        };
        let two = |name: Word, lines: [(usize, Word); 2], axis| Chart {
            name: name.text(),
            lines: lines.map(|(n, w)| (n, w.text())).to_vec(),
            axis,
            most: None,
            part: Chapter::Main,
        };
        let beside = |chart: Chart, most: Option<f64>| Chart {
            most,
            part: Chapter::Side,
            ..chart
        };
        let flows = |a, b| [(a, words::RECEIVED), (b, words::SENT)];
        match of.key {
            Key::Processors if view == View::Each && !self.seats.is_empty() => {
                let has_groups = self.seats.iter().any(|s| s.0 > 0);
                let mut seats: Vec<_> = self.seats.iter().enumerate().collect();
                seats.sort_by_key(|(_, seat)| **seat);
                let chart = |(n, seat): (usize, &(u16, u16))| Chart {
                    name: seat_name(*seat, has_groups),
                    lines: vec![(n + 1, words::USAGE.text())],
                    axis: Axis::Share,
                    most: None,
                    part: Chapter::Each,
                };
                seats.into_iter().map(chart).collect()
            }
            Key::Processors => vec![one(words::USAGE, 0, Axis::Share)],
            Key::Memory => {
                let lines = [(0, words::MEMORY_USED), (1, words::COMMITTED)];
                vec![two(words::MEMORY_CURVE, lines, Axis::Share)]
            }
            Key::Disk(_) => {
                let lines = [(1, words::DISK_READ), (2, words::DISK_WRITTEN)];
                vec![
                    one(words::ACTIVE, 0, Axis::Share),
                    beside(two(words::DISK_CURVE, lines, Axis::Rate), None),
                ]
            }
            Key::Total | Key::Network(..) => {
                vec![two(words::NETWORK_CURVE, flows(0, 1), Axis::Rate)]
            }
            Key::Card(_) => {
                let place = |of| ENGINES.iter().position(|e| *e == of).unwrap_or_default();
                let engine = |of| one(engine_name(of), ENGINE_LINE + place(of), Axis::Share);
                let each = of.facts.iter().filter_map(|fact| match fact.place {
                    Place::Engine(engine) => Some(engine),
                    _ => None,
                });
                let mut all: Vec<Chart> = match view {
                    View::Engine(of) => vec![engine(of)],
                    View::Each => each
                        .map(|of| Chart {
                            part: Chapter::Each,
                            ..engine(of)
                        })
                        .collect(),
                    View::Whole => Vec::new(),
                };
                if all.is_empty() {
                    all.push(one(words::USAGE, 0, Axis::Share));
                }
                let memory = [(1, words::DEDICATED), (2, words::SHARED)];
                all.extend(
                    memory
                        .map(|(line, name)| beside(one(name, line, Axis::Size), of.most[line - 1])),
                );
                all
            }
            Key::Battery => Vec::new(),
        }
    }

    /// What a line shows of the last `range`.
    pub fn stretches(&self, of: &Item, line: usize, range: Duration) -> Vec<series::Stretch> {
        of.series
            .stretches(line, range, self.at, of.now.get(line).copied().flatten())
    }

    /// The moments of the readings, and of what lies between two that do not belong together.
    pub fn steps(&self, of: &Item, range: Duration) -> Vec<Instant> {
        let is_gap = of.now.iter().any(Option::is_some);
        of.series.steps(range, self.at, is_gap)
    }

    /// What a line is at now, by the reading the curve ends with.
    pub fn now(
        &self,
        of: &Item,
        line: usize,
        stretches: &[series::Stretch],
        axis: Axis,
    ) -> SharedString {
        let last = stretches.last().and_then(|s| s.what.ok());
        match (of.now.get(line).copied().flatten(), last) {
            (None, Some(last)) => axis.text(last.value),
            (now, _) => state(now.unwrap_or(Why::Reading)).text(),
        }
    }

    pub fn summary(&self, of: &Item, stretches: &[series::Stretch], range: Duration) -> Summary {
        of.series.summary(stretches, range, self.at)
    }

    /// All that is copied of an item, line by line (SM-REQ-635).
    pub fn copied(&self, of: &Item, range: Duration, view: View) -> Vec<Cell> {
        let own = |text: SharedString| vec![Part::Own(text)];
        let mut lines = vec![self.title(of)];
        let has_model = matches!(of.key, Key::Processors | Key::Network(..));
        if has_model && !of.face.model.is_empty() {
            let mut line = own(words::IS.with(&[&words::OWN_MODEL.text(), ""]));
            line.extend(of.face.model.iter().cloned());
            lines.push(line);
        }
        for fact in &of.facts {
            let mut line = own(words::IS.with(&[&fact.name, ""]));
            line.extend(fact.cell.iter().cloned());
            lines.push(line);
        }
        let charts = self.charts(of, view);
        if !charts.is_empty() {
            let range = words::RANGE_IS.with(&[&units::long(range)]);
            lines.push(own(range));
        }
        for chart in charts {
            for (line, name) in &chart.lines {
                let stretches = self.stretches(of, *line, range);
                let summary = summary_text(&self.summary(of, &stretches, range), chart.axis);
                let name = match chart.part == Chapter::Each {
                    true => {
                        let now = self.now(of, *line, &stretches, chart.axis);
                        words::SAID_WITH_MARK.with(&[&chart.name, &now])
                    }
                    false => name.clone(),
                };
                lines.push(own(words::IS.with(&[&name, &summary])));
            }
        }
        lines
    }
}

fn of_seat(of: &Processors, (group, n): (u16, u16)) -> Shown<f64> {
    let one = of
        .each
        .get(usize::from(group))
        .and_then(|g| g.get(usize::from(n)));
    one.copied().unwrap_or(match of.all {
        // Its group cannot be read, and that is why there is nothing of all either (SM-EDGE-607).
        Shown::Unavailable(lack) => Shown::Unavailable(lack),
        _ => Shown::Unavailable(Lack::Unknown),
    })
}

fn seat_name((group, n): (u16, u16), has_groups: bool) -> SharedString {
    let n = n.to_string();
    match has_groups {
        true => words::PROCESSOR_IN_GROUP.with(&[&group.to_string(), &n]),
        false => words::PROCESSOR_NUMBER.with(&[&n]),
    }
}

/// The least, the most and how much is missing (SM-REQ-626).
pub fn summary_text(of: &Summary, axis: Axis) -> SharedString {
    let mut all = Vec::new();
    match of.range {
        Some((low, high)) => {
            all.push(words::LOW_HIGH.with(&[&axis.text(low), &axis.text(high)]));
            all.push(match of.gaps.is_zero() {
                true => words::NO_GAPS.text(),
                false => words::GAPS_ARE.with(&[&units::long(of.gaps)]),
            });
        }
        None => all.push(words::NO_VALUES.text()),
    }
    if let Some(recorded) = of.recorded {
        all.push(words::RECORDED.with(&[&units::long(recorded)]));
    }
    if of.is_partial {
        all.push(words::IS_PARTIAL.text());
    }
    let all: Vec<&str> = all.iter().map(SharedString::as_str).collect();
    all.join(&words::AND.text()).into()
}

/// Why there is nothing, as it is said of a gap.
pub fn why_text(of: Why) -> SharedString {
    match of {
        Why::Slept => words::GAP_SLEPT.text(),
        Why::Apart => words::GAP_APART.text(),
        other => state(other).whole(),
    }
}

type Said = (Cell, Vec<Fact>, Vec<Point>);

/// A value that only some computers have is below where this one has none.
fn main_or_rest(fact: Fact) -> Fact {
    let is_not_there = matches!(
        fact.cell[..],
        [Part::State(State::Unavailable(Lack::NotProvided))]
    );
    match is_not_there {
        true => fact,
        false => fact.at(Place::Main),
    }
}

fn of_processors(of: Shown<&Processors>, running: Shown<Memory>, seats: &[(u16, u16)]) -> Said {
    let all = of.and_then(|p| p.all);
    let usage = cell(all, percent);
    let clock = cell(of.and_then(|p| p.clock), units::gigahertz);
    let warmth = cell(of.and_then(|p| p.warmth), degrees);
    let main = dotted([usage.clone(), clock.clone(), warmth.clone()]);
    let running = running.map(|m| m.running);
    let cores = of.and_then(|p| p.chip.cores);
    let counted = |n: u32| words::COUNT.with(&[&n.to_string()]);
    let facts = vec![
        Fact::new(words::USAGE_ALL.text(), usage)
            .about(words::USAGE_WHAT)
            .at(Place::First),
        main_or_rest(Fact::new(words::CLOCK.text(), clock)),
        main_or_rest(Fact::new(words::TEMPERATURE.text(), warmth)),
        Fact::new(
            words::PROCESS_COUNT.text(),
            cell(running, |r| count(r.processes.into())),
        )
        .at(Place::Main),
        Fact::new(
            words::THREAD_COUNT.text(),
            cell(running, |r| count(r.threads.into())),
        )
        .at(Place::Main),
        Fact::new(words::UP.text(), cell(running, |r| units::up(r.up))).at(Place::Main),
        Fact::new(
            words::CORES.text(),
            cell(cores, |c| match c.saving {
                0 => counted(c.all),
                saving => words::CORES_TWO_KINDS.with(&[&c.all.to_string(), &saving.to_string()]),
            }),
        ),
        Fact::new(words::LOGICAL.text(), cell(cores, |c| counted(c.threads))),
        Fact::new(
            words::BASE_CLOCK.text(),
            cell(
                of.and_then(|p| match p.chip.base {
                    Some(base) => Shown::Value(base),
                    None => Shown::Unavailable(Lack::NotProvided),
                }),
                units::gigahertz,
            ),
        ),
    ];
    let each = seats.iter().map(|seat| of.and_then(|p| of_seat(p, *seat)));
    let points = std::iter::once(all).chain(each).map(point).collect();
    (main, facts, points)
}

fn of_memory(of: Shown<Memory>) -> Said {
    let used = of.map(|m| m.used() as f64 / m.total as f64);
    let committed = of.map(|m| m.committed as f64 / m.limit.max(1) as f64);
    let size = |part: fn(&Memory) -> u64| cell(of, |m| bytes(part(&m) as f64));
    let amount = cell(of, |m| {
        let (used, of) = units::out_of(m.used() as f64, m.total as f64);
        format!("{used} {of}").into()
    });
    let facts = vec![
        Fact::new(words::USAGE.text(), cell(used, percent)).at(Place::First),
        Fact::new(words::MEMORY_USED.text(), size(Memory::used)).at(Place::Main),
        Fact::new(words::MEMORY_FREE.text(), size(|m| m.available)).at(Place::Main),
        Fact::new(
            words::COMMITTED.text(),
            with_small(of, |m| {
                let share = percent(m.committed as f64 / m.limit.max(1) as f64);
                let small = words::BESIDE.with(&[&share]);
                (bytes(m.committed as f64), small)
            }),
        )
        .about(words::COMMITTED_WHAT)
        .at(Place::Main),
        Fact::new(words::MEMORY_TOTAL.text(), size(|m| m.total)),
        Fact::new(words::COMMIT_LIMIT.text(), size(|m| m.limit)),
    ];
    (
        dotted([amount, cell(used, percent)]),
        facts,
        vec![point(used), point(committed)],
    )
}

fn of_disk(of: Shown<&Disk>) -> Said {
    let active = of.and_then(|d| d.active);
    let (read, written) = (of.and_then(|d| d.read), of.and_then(|d| d.written));
    let kind = cell(of.and_then(|d| d.kind), |kind| match kind {
        Kind::Hard => words::HARD_DISK.text(),
        Kind::SolidState => words::SOLID_STATE.text(),
    });
    let size = cell(of.and_then(|d| d.size), |n| bytes(n as f64));
    let warmth = cell(of.and_then(|d| d.temperature), |t| degrees(t.now));
    let mut facts = Vec::new();
    // Of one without a name, why there is none.
    let name = of.and_then(|d| d.name.as_ref().map(|_| ()));
    if name != Shown::Value(()) {
        facts.push(Fact::new(
            words::OF_NAME.text(),
            vec![Part::State(state(why(&name)))],
        ));
    }
    facts.extend([
        Fact::new(words::ACTIVE.text(), cell(active, percent))
            .about(words::ACTIVE_WHAT)
            .at(Place::First),
        Fact::new(words::DISK_READ.text(), cell(read, bytes_a_second)).at(Place::Main),
        Fact::new(words::DISK_WRITTEN.text(), cell(written, bytes_a_second)).at(Place::Main),
        main_or_rest(Fact::new(words::TEMPERATURE.text(), warmth.clone())),
        Fact::new(words::DISK_KIND.text(), kind).stays(),
        Fact::new(words::DISK_SIZE.text(), size).stays(),
    ]);
    if let Some(from) = of
        .and_then(|d| d.temperature)
        .value()
        .and_then(|t| t.warning)
    {
        facts.push(Fact::new(
            words::WARNS_AT.text(),
            vec![Part::Own(degrees(from))],
        ));
    }
    let both = read.and_then(|read| written.map(|written| read + written));
    (
        dotted([cell(active, percent), cell(both, bytes_a_second), warmth]),
        facts,
        vec![point(active), point(read), point(written)],
    )
}

fn of_space(of: Shown<&Space>) -> Cell {
    let size = cell(of.and_then(|s| s.size), |n| bytes(n as f64));
    let free = cell(of.and_then(|s| s.free), |n| bytes(n as f64));
    both([(words::SPACE_ALL, size), (words::SPACE_FREE, free)])
}

fn of_total(of: Shown<&Networks>) -> Said {
    let hardware = of.map(|all| all.each.iter().filter(|n| n.is_hardware).count());
    if hardware == Shown::Value(0) {
        let none = || vec![Part::State(State::NoHardware)];
        let facts = vec![
            Fact::new(words::RECEIVED.text(), none())
                .about(words::TOTAL_WHAT)
                .at(Place::First),
            Fact::new(words::SENT.text(), none()).at(Place::Main),
        ];
        return (none(), facts, vec![Err(Why::NoHardware); 2]);
    }
    let (received, sent) = (of.map(|n| n.received), of.map(|n| n.sent));
    let missing = |sum: Shown<Sum>| sum.value().map_or(0, |s| s.missing);
    let rate = |sum: Shown<Sum>| sum.and_then(|s| s.sum);
    let (a, b) = (rate(received), rate(sent));
    let facts = vec![
        Fact::new(
            words::RECEIVED.text(),
            with_missing(flow(a), missing(received)),
        )
        .about(words::TOTAL_WHAT)
        .at(Place::First),
        Fact::new(words::SENT.text(), with_missing(flow(b), missing(sent))).at(Place::Main),
    ];
    (rates(a, b), facts, vec![point(a), point(b)])
}

fn rates(received: Shown<f64>, sent: Shown<f64>) -> Cell {
    both([
        (words::RECEIVED_SHORT, cell(received, bytes_a_second)),
        (words::SENT_SHORT, cell(sent, bytes_a_second)),
    ])
}

fn of_network(received: Shown<f64>, sent: Shown<f64>, is_hardware: bool) -> Said {
    let kind = match is_hardware {
        true => words::HARDWARE,
        false => words::VIRTUAL,
    };
    let facts = vec![
        Fact::new(words::RECEIVED.text(), flow(received)).at(Place::First),
        Fact::new(words::SENT.text(), flow(sent)).at(Place::Main),
        Fact::new(words::NETWORK_KIND.text(), vec![Part::Own(kind.text())]).stays(),
    ];
    (
        rates(received, sent),
        facts,
        vec![point(received), point(sent)],
    )
}

fn kind_of_card(of: &Load) -> Word {
    match is_separate(of) {
        true => words::CARD_SEPARATE,
        false => words::CARD_BUILT_IN,
    }
}

/// The share, both kinds of memory, and each engine: one the card has not is nothing that is missing.
fn points_of_card(of: Shown<&Load>) -> Vec<Point> {
    let mut points = vec![
        point(of.and_then(|l| l.usage)),
        point(of.map(|l| l.dedicated as f64)),
        point(of.map(|l| l.shared as f64)),
    ];
    points.extend(ENGINES.map(|engine| {
        point(of.and_then(|l| {
            let one = l.engines.iter().find(|(of, _)| *of == engine);
            one.map_or(Shown::Unavailable(Lack::NotProvided), |(_, share)| *share)
        }))
    }));
    points
}

/// `known`: the engines it had when it last answered.
fn of_card(of: Shown<&Load>, known: &[Engine]) -> Said {
    let usage = of.and_then(|l| l.usage);
    let load = of.value();
    // One in the processor has next to nothing of its own.
    let has_own = load.is_none_or(is_separate);
    let memory = |used: fn(&Load) -> u64, most: Option<u64>| match most {
        Some(most) => with_small(of.map(used), |used| {
            let (number, whole) = units::out_of(used as f64, most as f64);
            (number, format!(" {whole}").into())
        }),
        None => cell(of.map(used), |n| bytes(n as f64)),
    };
    let about = load.map(|l| l.about.clone());
    let dedicated = memory(|l| l.dedicated, about.as_ref().and_then(|a| a.dedicated));
    let shared = memory(|l| l.shared, about.as_ref().and_then(|a| a.shared));
    let (first, second) = match has_own {
        true => (Place::Main, Place::Rest),
        false => (Place::Rest, Place::Main),
    };
    let mut facts = vec![
        Fact::new(words::USAGE.text(), cell(usage, percent))
            .about(words::CARD_WHAT)
            .at(Place::First),
        Fact::new(words::DEDICATED.text(), dedicated).at(first),
        Fact::new(words::SHARED.text(), shared).at(second),
    ];
    let engines = match load {
        Some(load) => load.engines.clone(),
        None => {
            let lacking = |engine: &Engine| (*engine, usage);
            known.iter().map(lacking).collect()
        }
    };
    for (engine, share) in engines {
        let name = engine_name(engine).text();
        facts.push(Fact::new(name, cell(share, percent)).at(Place::Engine(engine)));
    }
    if let Some(load) = load {
        let kind = vec![Part::Own(kind_of_card(load).text())];
        facts.push(Fact::new(words::NETWORK_KIND.text(), kind).stays());
    }
    let mut warmth = Vec::new();
    match of.and_then(|l| l.sensors) {
        Shown::Value(says) => {
            let mut lacking = Vec::new();
            let share = says
                .power
                .map(|n| vec![Part::Own(percent(n)), Part::Small(words::POWER_OF.text())]);
            let own = |text: SharedString| vec![Part::Own(text)];
            warmth = says
                .temperature
                .map(|n| own(degrees(n)))
                .unwrap_or_default();
            for (name, value, what) in [
                (
                    words::TEMPERATURE,
                    says.temperature.map(|n| own(degrees(n))),
                    None,
                ),
                (
                    words::CARD_CLOCK,
                    says.clock.map(|n| own(units::megahertz(n))),
                    None,
                ),
                (words::POWER, share, Some(words::POWER_WHAT)),
            ] {
                let Some(value) = value else {
                    lacking.push(name.text());
                    continue;
                };
                let mut fact = Fact::new(name.text(), value).at(Place::Main);
                fact.what = what;
                facts.push(fact);
            }
            for (name, value) in [
                (words::HOTTEST, says.hottest.map(degrees)),
                (words::FASTEST, says.fastest.map(units::megahertz)),
            ] {
                facts.extend(value.map(|value| Fact::new(name.text(), own(value))));
            }
            if !lacking.is_empty() {
                let none = vec![Part::State(State::Unavailable(Lack::NotProvided))];
                let names: Vec<&str> = lacking.iter().map(SharedString::as_str).collect();
                facts.push(Fact::new(names.join(&words::LIST.text()).into(), none));
            }
        }
        // Once for all of them, as it is for those of them that one card has not.
        other if load.is_some() => {
            let why = vec![Part::State(state(why(&other)))];
            let names = [words::TEMPERATURE, words::CARD_CLOCK, words::POWER];
            let names = names.map(|name| name.text().to_string());
            facts.push(Fact::new(names.join(&words::LIST.text()).into(), why));
        }
        _ => (),
    }
    let mut main = vec![cell(usage, percent)];
    match load {
        Some(load) if !has_own => {
            let shared = bytes(load.shared as f64);
            main.push(vec![Part::Own(words::SHARED_SHORT.with(&[&shared]))]);
        }
        _ if !warmth.is_empty() => main.push(warmth),
        _ => (),
    }
    (dotted(main), facts, points_of_card(of))
}

fn of_battery(of: Shown<Battery>) -> Said {
    let left = cell(of.and_then(|b| b.percent), |p| percent(f64::from(p) / 100.));
    let charge = cell(of.and_then(|b| b.charge), |charge| match charge {
        Charge::Charging => words::CHARGING.text(),
        Charge::OnBattery => words::ON_BATTERY.text(),
        Charge::PluggedIn => words::PLUGGED_IN.text(),
    });
    let mut main = left.clone();
    main.push(Part::Own(words::SPACE.text()));
    main.extend(charge.iter().cloned());
    let facts = vec![
        Fact::new(words::BATTERY_LEFT.text(), left).at(Place::First),
        Fact::new(words::BATTERY_STATE.text(), charge).at(Place::Main),
    ];
    (main, facts, Vec::new())
}

/// An item as it begins.
impl Item {
    fn new(id: u32, key: Key, now: Instant) -> Item {
        let told = || Told {
            face: Face::default(),
            main: vec![Part::State(State::Reading)],
            facts: Vec::new(),
        };
        Item {
            id,
            key,
            name: None,
            number: 0,
            gone: None,
            told: [told(), told()],
            most: [None; 2],
            card: None,
            engines: Vec::new(),
            now: Vec::new(),
            series: Series::new(now),
            noted: None,
        }
    }
}

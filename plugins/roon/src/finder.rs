//! Finding music: a search in every way the words are written ([`crate::chinese`]), what was found in one list, and what is
//! played of it.
//!
//! The server answers a search with lists of kinds, songs and albums and so on, that are opened one after the other. It
//! keeps one place for each session, so each way to write the words has a session of its own, and a thread of its own that
//! walks through it. What is found remembers the way that led to it, since the keys of a list are only good while it is
//! open: to play something is to walk there again.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use lang::{tr, Text};
use serde_json::Value;

use crate::browse::{self, Answer, Item, Page, PART};
pub use crate::browse::{Act, Kind};
use crate::chinese;
use crate::ext;
use crate::link::Input;
use crate::phrase::Phrase;
use crate::tube::shelf::{CANCELLED, GUESS, LIBRARY, LIST, TASTE};
use crate::tube::OUTPUT;
use crate::{lock, Bell};

/// Of each kind at first, in each way to write the words.
const FIRST: usize = 20;

/// Said once something is at the end of the queue.
pub const QUEUED: Text = Text::new("已加入队列", "Added to Queue");
/// Of one list. Who has not seen it by then searches for it better.
const MOST: usize = 500;
/// A search asks services on the internet too.
const PATIENCE: Duration = Duration::from_secs(20);
/// Lists of one thing that lead to it.
const DEEPEST: usize = 5;

/// Something that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub kind: Kind,
    /// It has a list of its own.
    pub opens: bool,
    /// The heading it is under, in a list that has some.
    pub under: Option<String>,
    /// Why it is offered.
    pub why: Option<String>,
    way: Way,
}

/// How to get there: by which session and words, and through which lists.
#[derive(Clone, Debug, PartialEq)]
struct Way {
    slot: usize,
    text: String,
    steps: Vec<Step>,
}

impl Way {
    /// To the person's own lists.
    fn library() -> Way {
        Way {
            slot: 0,
            text: LIBRARY.into(),
            steps: vec![],
        }
    }

    fn is_library(&self) -> bool {
        self.text == LIBRARY && self.steps.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    title: String,
    subtitle: String,
    image: Option<String>,
    group: Option<Kind>,
    place: usize,
    same: Option<String>,
}

impl Step {
    fn is(&self, item: &Item) -> bool {
        if self.same.is_some() && item.same.is_some() {
            return self.same == item.same;
        }
        // How much was found of a kind may be another number each time.
        let kind = self.group.is_some() && self.group == item.group;
        self.title == item.title
            && (kind || (&self.subtitle, &self.image) == (&item.subtitle, &item.image))
    }
}

impl From<&Item> for Step {
    fn from(item: &Item) -> Step {
        Step {
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            image: item.image.clone(),
            group: item.group,
            place: item.place,
            same: item.same.clone(),
        }
    }
}

impl Entry {
    fn same(&self) -> Option<&String> {
        self.way.steps.last()?.same.as_ref()
    }

    /// It is the same thing, also where it was read once more in another language.
    pub fn is(&self, other: &Entry) -> bool {
        self == other || self.is_again(other)
    }

    /// The same by what the server calls it in every language.
    pub fn is_again(&self, other: &Entry) -> bool {
        let same = self.same().is_some() && self.same() == other.same();
        same && (self.kind, &self.under) == (other.kind, &other.under)
    }

    /// What it was found by may not find it in another language: the list it is in does, wherever that was.
    pub fn anew(&mut self) {
        let steps = &self.way.steps;
        let lists = steps.split_last().map_or(&[][..], |(_, lists)| lists);
        let is_list = |s: &Step| s.same.as_ref().is_some_and(|s| s.starts_with(LIST));
        if let Some(at) = lists.iter().rposition(is_list) {
            self.way = Way {
                slot: 0,
                text: steps[at].same.clone().unwrap_or_default(),
                steps: steps[at + 1..].to_vec(),
            };
        }
    }

    /// Writes what the server does not say itself in the language in use now.
    pub fn relabel(&mut self) {
        if let Some(step) = self.way.steps.last() {
            (self.title, self.subtitle) = (titled(&step.title), counted(&step.subtitle));
        }
    }
}

fn titled(title: &str) -> String {
    match title {
        "" => tr!("未命名", "Untitled").into(),
        title => title.into(),
    }
}

fn counted(subtitle: &str) -> String {
    browse::counted(subtitle).unwrap_or_else(|| subtitle.into())
}

/// What was found of a kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// None for what the server put before all others.
    pub kind: Option<Kind>,
    pub entries: Vec<Entry>,
    /// There is more than these, in the lists these ways lead to.
    pub more: bool,
    ways: Vec<Way>,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub text: String,
    /// Not all is there yet.
    pub busy: bool,
    /// Nothing could be asked.
    pub failed: bool,
    pub sections: Arc<Vec<Section>>,
}

/// A list that was opened from there.
#[derive(Clone, Debug)]
pub struct Opened {
    /// What it is the list of; None for all of a kind.
    pub of: Option<Entry>,
    pub kind: Option<Kind>,
    /// It is the person's own lists.
    pub own: bool,
    pub entries: Arc<Vec<Entry>>,
    pub busy: bool,
    pub failed: bool,
    /// What is there is in the language from before.
    old: bool,
    number: u64,
    ways: Vec<Way>,
}

/// What there is to say of something that was done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub text: Phrase,
    pub wrong: bool,
}

#[derive(Default)]
struct State {
    /// Counts searches and lists, so that what comes late is known.
    number: u64,
    search: Option<Search>,
    opened: Vec<Opened>,
    /// Something is about to be played, and so many songs are on their way to the end of the queue.
    acting: bool,
    adding: usize,
    /// Those that are, in the order they were asked for, and whether somebody is at it.
    line: VecDeque<(Way, String)>,
    adds: bool,
    told: Vec<Told>,
}

impl State {
    /// What was opened is called what it is in the list it is in, which may have been read once more.
    fn call_opened(&mut self) {
        for n in 0..self.opened.len() {
            let (before, rest) = self.opened.split_at_mut(n);
            let Some(of) = rest[0].of.as_mut().filter(|of| of.same().is_some()) else {
                continue;
            };
            // Not by what is still there from before.
            let search = self.search.iter().filter(|s| !s.again || s.is_good());
            let sections = search.flat_map(|s| s.sections.iter());
            let lists = before.iter().filter(|o| !o.busy && !o.old);
            let found = sections.flat_map(|s| &s.entries);
            let found = found.chain(lists.flat_map(|o| o.entries.iter()));
            if let Some(one) = found.into_iter().find(|e| e.is(of)) {
                (of.title, of.subtitle) = (one.title.clone(), one.subtitle.clone());
            }
        }
    }
}

/// A browse of a YouTube list can take many requests. It belongs to this particular
/// opening, even when another list has been opened over it in the meantime.
#[derive(Clone)]
pub struct Opening {
    state: Weak<Mutex<State>>,
    number: u64,
}

impl Opening {
    pub fn wanted(&self) -> bool {
        self.state.upgrade().is_some_and(|state| {
            // A timed-out read leaves its list open, but no longer busy.
            lock(&state)
                .opened
                .iter()
                .any(|o| o.number == self.number && o.busy)
        })
    }
}

struct Search {
    number: u64,
    text: String,
    /// Those that are not done, and those that went wrong.
    busy: usize,
    failed: usize,
    /// The sections are those from before until all of it is done.
    again: bool,
    /// By the way the words are written, and then by kind.
    found: Vec<Vec<Section>>,
    sections: Arc<Vec<Section>>,
}

impl Search {
    /// All of it is done, and something came of it.
    fn is_good(&self) -> bool {
        self.busy == 0 && self.failed < self.found.len()
    }
}

/// A session at the server.
#[derive(Default)]
struct Slot {
    place: Mutex<Place>,
    /// How many wait for it that the person waits for. A search lets them go first.
    waiting: AtomicUsize,
}

#[derive(Default)]
struct Place {
    /// What was searched for; empty when that is not known.
    text: String,
    /// The level of the list that has the kinds, and of the one that is open.
    top: u64,
    level: u64,
}

enum Stop {
    /// It is not wanted any more.
    Off,
    /// The server did not do it, or there is none.
    Failed,
    Said(Phrase),
}

#[derive(Clone)]
pub struct Finder {
    orders: Sender<Input>,
    bell: Bell,
    slots: Arc<Mutex<Vec<Arc<Slot>>>>,
    state: Arc<Mutex<State>>,
    /// Its sessions are called this. Two that are used at the same time have each their own.
    name: &'static str,
}

impl Finder {
    pub fn new(orders: Sender<Input>, bell: Bell) -> Finder {
        Finder::named("finaltools", orders, bell)
    }

    pub fn named(name: &'static str, orders: Sender<Input>, bell: Bell) -> Finder {
        Finder {
            name,
            orders,
            bell,
            slots: Arc::default(),
            state: Arc::default(),
        }
    }

    pub fn found(&self) -> Option<Found> {
        let state = lock(&self.state);
        state.search.as_ref().map(|s| Found {
            text: s.text.clone(),
            busy: s.busy > 0,
            failed: s.failed == s.found.len() && s.sections.is_empty(),
            sections: s.sections.clone(),
        })
    }

    pub fn opened(&self) -> Option<Opened> {
        lock(&self.state).opened.last().cloned()
    }

    /// How many lists were opened one after the other.
    pub fn depth(&self) -> usize {
        lock(&self.state).opened.len()
    }

    /// What there is to say since the last time.
    pub fn told(&self) -> Vec<Told> {
        std::mem::take(&mut lock(&self.state).told)
    }

    /// Nothing is searched for.
    pub fn clear(&self) {
        let mut state = lock(&self.state);
        (state.search, state.opened) = (None, Vec::new());
    }

    /// Nor is anything known of where the lists are: another answers from here on.
    pub fn forget(&self) {
        self.clear();
        // Whoever still walks in one of them does so in the one from before.
        lock(&self.slots).clear();
    }

    /// The interface is in another language: so is what is there.
    pub fn relabel(&self) {
        let all = |sections: &mut [Section]| {
            let entries = sections.iter_mut().flat_map(|s| &mut s.entries);
            entries.for_each(Entry::relabel);
        };
        let mut state = lock(&self.state);
        if let Some(search) = &mut state.search {
            search.found.iter_mut().for_each(|found| all(found));
            let sections: &mut Vec<Section> = Arc::make_mut(&mut search.sections);
            all(sections);
        }
        for opened in &mut state.opened {
            opened.of.iter_mut().for_each(Entry::relabel);
            let entries = Arc::make_mut(&mut opened.entries);
            entries.iter_mut().for_each(Entry::relabel);
        }
    }

    /// The same for what is of YouTube, which has other words for it. What is there, and how many lists were opened, stays:
    /// each is read once more, and takes the place of itself once it is there.
    pub fn anew(&self) {
        let mut state = lock(&self.state);
        let State {
            number,
            search,
            opened,
            ..
        } = &mut *state;
        for opened in opened.iter_mut() {
            *number += 1;
            (opened.number, opened.busy, opened.old) = (*number, true, true);
            Arc::make_mut(&mut opened.entries)
                .iter_mut()
                .for_each(Entry::anew);
            let same = opened.of.as_ref().and_then(Entry::same).cloned();
            if let Some(same) = same.filter(|s| s.starts_with(LIST)) {
                // It may not be among what is found in this language.
                opened.ways = vec![Way {
                    slot: 0,
                    text: same,
                    steps: vec![],
                }];
            }
            let (finder, number, ways) = (self.clone(), *number, opened.ways.clone());
            let kind = opened.kind.unwrap_or(Kind::Other);
            std::thread::spawn(move || finder.read(number, kind, ways, OUTPUT, true));
        }
        if let Some(search) = search {
            *number += 1;
            (search.number, search.again) = (*number, true);
            (search.busy, search.failed) = (1, 0);
            search.found = vec![Vec::new()];
            self.search_for(search.number, vec![search.text.clone()], OUTPUT);
        }
    }

    /// Back to the list before; false when there is none.
    pub fn back(&self) -> bool {
        lock(&self.state).opened.pop().is_some()
    }

    fn slot(&self, n: usize) -> Arc<Slot> {
        let mut slots = lock(&self.slots);
        while slots.len() <= n {
            slots.push(Arc::default());
        }
        slots[n].clone()
    }

    /// Searches in every way `text` can be written. What it finds comes bit by bit.
    pub fn search(&self, text: &str, output: &str) {
        let ways = match output {
            // The site or external provider searches the query directly.
            OUTPUT | ext::OUTPUT => vec![text.to_string()],
            _ => chinese::ways(text),
        };
        let number = {
            let mut state = lock(&self.state);
            state.number += 1;
            state.opened.clear();
            state.search = Some(Search {
                number: state.number,
                text: text.into(),
                busy: ways.len(),
                failed: 0,
                again: false,
                found: vec![Vec::new(); ways.len()],
                sections: Arc::default(),
            });
            state.number
        };
        self.search_for(number, ways, output);
    }

    fn search_for(&self, number: u64, ways: Vec<String>, output: &str) {
        for (n, text) in ways.into_iter().enumerate() {
            let (finder, output) = (self.clone(), output.to_string());
            std::thread::spawn(move || {
                let done = finder.search_one(number, n, &text, &output);
                finder.change(number, |search| {
                    search.busy -= 1;
                    search.failed += usize::from(done.is_err());
                });
            });
        }
    }

    fn wanted(&self, number: u64) -> bool {
        let state = lock(&self.state);
        state.search.as_ref().is_some_and(|s| s.number == number)
    }

    fn change(&self, number: u64, how: impl FnOnce(&mut Search)) {
        let mut state = lock(&self.state);
        if let Some(search) = state.search.as_mut().filter(|s| s.number == number) {
            how(search);
            if search.is_good() || !search.again {
                search.sections = Arc::new(together(&search.found));
            }
            state.call_opened();
            drop(state);
            (self.bell)();
        }
    }

    fn search_one(&self, number: u64, n: usize, text: &str, output: &str) -> Result<(), Stop> {
        let slot = self.slot(n);
        let wanted = || self.wanted(number);
        let way = |steps| Way {
            slot: n,
            text: text.into(),
            steps,
        };
        let walk = || self.walk(n, &slot, output, false, &wanted);
        let first = {
            let mut walk = walk();
            walk.search(text)?;
            walk.all()?
        };
        let (mut groups, tops): (Vec<Item>, Vec<Item>) =
            first.into_iter().partition(|i| i.group.is_some());
        let tops = entries(&tops, Kind::Other, &way(vec![]));
        let mut good = !tops.is_empty() || groups.is_empty();
        if !tops.is_empty() {
            let top = Section {
                kind: None,
                entries: tops,
                more: false,
                ways: vec![way(vec![])],
            };
            self.change(number, |s| s.found[n].push(top));
        }
        groups.sort_by_key(|g| g.group);
        for group in &groups {
            let Some(kind) = group.group else { continue };
            let way = way(vec![group.into()]);
            // Let go after each, for what the person wants meanwhile.
            let mut walk = walk();
            let mut read = || {
                walk.go(&way)?;
                let mut page = walk.load(0, FIRST)?;
                loop {
                    let entries = entries(&page.items, kind, &way);
                    match page.next.filter(|n| *n < MOST) {
                        // There may be only headers so far.
                        Some(next) if entries.is_empty() => page = walk.load(next, FIRST)?,
                        _ => return Ok((entries, page.next.is_some())),
                    }
                }
            };
            let (entries, more) = match read() {
                Ok(read) => read,
                Err(Stop::Off) => return Err(Stop::Off),
                // The others may work.
                Err(_) => continue,
            };
            drop(walk);
            good = true;
            let section = Section {
                kind: Some(kind),
                more,
                entries,
                ways: vec![way],
            };
            if !section.entries.is_empty() {
                self.change(number, |s| s.found[n].push(section));
            }
        }
        match good {
            true => Ok(()),
            false => Err(Stop::Failed),
        }
    }

    /// Opens the list of `entry`.
    pub fn open(&self, entry: &Entry, output: &str) {
        let kind = match entry.kind {
            Kind::Album | Kind::Playlist => Kind::Track,
            Kind::Artist => Kind::Album,
            _ => Kind::Other,
        };
        let ways = vec![entry.way.clone()];
        self.open_ways(Some(entry.clone()), Some(kind), ways, output);
    }

    /// Opens all there is of a section.
    pub fn open_all(&self, section: &Section, output: &str) {
        self.open_ways(None, section.kind, section.ways.clone(), output);
    }

    /// Opens the person's own lists at YouTube, and nothing else.
    pub fn library(&self, output: &str) {
        self.clear();
        self.open_ways(None, Some(Kind::Playlist), vec![Way::library()], output);
    }

    /// Opens songs that the person may like, the list of them with this number, and nothing else.
    pub fn guess(&self, number: u64, output: &str) {
        self.clear();
        self.open_ways(None, Some(Kind::Track), vec![guessed(number)], output);
    }

    /// Opens what is known of what the person likes to hear, and nothing else.
    pub fn taste(&self, output: &str) {
        self.clear();
        let way = Way {
            slot: 0,
            text: TASTE.into(),
            steps: vec![],
        };
        // The songs in it are songs all the same.
        self.open_ways(None, Some(Kind::Artist), vec![way], output);
    }

    /// Plays all of them.
    pub fn play_guess(&self, number: u64, output: &str) {
        self.act_on(guessed(number), Act::Now, output);
    }

    fn open_ways(&self, of: Option<Entry>, kind: Option<Kind>, ways: Vec<Way>, output: &str) {
        let number = {
            let mut state = lock(&self.state);
            state.number += 1;
            let number = state.number;
            state.opened.push(Opened {
                kind,
                own: ways.iter().any(Way::is_library),
                entries: Arc::default(),
                busy: true,
                failed: false,
                old: false,
                number,
                ways: ways.clone(),
                of,
            });
            number
        };
        let (finder, output) = (self.clone(), output.to_string());
        let kind = kind.unwrap_or(Kind::Other);
        std::thread::spawn(move || finder.read(number, kind, ways, &output, false));
    }

    /// The person's own lists may be others by now. Those that are there stay until it is known. Nothing while one of them is
    /// open.
    pub fn library_again(&self, output: &str) {
        let number = {
            let mut state = lock(&self.state);
            let [own] = state.opened.as_mut_slice() else {
                return;
            };
            if !own.own || own.busy {
                return;
            }
            (own.busy, own.failed) = (true, false);
            own.number
        };
        let (finder, output) = (self.clone(), output.to_string());
        let ways = vec![Way::library()];
        std::thread::spawn(move || finder.read(number, Kind::Playlist, ways, &output, true));
    }

    /// `again` where it was read before, and what the site answered then is not wanted.
    fn read(&self, number: u64, kind: Kind, ways: Vec<Way>, output: &str, again: bool) {
        let opening = Opening {
            state: Arc::downgrade(&self.state),
            number,
        };
        let wanted = || opening.wanted();
        let change = |how: &dyn Fn(&mut Opened)| {
            let mut state = lock(&self.state);
            if let Some(opened) = state.opened.iter_mut().find(|o| o.number == number) {
                how(opened);
                state.call_opened();
                drop(state);
                (self.bell)();
            }
        };
        let mut found: Vec<Vec<Entry>> = vec![Vec::new(); ways.len()];
        let mut good = false;
        let mut all = Arc::default();
        for (n, mut way) in ways.into_iter().enumerate() {
            let slot = self.slot(way.slot);
            let mut walk = self.walk(way.slot, &slot, output, true, &wanted);
            walk.opening = Some(&opening);
            if again || way.is_library() {
                // The ones from last time may be another person's, or fewer than there are.
                walk.place.text.clear();
            }
            let of_one = lock(&self.state)
                .opened
                .iter()
                .any(|o| o.number == number && o.of.is_some());
            let mut read = || {
                walk.go(&way)?;
                let mut page = walk.load(0, PART)?;
                for _ in 0..DEEPEST {
                    // A lone song is what the person looks for, and what can be done with it is no list of music.
                    let Some(only) = page.only().filter(|i| of_one && i.list) else {
                        break;
                    };
                    let step = Step::from(only);
                    walk.enter(only)?;
                    way.steps.push(step);
                    page = walk.load(0, PART)?;
                }
                loop {
                    found[n].extend(entries(&page.items, kind, &way));
                    all = Arc::new(mixed(&found));
                    change(&|o| {
                        // What is there from before is not to become less and then more.
                        if all.len() >= o.entries.len() {
                            o.entries = all.clone();
                        }
                    });
                    let Some(next) = page.next.filter(|n| *n < MOST) else {
                        return Ok(());
                    };
                    page = walk.load(next, PART)?;
                }
            };
            match read() {
                Ok(()) => good = true,
                Err(Stop::Off) => return,
                Err(_) => {}
            }
        }
        change(&|o| {
            if good {
                (o.entries, o.old) = (all.clone(), false);
            }
            (o.busy, o.failed) = (false, !good && o.entries.is_empty());
        });
    }

    /// Does something with `entry` in the zone of `output`. Nothing while something else is about to be done, but for one more
    /// song at the end of the queue: many are put there one after the other.
    pub fn act(&self, entry: &Entry, act: Act, output: &str) {
        self.act_on(entry.way.clone(), act, output);
    }

    fn act_on(&self, way: Way, act: Act, output: &str) {
        let (finder, output) = (self.clone(), output.to_string());
        let mut state = lock(&self.state);
        if act != Act::Queue {
            if !std::mem::replace(&mut state.acting, true) {
                std::thread::spawn(move || finder.do_it(way, act, output));
            }
            return;
        }
        state.adding += 1;
        state.line.push_back((way, output));
        if !std::mem::replace(&mut state.adds, true) {
            // One after the other: they are to be in the queue as they were asked for.
            std::thread::spawn(move || loop {
                let next = {
                    let mut state = lock(&finder.state);
                    let next = state.line.pop_front();
                    state.adds = next.is_some();
                    next
                };
                let Some((way, output)) = next else { return };
                finder.do_it(way, act, output);
            });
        }
    }

    /// The person may be about to play `entry`. To walk there is what tells it. Only local sources need this: a server has all it needs.
    pub fn look_at(&self, entry: &Entry, output: &str) {
        if !matches!(output, OUTPUT | ext::OUTPUT)
            || entry.kind != Kind::Track
            || entry.opens
            || self.acting()
        {
            return;
        }
        let (finder, way, output) = (self.clone(), entry.way.clone(), output.to_string());
        std::thread::spawn(move || {
            let slot = finder.slot(way.slot);
            let wanted = || !finder.acting();
            let _ = finder
                .walk(way.slot, &slot, &output, false, &wanted)
                .go(&way);
        });
    }

    fn do_it(&self, way: Way, act: Act, output: String) {
        let finder = self;
        {
            let slot = finder.slot(way.slot);
            let done = finder
                .walk(way.slot, &slot, &output, true, &|| true)
                .act(&way, act);
            let (text, wrong) = match (done, act) {
                // What plays is seen.
                (Ok(()), Act::Now) => (Phrase::default(), false),
                (Ok(()), Act::Next) => (Text::new("已排到下一首", "Playing next").into(), false),
                (Ok(()), Act::Queue) => (QUEUED.into(), false),
                (Ok(()), Act::Shuffle) => (Text::new("正在随机播放", "Shuffling").into(), false),
                (Ok(()), Act::Radio) if output == OUTPUT => (
                    Text::new("正在放类似的音乐", "Playing similar music").into(),
                    false,
                ),
                (Ok(()), Act::Radio) => (
                    Text::new("已开始 Roon Radio", "Roon Radio started").into(),
                    false,
                ),
                (Ok(()), Act::Love) => (
                    Text::new("已记住你喜欢这首", "Added to Favorites").into(),
                    false,
                ),
                (Ok(()), Act::Unlove) => (
                    Text::new("已从喜欢的歌里移除", "Removed from Favorites").into(),
                    false,
                ),
                (Ok(()), Act::Never) => (
                    Text::new("以后不再推荐这首", "This song won’t be recommended again").into(),
                    false,
                ),
                (Ok(()), Act::Allow) => (
                    Text::new("以后可以再推荐这首", "This song can be recommended again").into(),
                    false,
                ),
                // What is asked next says it.
                (Ok(()), Act::Save) => (Phrase::default(), false),
                (Err(Stop::Said(why)), _) => (why, true),
                (Err(_), _) if output == OUTPUT => (
                    Text::new("没有做到，请再试一次", "That didn’t work. Try again").into(),
                    true,
                ),
                (Err(_), _) => (
                    Text::new("Roon 没有执行这个操作", "Roon didn’t do that").into(),
                    true,
                ),
            };
            {
                let mut state = lock(&finder.state);
                if act == Act::Queue {
                    state.adding -= 1;
                } else {
                    state.acting = false;
                }
                if !text.is_empty() {
                    state.told.push(Told { text, wrong });
                }
            }
            (finder.bell)();
        }
    }

    /// Something is about to be played.
    pub fn acting(&self) -> bool {
        let state = lock(&self.state);
        state.acting || state.adding > 0
    }

    /// The session, once nobody else walks in it.
    fn walk<'a>(
        &'a self,
        n: usize,
        slot: &'a Slot,
        output: &'a str,
        first: bool,
        wanted: &'a dyn Fn() -> bool,
    ) -> Walk<'a> {
        let place = if first {
            slot.waiting.fetch_add(1, Ordering::Relaxed);
            let place = lock(&slot.place);
            slot.waiting.fetch_sub(1, Ordering::Relaxed);
            place
        } else {
            while slot.waiting.load(Ordering::Relaxed) > 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            lock(&slot.place)
        };
        Walk {
            orders: &self.orders,
            session: match n {
                0 => self.name.into(),
                n => format!("{}-{n}", self.name),
            },
            output,
            place,
            wanted,
            opening: None,
        }
    }
}

struct Walk<'a> {
    orders: &'a Sender<Input>,
    session: String,
    output: &'a str,
    place: MutexGuard<'a, Place>,
    wanted: &'a dyn Fn() -> bool,
    opening: Option<&'a Opening>,
}

impl Walk<'_> {
    fn call(&mut self, method: &'static str, body: Value) -> Result<Value, Stop> {
        if !(self.wanted)() {
            return Err(Stop::Off);
        }
        let (answer, answered) = channel();
        let item = self.output == OUTPUT && self.opening.is_some() && body["item_key"].is_string();
        let call = Input::Call {
            method,
            opening: self
                .opening
                .filter(|_| item || body["input"] == LIBRARY)
                .cloned(),
            body,
            answer,
        };
        let _ = self.orders.send(call);
        let reply = answered.recv_timeout(PATIENCE).map_err(|_| {
            // Where the server is now is not known.
            self.place.text.clear();
            Stop::Failed
        })?;
        if item && reply["action"] == CANCELLED {
            return Err(Stop::Off);
        }
        Ok(reply)
    }

    fn step(&mut self, body: Value) -> Result<Answer, Stop> {
        let answer = browse::answer(&self.call("browse", body)?);
        if let Answer::List(level) = answer {
            self.place.level = level;
        }
        Ok(answer)
    }

    /// The same where only a list is of use.
    fn list_after(&mut self, body: Value) -> Result<u64, Stop> {
        match self.step(body)? {
            Answer::List(level) => Ok(level),
            // It did something instead, and is not to do it once more.
            Answer::Done if self.output == OUTPUT => Err(Stop::Failed),
            Answer::Done => Err(Stop::Said(
                Text::new("Roon 没有打开它", "Roon couldn’t open it").into(),
            )),
            Answer::Said { text, .. } => Err(Stop::Said(text.into())),
        }
    }

    fn search(&mut self, text: &str) -> Result<(), Stop> {
        self.place.text.clear();
        self.place.top = self.list_after(browse::search(&self.session, self.output, text))?;
        self.place.text = text.into();
        Ok(())
    }

    /// A part of the list that is open, and nothing of what comes after [`MOST`].
    fn load(&mut self, from: usize, count: usize) -> Result<Page, Stop> {
        let count = count.min(MOST.saturating_sub(from));
        let body = browse::load(&self.session, self.place.level, from, count);
        browse::page(&self.call("load", body)?, from).ok_or(Stop::Failed)
    }

    /// The list that is open, up to [`MOST`].
    fn all(&mut self) -> Result<Vec<Item>, Stop> {
        let mut items = Vec::new();
        let mut from = Some(0);
        while let Some(at) = from {
            let page = self.load(at, PART)?;
            items.extend(page.items);
            from = page.next.filter(|n| *n < MOST);
        }
        Ok(items)
    }

    fn enter(&mut self, item: &Item) -> Result<(), Stop> {
        if item.does {
            return Err(Stop::Failed);
        }
        let key = item.key.as_ref().ok_or(Stop::Failed)?;
        self.list_after(browse::open(&self.session, self.output, key))?;
        Ok(())
    }

    /// Opens the list a way leads to, from wherever it is. When that is not where it was, once more from the search on.
    fn go(&mut self, way: &Way) -> Result<(), Stop> {
        if self.place.text == way.text {
            match self.go_on(way) {
                Err(Stop::Failed) => {}
                done => return done,
            }
        }
        self.search(&way.text)?;
        self.go_on(way)
    }

    fn go_on(&mut self, way: &Way) -> Result<(), Stop> {
        let back = self.place.level.saturating_sub(self.place.top);
        if back > 0 {
            self.list_after(browse::back(&self.session, self.output, back))?;
        }
        for step in &way.steps {
            let near = self.load(step.place, 1)?;
            let mut item = near.items.into_iter().find(|i| step.is(i));
            if item.is_none() {
                // The list is another by now. Where it was, nobody could tell it from one that looks the same; here it may
                // be any of them.
                let mut same = self.all()?.into_iter().filter(|i| step.is(i));
                item = same.next();
                if step.same.is_none() && same.next().is_some() {
                    let why = Text::new(
                        "有几个看起来一样的，请重新搜索后再选",
                        "Several items look the same. Search again, then choose one",
                    );
                    return Err(Stop::Said(why.into()));
                }
            }
            self.enter(&item.ok_or(Stop::Failed)?)?;
        }
        Ok(())
    }

    fn act(&mut self, way: &Way, act: Act) -> Result<(), Stop> {
        self.go(way)?;
        for _ in 0..DEEPEST {
            let mut page = self.load(0, PART)?;
            let mut on = page.only().cloned();
            let found = loop {
                if let Some(item) = page.items.iter().find(|i| i.act == Some(act)) {
                    break Some(item.clone());
                }
                if let Some(whole) = page.items.iter().find(|i| i.whole) {
                    // This is a list of music, and all of it need not be read.
                    on = Some(whole.clone());
                    break None;
                }
                match page.next.filter(|n| *n < MOST) {
                    Some(next) => page = self.load(next, PART)?,
                    None => break None,
                }
            };
            if let Some(item) = found {
                let key = item.key.as_ref().ok_or(Stop::Failed)?;
                let done = self.step(browse::open(&self.session, self.output, key))?;
                return match done {
                    Answer::Said { text, error: true } => Err(Stop::Said(text.into())),
                    _ => Ok(()),
                };
            }
            let Some(on) = on else { break };
            self.enter(&on)?;
        }
        let why = match self.output {
            OUTPUT => Text::new("里面没有能播放的歌", "Nothing in it can be played"),
            _ => Text::new("Roon 不能对它这样做", "Roon can’t do that with this item"),
        };
        Err(Stop::Said(why.into()))
    }
}

/// Those that can be opened or played. What does something at once has no place among music, and the kinds that a search
/// leads to are sections of their own.
fn guessed(number: u64) -> Way {
    Way {
        slot: 0,
        text: format!("{GUESS}{number}"),
        steps: vec![],
    }
}

fn entries(items: &[Item], kind: Kind, list: &Way) -> Vec<Entry> {
    let top = list.steps.is_empty();
    let music = |i: &&Item| i.key.is_some() && !i.whole && !i.does && !(top && i.group.is_some());
    let music = items.iter().filter(music);
    music.map(|i| entry(i, kind, list)).collect()
}

fn entry(item: &Item, kind: Kind, list: &Way) -> Entry {
    let mut way = list.clone();
    way.steps.push(item.into());
    Entry {
        title: titled(&item.title),
        subtitle: counted(&item.subtitle),
        image: item.image.clone(),
        // A list of an artist's albums has the songs in it that are on none.
        kind: if item.acts { Kind::Track } else { kind },
        opens: !item.acts && kind != Kind::Track,
        under: item.under.clone(),
        why: item.why.clone(),
        way,
    }
}

/// What was found in each way to write the words as one: the best of each first, and each thing once.
fn mixed(found: &[Vec<Entry>]) -> Vec<Entry> {
    let mut all: Vec<Entry> = Vec::new();
    let longest = found.iter().map(Vec::len).max().unwrap_or(0);
    // How often each is there so far, in all and in each list. One list may have two songs of the same name.
    let mut seen: HashMap<_, (usize, Vec<usize>)> = HashMap::new();
    for n in 0..longest {
        for (list, entry) in found.iter().enumerate() {
            let Some(entry) = entry.get(n) else { continue };
            let same = (&entry.title, &entry.subtitle, &entry.image, entry.kind);
            let (taken, own) = seen
                .entry(same)
                .or_insert_with(|| (0, vec![0; found.len()]));
            own[list] += 1;
            if own[list] > *taken {
                *taken += 1;
                all.push(entry.clone());
            }
        }
    }
    all
}

fn together(found: &[Vec<Section>]) -> Vec<Section> {
    let mut kinds: Vec<Option<Kind>> = found.iter().flatten().map(|s| s.kind).collect();
    kinds.sort();
    kinds.dedup();
    let section = |kind: Option<Kind>| {
        let of: Vec<&Section> = found.iter().flatten().filter(|s| s.kind == kind).collect();
        let entries: Vec<Vec<Entry>> = of.iter().map(|s| s.entries.clone()).collect();
        Section {
            kind,
            entries: mixed(&entries),
            more: of.iter().any(|s| s.more),
            ways: of.iter().flat_map(|s| s.ways.clone()).collect(),
        }
    };
    kinds.into_iter().map(section).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::library::{Library, Song};
    use serde_json::json;
    use std::time::Instant;

    pub const SONGS: [Song; 9] = [
        ("夜曲", "周杰倫", "十一月的蕭邦", 226, "1"),
        ("髮如雪", "周杰倫", "十一月的蕭邦", 299, "1"),
        ("晴天", "周杰伦", "叶惠美", 269, "2"),
        ("东风破", "周杰伦", "叶惠美", 315, "2"),
        ("发现", "陈默", "同心圆", 200, "3"),
        ("月光码头", "林夜", "潮汐以后", 254, "4"),
        ("月光", "林夜", "潮汐以后", 231, "4"),
        ("月光", "林夜", "潮汐以后", 300, "4"),
        ("Moonlight", "Miles", "Blue", 300, "5"),
    ];

    /// A finder whose calls the library answers.
    pub fn with(songs: &[Song]) -> (Finder, Arc<Mutex<Library>>) {
        let library = Arc::new(Mutex::new(Library::new(songs)));
        let (orders, inputs) = channel();
        let own = library.clone();
        std::thread::spawn(move || {
            for input in inputs {
                let Input::Call {
                    method,
                    body,
                    answer,
                    ..
                } = input
                else {
                    continue;
                };
                if let Some(body) = lock(&own).answer(method, &body) {
                    let _ = answer.send(body);
                }
            }
        });
        (Finder::new(orders, Arc::new(|| ())), library)
    }

    fn until<T>(mut is: impl FnMut() -> Option<T>) -> T {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(is) = is() {
                return is;
            }
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn search(finder: &Finder, text: &str) -> Found {
        finder.search(text, "o1");
        until(|| finder.found().filter(|f| !f.busy))
    }

    fn list(finder: &Finder) -> Opened {
        until(|| finder.opened().filter(|o| !o.busy))
    }

    fn act(finder: &Finder, entry: &Entry, act: Act) -> Vec<Told> {
        finder.act(entry, act, "o1");
        until(|| (!finder.acting()).then_some(()));
        finder.told()
    }

    fn titles(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.title.as_str()).collect()
    }

    fn of(found: &Found, kind: Kind) -> Vec<&str> {
        let section = found.sections.iter().find(|s| s.kind == Some(kind));
        section.map_or(vec![], |s| titles(&s.entries))
    }

    #[test]
    fn a_retained_library_is_wanted_only_by_its_own_finder() {
        let (orders, inputs) = channel();
        let one = Finder::new(orders.clone(), Arc::new(|| ()));
        let two = Finder::named("lists", orders, Arc::new(|| ()));
        let pending = |finder: &Finder| {
            finder.library(OUTPUT);
            let Input::Call {
                opening: Some(opening),
                answer,
                ..
            } = inputs.recv_timeout(Duration::from_secs(10)).unwrap()
            else {
                panic!()
            };
            (opening, answer)
        };
        let (first, _reply) = pending(&one);
        let (second, reply) = pending(&two);
        one.clear();
        assert!(!first.wanted());
        two.open_ways(None, None, Vec::new(), OUTPUT);
        assert!(second.wanted());
        assert!(two.back());
        assert!(second.wanted());
        // A disconnected call, like a timeout, leaves a failed list on screen.
        drop(reply);
        assert!(list(&two).failed);
        assert!(!second.wanted());
    }

    #[test]
    fn both_scripts_are_found_at_once() {
        for typed in ["周杰伦", "周杰倫"] {
            let (finder, library) = with(&SONGS);
            let found = search(&finder, typed);
            assert!(!found.failed);
            let mut artists = of(&found, Kind::Artist);
            artists.sort();
            assert_eq!(artists, ["周杰伦", "周杰倫"]);
            assert_eq!(of(&found, Kind::Track).len(), 4);
            assert_eq!(of(&found, Kind::Album).len(), 2);
            let kinds: Vec<_> = found.sections.iter().map(|s| s.kind.unwrap()).collect();
            assert_eq!(kinds, [Kind::Track, Kind::Album, Kind::Artist]);
            // What was typed comes first.
            assert_eq!(found.sections[2].entries[0].title, typed);
            assert!(lock(&library).searched.contains(&typed.to_string()));
        }
        let (finder, _) = with(&SONGS);
        let found = search(&finder, "发");
        let mut songs = of(&found, Kind::Track);
        songs.sort();
        assert_eq!(songs, ["发现", "髮如雪"]);
    }

    #[test]
    fn one_way_to_write_it_is_one_search_and_each_is_there_once() {
        let (finder, library) = with(&SONGS);
        let found = search(&finder, "月光");
        assert_eq!(lock(&library).searched, ["月光"]);
        // Two songs of one name are two.
        assert_eq!(of(&found, Kind::Track), ["月光码头", "月光", "月光"]);
        // Both ways find it, for its artist and for its name.
        let songs = [("周杰伦 周杰倫", "A", "B", 1, "1")];
        let (finder, _) = with(&songs);
        let found = search(&finder, "周杰伦");
        assert_eq!(of(&found, Kind::Track), ["周杰伦 周杰倫"]);
    }

    #[test]
    fn as_many_of_a_name_as_the_list_with_the_most() {
        let entry = |slot, title: &str| {
            let item = json!({"title": title, "item_key": "k"});
            let page = browse::page(&json!({"items": [item]}), 0).unwrap();
            let way = Way {
                slot,
                text: String::new(),
                steps: vec![],
            };
            entry(&page.items[0], Kind::Track, &way)
        };
        let one = vec![entry(0, "A"), entry(0, "B")];
        let two = vec![entry(1, "A"), entry(1, "A"), entry(1, "C")];
        assert_eq!(
            titles(&mixed(&[one.clone(), two.clone()])),
            ["A", "B", "A", "C"]
        );
        assert_eq!(titles(&mixed(&[two, one])), ["A", "A", "B", "C"]);
    }

    #[test]
    fn what_looks_the_same_is_not_taken_for_it() {
        let song = |cover| ("歌", "A", "B", 1, cover);
        let play = |then: &[Song]| {
            let (finder, library) = with(&[song("1"), song("2")]);
            let first = search(&finder, "歌").sections[0].entries[0].clone();
            let mut changed = Library::new(then);
            changed.identify_by_cover = true;
            *lock(&library) = changed;
            let told = act(&finder, &first, Act::Now);
            let done = lock(&library).done.clone();
            (told.first().map(|t| t.text.contains("重新搜索")), done)
        };
        let correct = (None, vec![String::from("Play Now: 1")]);
        assert_eq!(play(&[song("2"), song("1")]), correct);
        assert_eq!(play(&[song("2")]), (Some(false), vec![]));
        // Any of the two may be it.
        let twice = [song("2"), song("1"), song("1")];
        assert_eq!(play(&twice), (Some(true), vec![]));
        // More was found than before.
        assert_eq!(play(&[song("1"), song("2"), song("3")]), correct);
    }

    #[test]
    fn nothing_found_is_not_a_failure() {
        let (finder, _) = with(&SONGS);
        let found = search(&finder, "zzz");
        assert!(found.sections.is_empty() && !found.failed);
        // With no server there is no answer.
        let (orders, inputs) = channel();
        drop(inputs);
        let finder = Finder::new(orders, Arc::new(|| ()));
        assert!(search(&finder, "周杰伦").failed);
        finder.clear();
        assert!(finder.found().is_none());
        // Nor when it went away with only the kinds told.
        let (finder, library) = with(&SONGS);
        lock(&library).shut = true;
        assert!(search(&finder, "月光").failed);
        lock(&library).direct = 1;
        let found = search(&finder, "月光");
        assert!(!found.failed && found.sections.len() == 1);
    }

    #[test]
    fn a_song_is_played_whatever_was_opened_since() {
        let (finder, library) = with(&SONGS);
        let found = search(&finder, "周杰伦");
        let entry = |found: &Found, kind, title: &str| {
            let section = found.sections.iter().find(|s| s.kind == Some(kind));
            let mut entries = section.unwrap().entries.iter();
            entries.find(|e| e.title == title).unwrap().clone()
        };
        let songs = ["夜曲", "晴天"].map(|t| entry(&found, Kind::Track, t));
        assert_eq!(act(&finder, &songs[0], Act::Now), []);
        let told = act(&finder, &songs[1], Act::Next);
        assert_eq!((&*told[0].text, told[0].wrong), ("已排到下一首", false));
        // Its session searched for something else in the meantime.
        search(&finder, "Moon");
        act(&finder, &songs[1], Act::Queue);
        let done = ["Play Now: 夜曲", "Add Next: 晴天", "Queue: 晴天"];
        assert_eq!(lock(&library).done, done);
        let album = entry(&found, Kind::Album, "叶惠美");
        act(&finder, &album, Act::Shuffle);
        assert_eq!(lock(&library).done.pop().unwrap(), "Shuffle: 叶惠美");
        // One that is there no more.
        *lock(&library) = Library::new(&SONGS[4..]);
        let told = act(&finder, &songs[0], Act::Now);
        assert!(told[0].wrong && lock(&library).done.is_empty());
    }

    #[test]
    fn lists_open_from_each_other_and_close_again() {
        let (finder, library) = with(&SONGS);
        let found = search(&finder, "周杰倫");
        let artists = found.sections.iter().find(|s| s.kind == Some(Kind::Artist));
        let artist = &artists.unwrap().entries[0];
        assert!(artist.opens);
        assert_eq!(artist.subtitle, "1 张专辑");
        finder.open(artist, "o1");
        let albums = list(&finder);
        assert_eq!(titles(&albums.entries), ["十一月的蕭邦"]);
        assert!(albums.entries[0].opens);
        finder.open(&albums.entries[0], "o1");
        let songs = list(&finder);
        assert_eq!(titles(&songs.entries), ["夜曲", "髮如雪"]);
        assert!(!songs.entries[0].opens);
        act(&finder, &songs.entries[1], Act::Now);
        assert_eq!(lock(&library).done, ["Play Now: 髮如雪"]);
        assert!(finder.back());
        assert_eq!(titles(&list(&finder).entries), ["十一月的蕭邦"]);
        assert!(finder.back() && !finder.back());
        // All of a kind, from both ways to write it.
        let tracks = found.sections.iter().find(|s| s.kind == Some(Kind::Track));
        finder.open_all(tracks.unwrap(), "o1");
        let all = list(&finder);
        assert_eq!((all.of, all.entries.len()), (None, 4));
        // Another search closes them.
        search(&finder, "月光");
        assert!(finder.opened().is_none());
    }

    #[test]
    fn a_long_list_comes_whole() {
        let name = |n: usize| -> &'static str { Box::leak(format!("歌 {n}").into_boxed_str()) };
        let songs: Vec<Song> = (0..250).map(|n| (name(n), "A", "B", 1, "1")).collect();
        let (finder, _) = with(&songs);
        let found = search(&finder, "歌");
        let section = &found.sections[0];
        assert_eq!((section.entries.len(), section.more), (FIRST, true));
        finder.open_all(section, "o1");
        assert_eq!(list(&finder).entries.len(), 250);
        finder.back();
        finder.open_all(section, "o1");
        let last = list(&finder).entries[249].clone();
        assert_eq!(last.title, "歌 249");
    }

    #[test]
    fn a_server_may_give_less_than_it_was_asked_for() {
        let name = |n: usize| -> &'static str { Box::leak(format!("歌 {n}").into_boxed_str()) };
        let songs: Vec<Song> = (0..150).map(|n| (name(n), "A", "B", 1, "1")).collect();
        let (finder, library) = with(&songs);
        (lock(&library).part, lock(&library).direct) = (40, 150);
        // The kinds come after what the server puts before them.
        let found = search(&finder, "歌");
        let first = &found.sections[0];
        assert_eq!((first.kind, first.entries.len()), (None, 150));
        // They can be seen all, without the kinds.
        finder.open_all(first, "o1");
        let all = list(&finder);
        assert_eq!((all.kind, all.entries.len()), (None, 150));
        finder.back();
        finder.open_all(&found.sections[1], "o1");
        let all = list(&finder).entries;
        assert_eq!(all.len(), 150);
        assert!((0..150).all(|n| all[n].title == name(n)));
    }

    #[test]
    fn what_comes_later_in_a_list_is_found_too() {
        let (finder, library) = with(&SONGS);
        (lock(&library).part, lock(&library).headers) = (2, 5);
        let found = search(&finder, "月光");
        assert_eq!(of(&found, Kind::Track)[..], ["月光码头"]);
        assert!(found.sections[0].more);
        // It is the third thing that can be done with it.
        let song = &found.sections[0].entries[0];
        act(&finder, song, Act::Queue);
        assert_eq!(lock(&library).done, ["Queue: 月光码头"]);
    }

    #[test]
    fn songs_are_queued_in_the_order_they_were_asked_for() {
        let name = |n: usize| -> &'static str { Box::leak(format!("歌 {n}").into_boxed_str()) };
        let songs: Vec<Song> = (0..12).map(|n| (name(n), "A", "B", 1, "1")).collect();
        let (finder, library) = with(&songs);
        let found = search(&finder, "歌");
        let entries = &found.sections[0].entries;
        entries.iter().for_each(|e| finder.act(e, Act::Queue, "o1"));
        until(|| (!finder.acting()).then_some(()));
        let asked: Vec<_> = entries
            .iter()
            .map(|e| format!("Queue: {}", e.title))
            .collect();
        assert_eq!(lock(&library).done, asked);
    }

    #[test]
    fn a_list_has_an_end_that_is_not_passed() {
        let name = |n: usize| -> &'static str { Box::leak(format!("歌 {n}").into_boxed_str()) };
        let songs: Vec<Song> = (0..600).map(|n| (name(n), "A", "B", 1, "1")).collect();
        let (finder, library) = with(&songs);
        lock(&library).part = 40;
        let found = search(&finder, "歌");
        finder.open_all(&found.sections[0], "o1");
        assert_eq!(list(&finder).entries.len(), MOST);
    }

    #[test]
    fn a_lone_song_is_there_to_be_played() {
        let (finder, library) = with(&[("歌", "A", "专辑", 1, "1")]);
        lock(&library).plain = true;
        let found = search(&finder, "专辑");
        finder.open(&found.sections[0].entries[0], "o1");
        let songs = list(&finder).entries;
        assert_eq!(titles(&songs), ["歌"]);
        act(&finder, &songs[0], Act::Now);
        assert_eq!(lock(&library).done, ["Play Now: 歌"]);
    }
}

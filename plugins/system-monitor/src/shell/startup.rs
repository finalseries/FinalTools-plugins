//! The page of what is started when the person signs in (07): when its places are read, what the person does there, and
//! what is said of that. What the rows are is decided in [`crate::startup::table`], and what is done to one of them in
//! [`crate::startup::change`]; [`view`] draws the page.

#[cfg(test)]
mod tests;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, SharedString, Task, Window};

use super::acts::why_not_done;
use super::listed::List;
use super::saying::Saying;
use super::{Letter, Page, Question, Shell, READY};
use crate::acts;
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::sys::device::Power;
use crate::metrics::sys::file::{NotRead, Unread};
use crate::originals::NotCleared;
use crate::processes::field::State as Lacking;
use crate::source::{Lack, Shown};
use crate::startup::change::{Ask, Outcome, Seen, Why};
use crate::startup::hub::{Did, Do, Hub, Row, Snapshot, Told, With};
use crate::startup::item::{Locked, Program, State};
use crate::startup::records::{self, NotBegun};
use crate::startup::sys::is_refusal;
use crate::startup::table::{name_of, notes, why_locked, Field};
use crate::startup::{Key, Origin};
use crate::theme::Palette;
use crate::{time, words};

/// One that is asked about before it is switched on: the very one that was shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Enabling {
    seen: Seen,
    pub ask: Ask,
    name: Outside,
    pub command: Outside,
}

impl Enabling {
    pub fn name(&self) -> String {
        name_of(&self.seen.key, &self.name)
    }
}

/// What is of this page alone among those that are a list.
pub struct OfStartup;

pub struct Startup {
    hub: Option<Hub>,
    timer: Option<Task<()>>,
    pub page: List<OfStartup>,
    /// One for every account is being switched, or the person is being asked by Windows.
    acting: bool,
    places: Vec<(Origin, Shown<Result<(), Unread>>)>,
    records: Option<Told>,
    /// Which ones the button that switches was drawn for, and whether it switched off when it last was. Another may be
    /// chosen before it is known what came of the first.
    offered: RefCell<HashMap<Key, bool>>,
    /// For which ones it got another word just now, and when.
    changed: RefCell<Vec<(Key, Instant)>>,
    /// The originals of records, for the page of settings.
    pub kept: Shown<Vec<String>>,
    /// How often they were asked for: only the last answer counts, whichever comes last.
    kept_asked: Cell<u64>,
    /// Tests say what it is read from. Without that they give the page what it shows.
    #[cfg(test)]
    pub with: Option<With>,
}

impl Startup {
    pub fn new(
        colors: &Rc<Cell<Palette>>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Startup {
        Startup {
            hub: None,
            timer: None,
            page: List::new((Field::Name, false), colors, window, cx),
            acting: false,
            places: Vec::new(),
            records: None,
            offered: RefCell::default(),
            changed: RefCell::default(),
            kept: Shown::Reading,
            kept_asked: Cell::default(),
            #[cfg(test)]
            with: None,
        }
    }

    fn is_busy(&self) -> bool {
        self.acting || self.hub.as_ref().is_some_and(Hub::is_busy)
    }
}

/// What a row is called, wherever it is spoken of.
fn name(row: &Row) -> String {
    name_of(&row.item.key, &row.item.name)
}

/// Why it is not known what is in a place.
fn why_not_read(of: &Shown<Result<(), Unread>>) -> Option<Lacking> {
    match of {
        Shown::Reading => Some(Lacking::Reading),
        Shown::Value(Ok(())) => None,
        Shown::Value(Err(why)) => Some(Lacking::NotRead(*why)),
        Shown::Unavailable(lack) => Some(Lacking::Unavailable(*lack)),
    }
}

/// Why it is not as it was to be.
fn why(of: Why) -> SharedString {
    let word = match of {
        Why::Busy => words::SWITCH_WHY_BUSY,
        Why::Gone => words::SWITCH_WHY_GONE,
        Why::Other => words::SWITCH_WHY_OTHER,
        Why::Switched => words::SWITCH_WHY_SWITCHED,
        Why::NotRead(why) => {
            let why = match why {
                NotRead::Left(why) => Lacking::NotRead(why),
                NotRead::Lack(lack) => Lacking::Unavailable(lack),
            };
            return words::SWITCH_WHY_NOT_READ.with(&[&why.whole()]);
        }
        Why::NoRecords => words::SWITCH_WHY_RECORDS,
        Why::NotSaved(why) => return words::SWITCH_WHY_NOT_SAVED.with(&[&why.why()]),
        Why::ToAsk(_) => words::SWITCH_WHY_ASK,
        Why::Refused(code) if is_refusal(code) => words::SWITCH_WHY_DENIED,
        Why::Refused(code) => return words::SWITCH_WHY_REFUSED.with(&[&code.to_string()]),
        Why::NotTaken => words::SWITCH_WHY_NOT_TAKEN,
        Why::NotOnDisk => words::SWITCH_WHY_NOT_ON_DISK,
    };
    word.text()
}

impl Shell {
    fn is_looking_at_startup(&self) -> bool {
        self.page == Page::Startup && !self.minimized
    }

    /// The page has come or gone, or the window. Nothing is read while nobody looks, and what is old by then is not shown.
    pub(super) fn begin_or_end_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.startup.timer = None;
        if !self.is_looking_at_startup() {
            self.startup.page.left();
            return;
        }
        #[cfg(feature = "trial")]
        if crate::trial::wants("quiet") {
            return;
        }
        if self.startup.hub.is_none() {
            let Some(with) = self.with_startup() else {
                return;
            };
            let mail = self.mail.clone();
            self.startup.hub = Some(Hub::new(with, move || mail.send(Letter::Startup)));
        }
        let now = Instant::now();
        if let Some(hub) = &mut self.startup.hub {
            hub.begin_again(now);
        }
        self.show_startup(now, cx);
        self.read_startup(window, cx);
    }

    /// What it is read from, and with.
    fn with_startup(&self) -> Option<With> {
        #[cfg(test)]
        return self.startup.with.clone();
        #[cfg(not(test))]
        Some(With {
            #[cfg(not(feature = "trial"))]
            roots: Arc::new(crate::startup::sys::Roots::of_windows()),
            #[cfg(feature = "trial")]
            roots: Arc::new(crate::trial::startup::roots(self.ending.folder.path())),
            folder: self.ending.folder.clone(),
            awake: match &self.reader.hub {
                Some(hub) => Arc::new(hub.power()),
                None => Arc::new(|_| Power::Unknown),
            },
        })
    }

    /// Takes in what has come, and asks for more when that is due.
    pub(super) fn read_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hub) = &mut self.startup.hub else {
            return;
        };
        let did = hub.done();
        for did in did {
            self.startup_did(did, cx);
        }
        self.startup.timer = None;
        if !self.is_looking_at_startup() {
            return;
        }
        let now = Instant::now();
        let Some(hub) = &mut self.startup.hub else {
            return;
        };
        let is_new = hub.tick(now);
        let rest = hub.due(now).saturating_duration_since(now);
        let rest = rest.max(Duration::from_millis(20));
        self.startup.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update_in(cx, |this, window, cx| this.read_startup(window, cx));
        }));
        if is_new {
            self.show_startup(now, cx);
        }
    }

    fn show_startup(&mut self, now: Instant, cx: &mut Context<Self>) {
        if let Some(hub) = &self.startup.hub {
            let snapshot = hub.snapshot(now);
            self.show_startup_as(snapshot, cx);
        }
    }

    fn show_startup_as(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let startup = &mut self.startup;
        startup.records = snapshot.records;
        startup.places = snapshot.places;
        let places = startup.places.clone();
        let lacking = |key: &Key| {
            let mut places = places.iter();
            let (_, shown) = places.find(|(of, _)| *of == key.origin)?;
            why_not_read(shown)
        };
        self.take_rows::<OfStartup>(snapshot.rows, lacking, time::now(), cx);
    }

    /// Only when it is certain which file it is (SM-REQ-744).
    fn why_no_startup_place(&self) -> Option<SharedString> {
        let row = match self.chosen_in::<OfStartup>() {
            Ok(row) => row,
            Err(why) => return Some(why),
        };
        match &row.item.program {
            Program::Known { path, .. } if !path.is_empty() => None,
            _ => Some(words::OPEN_PLACE_NOT.with(&[&words::UNSURE.text()])),
        }
    }

    fn open_startup_place(&mut self, cx: &mut Context<Self>) {
        if let Some(why) = self.why_no_startup_place() {
            return self.say(why, cx);
        }
        let row = self.startup.page.table.chosen_row();
        if let Some(Program::Known { path, .. }) = row.map(|r| r.item.program.clone()) {
            self.open_place_of(&path, cx);
        }
    }

    /// Windows' own page for the same (SM-REQ-728). What an administrator's program opens would be one too.
    fn open_startup_settings(&mut self, cx: &mut Context<Self>) {
        let word = match self.elevated {
            true => Some(words::STARTUP_SETTINGS_ADMINISTRATOR),
            false => crate::system::show_startup_settings()
                .err()
                .map(|_| words::STARTUP_SETTINGS_FAILED),
        };
        if let Some(word) = word {
            self.say(word, cx);
        }
    }

    /// One that is there for every account is only for an administrator.
    fn locked(&self, row: &Row) -> Option<Locked> {
        match row.item.key.origin.is_machine() && self.can_act() {
            true => row.item.locked_for_all(),
            false => row.item.locked(),
        }
    }

    /// Why this one cannot be switched now.
    fn why_not_switched(&self, row: &Row) -> Option<SharedString> {
        if self.startup.is_busy() {
            return Some(words::SWITCH_BUSY.text());
        }
        if self.closing {
            return Some(words::END_CLOSING.text());
        }
        if let Some(locked) = self.locked(row) {
            return Some(why_locked(locked));
        }
        // Nothing is written down of those (C20).
        if row.item.key.origin.is_machine() {
            return None;
        }
        let word = match (row.item.state, &self.startup.records) {
            (State::On, Some(Told::Known { .. })) => return None,
            (State::On, _) => words::LOCKED_RECORDS,
            // What the person would have to see before it is switched on cannot be shown (SM-REQ-716).
            _ if row.ask.is_none() || row.item.is_whole() => return None,
            _ if row.item.command.is_none() => words::LOCKED_NO_COMMAND,
            _ => words::LOCKED_CUT,
        };
        Some(word.text())
    }

    /// The button has the word for that one now.
    fn offers(&self, row: &Row) {
        let (key, to_off) = (&row.item.key, row.item.state != State::Off);
        let before = self
            .startup
            .offered
            .borrow_mut()
            .insert(key.clone(), to_off);
        let mut changed = self.startup.changed.borrow_mut();
        changed.retain(|(_, at)| at.elapsed() < READY);
        if before.is_some_and(|before| before != to_off) {
            changed.push((key.clone(), Instant::now()));
        }
    }

    /// The other word was there until just now, or still is although that is done. Whoever presses twice in haste meant that
    /// one, and would undo what they did, or be told that somebody else had done it.
    fn is_offered_too_new(&self, row: &Row) -> bool {
        let hub = self.startup.hub.as_ref();
        let read = self.startup.page.table.find(&row.item.key);
        let is_drawn = read.is_none_or(|read| read.item.state == row.item.state);
        if !is_drawn || hub.is_some_and(|hub| hub.is_behind(&row.item.key)) {
            return true;
        }
        let changed = self.startup.changed.borrow();
        let mut of_it = changed.iter().filter(|(key, _)| *key == row.item.key);
        of_it.any(|(_, at)| at.elapsed() < READY)
    }

    /// Switches it to what it is not. `row` is the one that was drawn when the person chose.
    fn switch_startup(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_offered_too_new(row) {
            return;
        }
        let to_off = row.item.state != State::Off;
        if let Some(why) = self.why_not_switched(row) {
            let word = match to_off {
                true => words::SWITCH_NOT_OFF,
                false => words::SWITCH_NOT_ON,
            };
            return self.say(word.with(&[&why]), cx);
        }
        let Some(seen) = row.seen() else { return };
        if seen.key.origin.is_machine() {
            return self.switch_for_all(&seen, to_off, row, window, cx);
        }
        let what = match (to_off, row.ask, &row.item.command) {
            (true, _, _) => Do::Off(seen),
            (false, None, _) => Do::On(seen, None),
            (false, Some(ask), Some(command)) => {
                let enabling = Enabling {
                    seen,
                    ask,
                    name: row.item.name.clone(),
                    command: command.clone(),
                };
                return self.ask(Question::Enable(Box::new(enabling)), window, cx);
            }
            (false, Some(_), None) => return,
        };
        let row = row.clone();
        self.startup_does(what, move || name(&row), cx);
    }

    /// Windows asks the person, and a program of its own does it.
    fn switch_for_all(
        &mut self,
        seen: &Seen,
        to_off: bool,
        row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let switch = match acts::Switch::new(seen, to_off) {
            Ok(switch) => switch,
            Err(acts::NoSwitch::Unread) => {
                return self.say(why_locked(Locked::NotRead(None)), cx);
            }
            Err(acts::NoSwitch::TooLong) => {
                let row = row.clone();
                let word = move || {
                    let why = words::SWITCH_WHY_LONG.text();
                    words::SWITCH_UNCHANGED.with(&[&name(&row), &why])
                };
                return self.say(Saying::of(word), cx);
            }
        };
        self.startup.acting = true;
        let owner = crate::system::handle(window).map(|own| own.0 as isize);
        let (mail, key) = (self.mail.clone(), seen.key.clone());
        std::thread::spawn(move || {
            let came = acts::have(&acts::Act::Startup(switch), owner);
            mail.send(Letter::StartupDone(key, to_off, came));
        });
        let row = row.clone();
        let word = move || words::ACT_ASKS.with(&[&name(&row)]);
        self.say(Saying::of(word), cx);
    }

    pub(super) fn startup_acted(
        &mut self,
        key: &Key,
        to_off: bool,
        came: acts::Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.startup.acting = false;
        let word = match came {
            acts::Outcome::Done => self.switched(key, to_off, Outcome::Done),
            _ => {
                let key = key.clone();
                Saying::of(move || {
                    let name = name_of(&key, &Outside::new(&key.name, LONG));
                    match why_not_done(came) {
                        Some(why) => words::SWITCH_UNCHANGED.with(&[&name, &why]),
                        None => {
                            let why = words::sentence(&words::LACK_UNKNOWN.text());
                            words::SWITCH_UNSURE.with(&[&name, &why])
                        }
                    }
                })
            }
        };
        self.say_on(Page::Startup, word, cx);
        // Whatever came of it, it is looked at once more.
        if let Some(hub) = &mut self.startup.hub {
            if came != acts::Outcome::Refused {
                hub.was_switched(key);
            }
            self.read_startup(window, cx);
        }
    }

    /// The question was answered with yes.
    pub(super) fn enable_startup(&mut self, of: Enabling, cx: &mut Context<Self>) {
        let what = Do::On(of.seen.clone(), Some(of.ask));
        self.startup_does(what, move || of.name(), cx);
    }

    fn begin_records_anew(&mut self, cx: &mut Context<Self>) {
        self.startup_does(
            Do::BeginAnew,
            || words::RECORDS_BEGIN.text().to_string(),
            cx,
        );
    }

    fn startup_does(
        &mut self,
        what: Do,
        name: impl Fn() -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        let hub = self.startup.hub.as_mut();
        let is_asked = hub.is_some_and(|hub| hub.ask(what, Instant::now()));
        if !is_asked {
            return self.say_on(Page::Startup, words::SWITCH_BUSY, cx);
        }
        // What came of it is read out, and comes at once unless somebody else is at it.
        self.startup.page.word = Saying::of(move || words::SWITCHING.with(&[&name()]));
        cx.notify();
    }

    fn startup_did(&mut self, did: Did, cx: &mut Context<Self>) {
        let word = match did {
            Did::Tidied(_) => return,
            Did::Switched {
                seen,
                to_off,
                outcome,
            } => self.switched(&seen.key, to_off, outcome),
            Did::Begun(result) => {
                self.read_startup_kept();
                let shown_as = self.shown_as.clone();
                Saying::of(move || match &result {
                    Ok(Some(kept)) => {
                        let kept = format!(r"{shown_as}\{kept}");
                        words::RECORDS_BEGUN.with(&[&kept])
                    }
                    Ok(None) => words::RECORDS_READABLE.text(),
                    Err(NotBegun::NotKept(e)) => words::RECORDS_NOT_KEPT.with(&[&e.why()]),
                    Err(NotBegun::NotSaved(e)) => words::RECORDS_NOT_SAVED.with(&[&e.why()]),
                })
            }
        };
        self.say_on(Page::Startup, word, cx);
    }

    /// What is said of it (SM-REQ-710, 711, 718).
    fn switched(&self, key: &Key, to_off: bool, outcome: Outcome) -> Saying {
        // It is doubtful whenever there is anything to be said of it.
        let notes = self.startup.page.table.find(key).map(notes);
        let key = key.clone();
        let name = move || name_of(&key, &Outside::new(&key.name, LONG));
        let notes = notes.unwrap_or_default();
        Saying::of(move || match outcome {
            Outcome::Done if to_off => words::SWITCHED_OFF.with(&[&name()]),
            Outcome::Done if notes.is_empty() => words::SWITCHED_ON.with(&[&name()]),
            Outcome::Done => {
                let notes: Vec<_> = notes.iter().map(|w| w.text().to_string()).collect();
                words::SWITCHED_ON_DOUBTFUL.with(&[&name(), &notes.join(lang::gap())])
            }
            Outcome::Unchanged(of) => words::SWITCH_UNCHANGED.with(&[&name(), &why(of)]),
            Outcome::Unsure(of) => words::SWITCH_UNSURE.with(&[&name(), &why(of)]),
        })
    }

    /// Which originals of records there are.
    pub(super) fn read_startup_kept(&self) {
        let number = self.startup.kept_asked.get() + 1;
        self.startup.kept_asked.set(number);
        let (mail, folder) = (self.mail.clone(), self.ending.folder.clone());
        std::thread::spawn(move || {
            let kept = records::originals(&folder).all().ok();
            mail.send(Letter::RecordsKept(number, kept));
        });
    }

    pub(super) fn startup_kept_read(&mut self, number: u64, kept: Option<Vec<String>>) {
        if number == self.startup.kept_asked.get() {
            self.startup.kept = kept.ok_or(Lack::Unknown).into();
        }
    }

    pub(super) fn clear_startup_kept(&self) {
        let (mail, folder) = (self.mail.clone(), self.ending.folder.clone());
        std::thread::spawn(move || {
            let done = records::originals(&folder).clear();
            mail.send(Letter::RecordsCleared(done));
        });
    }

    pub(super) fn startup_kept_cleared(&mut self, result: Result<(), NotCleared>) {
        self.is_done(Saying::of(move || match &result {
            Ok(()) => words::RECORDS_KEPT_CLEARED.text(),
            Err((Some(left), e)) => words::KEPT_LEFT.with(&[&left.to_string(), &e.why()]),
            Err((None, e)) => words::KEPT_NOT_CLEARED.with(&[&e.why()]),
        }));
        self.read_startup_kept();
    }
}

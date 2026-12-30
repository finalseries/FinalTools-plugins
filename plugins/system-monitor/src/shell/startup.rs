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

use gpui::{
    px, Bounds, Context, Entity, Pixels, ScrollHandle, ScrollStrategy, SharedString, Task,
    UniformListScrollHandle, Window,
};
use line_field::{Field as Line, Said};

use super::processes::popup::What;
use super::processes::{closer, search_box};
use super::{Letter, Page, Question, Shell, READY};
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::sys::device::Power;
use crate::metrics::sys::file::{NotRead, Unread};
use crate::originals::NotCleared;
use crate::processes::copy;
use crate::processes::field::State as Lacking;
use crate::processes::search::Query;
use crate::processes::table::Go;
use crate::source::{Lack, Shown};
use crate::startup::change::{Ask, Outcome, Seen, Why};
use crate::startup::hub::{Did, Do, Hub, Row, Snapshot, Told, With};
use crate::startup::item::{Program, State};
use crate::startup::records::{self, NotBegun};
use crate::startup::sys::is_refusal;
use crate::startup::table::{
    cell, is_doubtful, name_of, notes, why_locked, Field, Lost, Table, ALL, COLUMNS,
};
use crate::startup::{Key, Origin};
use crate::theme::Palette;
use crate::words;

/// The list, the box to search in, and what is looked at closer, among the controls.
pub const LIST: &str = "startup";
pub const SEARCH: &str = "startup-search";
pub const FIELDS: &str = "startup-fields";

/// As on the page of processes.
const STILL: Duration = Duration::from_secs(3);
const TYPED: Duration = Duration::from_millis(500);

/// One that is asked about before it is switched on: the very one that was shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Enabling {
    seen: Seen,
    pub ask: Ask,
    pub name: String,
    pub command: Outside,
}

pub struct Startup {
    hub: Option<Hub>,
    timer: Option<Task<()>>,
    pub table: Table,
    places: Vec<(Origin, Shown<Result<(), Unread>>)>,
    records: Option<Told>,
    still: Option<Instant>,
    pub list: UniformListScrollHandle,
    pub search: Entity<Line>,
    counting: Option<Task<()>>,
    /// The field the keyboard is at in what is looked at closer, as long as that is open.
    closer: Option<usize>,
    fields: ScrollHandle,
    /// The keyboard has gone to another row or field, which is to be in sight.
    pub moved: Cell<bool>,
    /// Which ones the button that switches was drawn for, and whether it switched off when it last was. Another may be
    /// chosen before it is known what came of the first.
    offered: RefCell<HashMap<Key, bool>>,
    /// For which ones it got another word just now, and when.
    changed: RefCell<Vec<(Key, Instant)>>,
    /// The last word on what was done here.
    pub word: SharedString,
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
        let hint = words::STARTUP_SEARCH.text();
        Startup {
            hub: None,
            timer: None,
            table: Table::default(),
            places: Vec::new(),
            records: None,
            still: None,
            list: UniformListScrollHandle::new(),
            search: search_box(hint, colors, Shell::typed_in_startup, window, cx),
            counting: None,
            closer: None,
            fields: ScrollHandle::new(),
            moved: Cell::new(false),
            offered: RefCell::default(),
            changed: RefCell::default(),
            word: SharedString::default(),
            kept: Shown::Reading,
            kept_asked: Cell::default(),
            #[cfg(test)]
            with: None,
        }
    }

    fn is_busy(&self) -> bool {
        self.hub.as_ref().is_some_and(Hub::is_busy)
    }
}

/// What a row is called, wherever it is spoken of.
fn name(row: &Row) -> String {
    name_of(&row.item.key, &row.item.name)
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
            // How many were found is not said of another page.
            self.startup.counting = None;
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
        let now = Instant::now();
        let is_open = self.asking.is_some() || self.processes.popup.is_some();
        let startup = &mut self.startup;
        let is_still = is_open || startup.still.is_some_and(|still| now < still);
        let was = startup.table.chosen_row().map(name);
        startup.places = snapshot.places;
        startup.records = snapshot.records;
        let lost = startup.table.take(snapshot.rows, is_still, now);
        self.told_startup_lost(lost, was, cx);
        cx.notify();
    }

    fn told_startup_lost(
        &mut self,
        lost: Option<Lost>,
        was: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (Some(lost), Some(was)) = (lost, was) else {
            return;
        };
        self.startup.closer = None;
        let word = match lost {
            Lost::Gone => words::STARTUP_LOST_GONE,
            Lost::Unseen => words::LOST_UNSEEN,
        };
        self.say_on(Page::Startup, word.with(&[&was]), cx);
    }

    fn keep_startup_still(&mut self) {
        self.startup.still = Some(Instant::now() + STILL);
    }

    fn show_startup_row(&self) {
        let to = self.startup.table.at();
        self.startup
            .list
            .scroll_to_item(to, ScrollStrategy::Nearest);
        self.startup.moved.set(true);
    }

    /// Where the row or the field is that the keyboard has gone to.
    pub(super) fn startup_place(&self, at: &str, window: &Window) -> Option<Bounds<Pixels>> {
        match at {
            LIST => Some(self.startup_row_place(window)),
            FIELDS => closer::place_in(self.startup.closer?, &self.startup.fields),
            _ => None,
        }
    }

    /// By what was drawn there. Whether it could be chosen.
    fn press_startup(&mut self, key: &Key, cx: &mut Context<Self>) -> bool {
        let done = self.startup.table.press(key);
        if !done {
            self.startup.closer = None;
        }
        cx.notify();
        done
    }

    /// What Enter and two presses do, and nothing else (SM-REQ-714).
    fn open_startup(
        &mut self,
        key: &Key,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.press_startup(key, cx) {
            return self.say(words::STARTUP_NOT_CHOSEN.text(), cx);
        }
        self.startup.closer = Some(0);
        self.startup.fields.set_offset(gpui::Point::default());
        if by_keyboard {
            self.focus_on(FIELDS, window, cx);
        }
    }

    fn close_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.startup.closer = None;
        self.focus_on(LIST, window, cx);
    }

    fn go_in_startup(&mut self, go: Go, cx: &mut Context<Self>) {
        if let Some(is_chosen) = self.startup.table.go(go, Instant::now()) {
            if !is_chosen {
                self.startup.closer = None;
            }
            self.show_startup_row();
            cx.notify();
        }
    }

    fn sort_startup(&mut self, by: Field, cx: &mut Context<Self>) {
        self.startup.table.sort_by(by, Instant::now());
        let word = match self.startup.table.order() {
            (_, true) => words::SORTED_FALLING,
            (_, false) => words::SORTED_RISING,
        };
        self.read_aloud(&word.with(&[&by.name().text()]));
        cx.notify();
    }

    fn typed_in_startup(&mut self, said: Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => self.search_startup(cx),
            Said::Enter | Said::Down => self.focus_on(LIST, window, cx),
            _ => {}
        }
    }

    fn search_startup(&mut self, cx: &mut Context<Self>) {
        let query = Query::new(self.startup.search.read(cx).text(), false);
        let was = self.startup.table.chosen_row().map(name);
        let lost = self.startup.table.look_for(query, Instant::now());
        self.startup.word = SharedString::default();
        self.told_startup_lost(lost, was, cx);
        self.startup.counting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPED).await;
            let _ = this.update(cx, |this, cx| {
                let count = this.startup_count();
                this.read_aloud(&count);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear_startup_search(&mut self, cx: &mut Context<Self>) {
        self.startup.search.update(cx, |s, cx| s.set("", cx));
        self.search_startup(cx);
    }

    fn startup_count(&self) -> SharedString {
        let (found, all) = self.startup.table.count();
        match self.startup.table.is_looking() {
            // Nothing is said to be so many before it is known.
            _ if all == 0 => self.no_startup_word().text(),
            true if found == 0 => words::STARTUP_NONE_FOUND.text(),
            true => words::STARTUP_FOUND.with(&[&found.to_string(), &all.to_string()]),
            false => words::STARTUP_COUNT.with(&[&all.to_string()]),
        }
    }

    pub(super) fn dismiss_in_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        let at = at.as_deref().unwrap_or_default();
        if at == SEARCH && !self.startup.search.read(cx).text().is_empty() {
            self.clear_startup_search(cx);
        } else if at == FIELDS || at.starts_with(view::OF_CLOSER) {
            self.close_startup(window, cx);
        }
    }

    fn open_startup_menu(
        &mut self,
        key: &Key,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.press_startup(key, cx) {
            return self.say(words::STARTUP_NOT_CHOSEN.text(), cx);
        }
        self.open_popup(What::Startup(at), "menu-0".into(), window, cx);
    }

    fn open_startup_menu_by_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.startup.table.key_seen(Instant::now()) else {
            return;
        };
        let place = self.startup_row_place(window);
        let at = place.origin + gpui::point(px(24.), place.size.height);
        self.open_startup_menu(&key, at, window, cx);
    }

    /// The usual key: of a field that is looked at that one, or else the row that is chosen (SM-REQ-742).
    pub(super) fn copy_startup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        match at.is_some_and(|at| at == FIELDS) {
            true => self.copy_startup_field(cx),
            false => self.copy_startup_row(cx),
        }
    }

    fn copy_startup_field(&mut self, cx: &mut Context<Self>) {
        let field = self.startup.closer.map(|at| ALL[at]);
        if let Some(field) = field {
            self.copy_startup_cell(field, cx);
        }
    }

    fn copy_startup_cell(&mut self, field: Field, cx: &mut Context<Self>) {
        if field == Field::Command {
            return self.say(words::NOT_COPIED_STARTUP.text(), cx);
        }
        if let Some(row) = self.startup.table.chosen_row() {
            let cell = cell(row, field);
            self.copy(move |names| copy::cell(&cell, names));
        }
    }

    fn copy_startup_row(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.startup.table.chosen_row() else {
            return self.say(words::STARTUP_NOTHING_CHOSEN.text(), cx);
        };
        let cells = COLUMNS.map(|field| cell(row, field));
        self.copy(move |names| copy::table(&COLUMNS.map(Field::name), &cells, names));
    }

    /// Only when it is certain which file it is (SM-REQ-744).
    fn why_no_startup_place(&self) -> Option<SharedString> {
        let Some(row) = self.startup.table.chosen_row() else {
            return Some(words::STARTUP_NOTHING_CHOSEN.text());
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
        let row = self.startup.table.chosen_row();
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
            self.say(word.text(), cx);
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
        if let Some(locked) = row.item.locked() {
            return Some(why_locked(locked));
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
        let read = self.startup.table.find(&row.item.key);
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
        match (to_off, row.ask, &row.item.command) {
            (true, _, _) => self.startup_does(Do::Off(seen), name(row), cx),
            (false, None, _) => self.startup_does(Do::On(seen, None), name(row), cx),
            (false, Some(ask), Some(command)) => {
                let enabling = Enabling {
                    seen,
                    ask,
                    name: name(row),
                    command: command.clone(),
                };
                self.ask(Question::Enable(Box::new(enabling)), window, cx);
            }
            (false, Some(_), None) => {}
        }
    }

    /// The question was answered with yes.
    pub(super) fn enable_startup(&mut self, of: Enabling, cx: &mut Context<Self>) {
        self.startup_does(Do::On(of.seen, Some(of.ask)), of.name, cx);
    }

    fn begin_records_anew(&mut self, cx: &mut Context<Self>) {
        self.startup_does(Do::BeginAnew, words::RECORDS_BEGIN.text().to_string(), cx);
    }

    fn startup_does(&mut self, what: Do, name: String, cx: &mut Context<Self>) {
        let hub = self.startup.hub.as_mut();
        let is_asked = hub.is_some_and(|hub| hub.ask(what, Instant::now()));
        if !is_asked {
            return self.say_on(Page::Startup, words::SWITCH_BUSY.text(), cx);
        }
        // What came of it is read out, and comes at once unless somebody else is at it.
        self.startup.word = words::SWITCHING.with(&[&name]);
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
                match result {
                    Ok(Some(kept)) => {
                        let kept = format!(r"{}\{kept}", self.shown_as);
                        words::RECORDS_BEGUN.with(&[&kept])
                    }
                    Ok(None) => words::RECORDS_READABLE.text(),
                    Err(NotBegun::NotKept(e)) => words::RECORDS_NOT_KEPT.with(&[&e.why()]),
                    Err(NotBegun::NotSaved(e)) => words::RECORDS_NOT_SAVED.with(&[&e.why()]),
                }
            }
        };
        self.say_on(Page::Startup, word, cx);
    }

    /// What is said of it (SM-REQ-710, 711, 718).
    fn switched(&self, key: &Key, to_off: bool, outcome: Outcome) -> SharedString {
        let name = name_of(key, &Outside::new(&key.name, LONG));
        let row = self.startup.table.find(key);
        match outcome {
            Outcome::Done if to_off => words::SWITCHED_OFF.with(&[&name]),
            Outcome::Done => match row.filter(|row| is_doubtful(row)) {
                Some(row) => {
                    let notes = notes(row).into_iter().map(|w| w.text().to_string());
                    let notes: String = notes.collect();
                    words::SWITCHED_ON_DOUBTFUL.with(&[&name, &notes])
                }
                None => words::SWITCHED_ON.with(&[&name]),
            },
            Outcome::Unchanged(of) => words::SWITCH_UNCHANGED.with(&[&name, &why(of)]),
            Outcome::Unsure(of) => words::SWITCH_UNSURE.with(&[&name, &why(of)]),
        }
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
        self.done = Some(match result {
            Ok(()) => words::RECORDS_KEPT_CLEARED.text(),
            Err((Some(left), e)) => words::KEPT_LEFT.with(&[&left.to_string(), &e.why()]),
            Err((None, e)) => words::KEPT_NOT_CLEARED.with(&[&e.why()]),
        });
        self.dismissed.remove("done");
        self.read_startup_kept();
    }
}

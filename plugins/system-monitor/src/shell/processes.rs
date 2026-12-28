//! The page of processes (04): when it reads, what the person does there, and what is said of that. Which rows there are is
//! decided in [`crate::processes::table`]; [`list`], [`closer`] and [`popup`] draw it, and [`copying`] has the clipboard.

mod closer;
mod copying;
mod ends;
mod list;
mod popup;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    px, Bounds, Context, Entity, Focusable, Pixels, ScrollHandle, ScrollStrategy, SharedString,
    Task, UniformListScrollHandle, Window,
};
use line_field::{Colors, Field as Line, Left, Said};

use super::{Letter, Page, Shell};
use crate::clipboard;
use crate::metrics::hub::{Hub, Wants};
use crate::metrics::identity::Identity;
use crate::processes::field::{Field, State};
use crate::processes::search::{self, Query};
use crate::processes::table::{Go, How, Key, Lost, Of, Table};
use crate::processes::{Entry, Found, Snapshot};
use crate::settings::{Settings, INTERVAL, ORDER, SECONDS, SORT, VIEW};
use crate::source::{Shown, LIMIT};
use crate::stop::Stopper;
use crate::system::NoPlace;
use crate::theme::{color, Palette};
use crate::words;
use closer::{Closer, Fate};
use copying::Copying;
pub use copying::{CommandLine, Copied, NotCopied};
use ends::Ends;
use popup::Popup;

/// The list, and the box to search in, among the controls.
pub const LIST: &str = "processes";
pub const SEARCH: &str = "processes-search";

/// So long after the pointer moved over the rows, or pressed one, they stay where they are (SM-REQ-413).
const STILL: Duration = Duration::from_secs(3);
/// What comes within this time is shown together.
const GATHER: Duration = Duration::from_millis(300);
/// Nobody types any more: how much was found is said (SM-REQ-440).
const TYPED: Duration = Duration::from_millis(500);
/// How wide a column may be, in lengths of the text.
const WIDTHS: (f32, f32) = (4., 60.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pause {
    No,
    Yes,
    /// The person has it go on, and nothing new has come yet: what is shown is still of the past.
    Ending,
}

pub struct Processes {
    /// It stays when the page goes: a source that hangs would do so for good, and a new one beside it.
    hub: Option<Hub>,
    timer: Option<Task<()>>,
    /// Since when there is something that is not shown yet.
    new: Option<Instant>,
    pause: Pause,
    /// Of the list as a whole.
    state: Shown<()>,
    pub table: Table,
    still: Option<Instant>,
    list: UniformListScrollHandle,
    /// What a screen reader had of the row the keyboard is at the last time it was drawn.
    said: RefCell<Option<RowSaid>>,
    /// How much of the columns beside the name is left of the window.
    aside: Pixels,
    /// How wide the person made them, by [`Field::key`].
    pub widths: BTreeMap<String, f32>,
    /// Where the pointer began to drag, and what was there then.
    drag: (Pixels, Pixels),
    search: Entity<Line>,
    /// What the box is drawn with.
    colors: Rc<Cell<Palette>>,
    size: f32,
    with_commands: bool,
    counting: Option<Task<()>>,
    closer: Option<Closer>,
    popup: Option<Popup>,
    pub popup_scroll: ScrollHandle,
    /// The keyboard has gone to another row or field, which is to be in sight in a page that is longer than the window.
    moved: Cell<bool>,
    /// The last word on what was done here.
    word: SharedString,
    /// Takes a text, and whether it is to be kept from the history and other devices. Tests have one of their own: the
    /// computer's is the person's.
    clipboard: Clipboard,
    copying: Copying,
    pub(super) ends: Ends,
    /// What was chosen when there was a list the last time, to say what it was if it is gone in the next.
    last_chosen: Option<Of>,
    /// Tests give it what it shows.
    #[cfg(test)]
    is_given: bool,
}

/// Which row it was, what was said of it, how far down and how high it was, and which one of how many when the keyboard
/// came to it.
struct RowSaid {
    id: SharedString,
    name: String,
    place: (Pixels, Pixels),
    seat: (usize, usize),
    was_focused: bool,
}

type Clipboard = Arc<dyn Fn(&[u16], bool) -> bool + Send + Sync>;

fn drawn_with(of: Palette) -> Colors {
    Colors {
        text: color(of.text),
        hint: color(of.faint),
        selection: color(of.focus).opacity(0.35),
        caret: color(of.text),
    }
}

/// How wide a column is until the person changes it, in lengths of the text.
fn usual_width(of: Field) -> f32 {
    match of {
        Field::Name => 18.,
        Field::Pid | Field::Threads => 6.,
        Field::Processor | Field::Integrity => 7.,
        Field::Moved => 8.,
        Field::Cards => 9.,
        Field::Private => 10.,
        Field::Created | Field::Account | Field::Company => 11.,
        Field::Path => 24.,
        _ => 14.,
    }
}

impl Processes {
    pub fn new(
        settings: &Settings,
        widths: Option<BTreeMap<String, f32>>,
        colors: Palette,
        stopper: Stopper,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Processes {
        let colors = Rc::new(Cell::new(colors));
        let of = colors.clone();
        let hint = words::SEARCH.text();
        let search = cx.new(|cx| {
            let field = Line::new("", hint.clone(), 14., move || drawn_with(of.get()), cx);
            field.whole(search::MOST, search::pasted).named(hint)
        });
        cx.subscribe_in(&search, window, |this, _, said: &Said, window, cx| {
            this.typed(*said, window, cx);
        })
        .detach();
        cx.subscribe(&search, |this, _, left: &Left, cx| {
            this.say(
                match left {
                    Left::TooLong(long) => words::SEARCH_TOO_LONG.with(&[&long.to_string()]),
                    Left::LineEnd => words::SEARCH_LINE_END.text(),
                },
                cx,
            );
        })
        .detach();
        let mut widths = widths.unwrap_or_default();
        widths.retain(|_, width| (WIDTHS.0..=WIDTHS.1).contains(width));
        Processes {
            hub: None,
            timer: None,
            new: None,
            pause: Pause::No,
            state: Shown::Reading,
            table: Table::new(settings.how()),
            still: None,
            list: UniformListScrollHandle::new(),
            said: RefCell::default(),
            aside: px(0.),
            widths,
            drag: Default::default(),
            search,
            colors,
            size: 0.,
            with_commands: false,
            counting: None,
            closer: None,
            popup: None,
            popup_scroll: ScrollHandle::new(),
            moved: Cell::new(false),
            word: SharedString::default(),
            clipboard: Arc::new(|text, is_private| {
                #[cfg(feature = "trial")]
                if let Some(done) = crate::trial::copies(text, is_private) {
                    return done;
                }
                let copy = match is_private {
                    true => clipboard::copy_private,
                    false => clipboard::copy,
                };
                copy(text).is_ok()
            }),
            copying: Copying::default(),
            ends: Ends::new(stopper),
            last_chosen: None,
            #[cfg(test)]
            is_given: false,
        }
    }

    /// In lengths of the text.
    fn width(&self, of: Field) -> f32 {
        let own = self.widths.get(of.key()).copied();
        own.unwrap_or_else(|| usual_width(of))
    }

    /// Why there is no list.
    fn nothing(&self) -> SharedString {
        match self.state {
            Shown::Unavailable(lack) => State::Unavailable(lack).whole(),
            _ => words::LOADING.text(),
        }
    }
}

/// What a row is called, wherever it is spoken of.
fn name_of(of: &Of) -> String {
    match of {
        Of::Process(of) => name_of_process(of),
        Of::Group(of) => of.name().within(),
    }
}

fn name_of_process(of: &Entry) -> String {
    let pid = of.id().pid.to_string();
    format!("{}{}", of.of.name.within(), words::NUMBER_IS.with(&[&pid]))
}

fn time_of(clock: i64) -> String {
    crate::time::text(crate::system::local(clock))
}

impl Shell {
    pub(super) fn processes_opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.processes.search.focus_handle(cx);
        self.controls.get_mut().adopt(SEARCH, field);
        self.begin_or_end_looking(window, cx);
    }

    /// Whether anybody can see the page, and it is to go on.
    fn is_looking(&self) -> bool {
        self.page == Page::Processes && !self.minimized && self.processes.pause != Pause::Yes
    }

    /// The page has come or gone, or the window, or it was to rest or go on. While nobody looks nothing is read at all; and
    /// what is old by then is not shown again (SM-REQ-325).
    pub(super) fn begin_or_end_looking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.page == Page::Processes && !self.minimized;
        if !is_shown {
            self.processes.timer = None;
            self.close_popup(window, cx);
            return;
        }
        let now = Instant::now();
        let longest = self.interval() + LIMIT;
        let processes = &mut self.processes;
        let read = processes.table.snapshot().map(|s| s.at);
        if processes.pause == Pause::No && read.is_some_and(|at| now >= at + longest) {
            self.show_processes(Shown::Reading, cx);
        }
        if self.is_looking() {
            if let Some(hub) = &mut self.processes.hub {
                hub.begin_again(now);
            }
            self.look_at_processes(window, cx);
        }
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(SECONDS[self.settings.value(INTERVAL)])
    }

    /// Takes in what has come and asks for more when that is due.
    pub(super) fn look_at_processes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.processes.timer = None;
        #[cfg(test)]
        if self.processes.is_given {
            return;
        }
        if !self.is_looking() {
            return;
        }
        let now = Instant::now();
        let interval = self.interval();
        let mail = self.mail.clone();
        let processes = &mut self.processes;
        let hub = processes.hub.get_or_insert_with(|| {
            Hub::new(interval, move || mail.send(Letter::Processes)).only(Wants::Processes)
        });
        hub.set_interval(interval, now);
        if hub.tick(now) {
            processes.new.get_or_insert(now);
        }
        let is_all = !hub.is_waiting();
        let shown = processes
            .new
            .take_if(|new| is_all || now >= *new + GATHER)
            .map(|_| Snapshot::read(hub, now).map(Arc::new));
        let due = hub.due(now);
        let due = processes.new.map_or(due, |new| due.min(new + GATHER));
        // Never without a rest, whatever is due.
        let rest = due.saturating_duration_since(now);
        let rest = rest.max(Duration::from_millis(20));
        processes.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update_in(cx, |this, window, cx| this.look_at_processes(window, cx));
        }));
        if let Some(shown) = shown {
            self.show_processes(shown, cx);
        }
    }

    fn show_processes(&mut self, shown: Shown<Arc<Snapshot>>, cx: &mut Context<Self>) {
        let now = Instant::now();
        let is_asked = self.asking.is_some();
        let processes = &mut self.processes;
        if processes.pause == Pause::Ending {
            if matches!(shown, Shown::Reading) {
                return;
            }
            processes.pause = Pause::No;
        }
        let was = processes.table.chosen_one();
        let was = was.or_else(|| processes.last_chosen.take());
        let is_still =
            is_asked || processes.popup.is_some() || processes.still.is_some_and(|s| now < s);
        processes.state = shown.as_ref().map(|_| ());
        let lack = match shown {
            Shown::Unavailable(lack) => Some(lack),
            _ => None,
        };
        let lost = processes.table.take(shown.value(), is_still, now);
        if processes.table.snapshot().is_none() {
            processes.last_chosen = was.clone();
        }
        if let Some(closer) = &mut processes.closer {
            match processes.table.snapshot() {
                Some(snapshot) => closer.follow(snapshot),
                None => closer.wait(lack),
            }
        }
        self.told_lost(lost, was, cx);
        cx.notify();
    }

    /// Says that what was chosen is not chosen any more, once (SM-REQ-440).
    fn told_lost(&mut self, lost: Option<Lost>, was: Option<Of>, cx: &mut Context<Self>) {
        let (Some(lost), Some(was)) = (lost, was) else {
            return;
        };
        let word = match lost {
            Lost::Ended => words::LOST_ENDED,
            Lost::Unsure => words::LOST_UNSURE,
            Lost::Unseen => words::LOST_UNSEEN,
            Lost::Ungrouped => words::LOST_UNGROUPED,
        };
        self.say(word.with(&[&name_of(&was)]), cx);
    }

    /// Shows it below the list, and has a screen reader read it out.
    pub(super) fn say(&mut self, word: SharedString, cx: &mut Context<Self>) {
        self.read_aloud(&word);
        self.processes.word = word;
        cx.notify();
    }

    fn read_aloud(&mut self, word: &str) {
        let mut said = word.to_owned();
        // The same once more is something new to say.
        if self.said == said {
            said.push(' ');
        }
        self.said = said.into();
    }

    /// The settings may be others now, or can be changed again.
    pub(super) fn list_as_set(&mut self, cx: &mut Context<Self>) {
        let how = self.settings.how();
        self.list_by(how, cx);
    }

    fn list_by(&mut self, how: How, cx: &mut Context<Self>) {
        let table = &mut self.processes.table;
        let was = table.chosen_one();
        let is_other_view = table.how().view != how.view;
        let lost = table.set_how(how, Instant::now());
        if is_other_view && self.processes.table.chosen().is_some() {
            self.show_row();
        }
        self.told_lost(lost, was, cx);
    }

    /// Changes how the page is shown, which is kept like all settings (SM-REQ-407).
    fn show_by<const N: usize>(&mut self, choices: [(usize, usize); N], cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        for (item, choice) in choices {
            let ask = self.settings.show_by(item, choice);
            self.keep(ask);
        }
        // Once: what is in between is never to be seen.
        self.list_as_set(cx);
        cx.notify();
    }

    fn view_by(&mut self, choice: usize, cx: &mut Context<Self>) {
        self.show_by([(VIEW, choice)], cx);
    }

    /// By this column; the other way round if it was already (SM-REQ-409).
    fn sort_by(&mut self, field: Field, cx: &mut Context<Self>) {
        let how = self.settings.how();
        let falling = match how.sort == field {
            true => !how.falling,
            false => field.is_number(),
        };
        let place = crate::processes::field::COLUMNS
            .iter()
            .position(|c| *c == field);
        let order = (ORDER, usize::from(!falling));
        self.show_by([order, (SORT, place.unwrap_or_default())], cx);
        let word = match falling {
            true => words::SORTED_FALLING,
            false => words::SORTED_RISING,
        };
        self.read_aloud(&word.with(&[&field.name().text()]));
    }

    fn pause_or_go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let processes = &mut self.processes;
        if processes.pause == Pause::Yes {
            processes.pause = match processes.table.snapshot() {
                Some(_) => Pause::Ending,
                None => Pause::No,
            };
            self.begin_or_end_looking(window, cx);
        } else {
            processes.pause = Pause::Yes;
            processes.timer = None;
            processes.new = None;
            if let Some(paused) = self.paused() {
                self.read_aloud(&paused);
            }
        }
        cx.notify();
    }

    /// That what is shown is of the past, and of when (SM-REQ-415).
    fn paused(&self) -> Option<SharedString> {
        let processes = &self.processes;
        if processes.pause == Pause::No {
            return None;
        }
        let at = processes.table.snapshot().map(|s| time_of(s.clock));
        let at = at.unwrap_or_else(|| processes.nothing().to_string());
        Some(words::PAUSED.with(&[&at]))
    }

    fn keep_still(&mut self) {
        self.processes.still = Some(Instant::now() + STILL);
    }

    /// Brings the row the keyboard is at into sight.
    fn show_row(&self) {
        let processes = &self.processes;
        let to = processes.table.at();
        processes.list.scroll_to_item(to, ScrollStrategy::Nearest);
        processes.moved.set(true);
    }

    /// Where the row or field is that the keyboard has just gone to.
    pub(super) fn line_to_show(&self, window: &Window) -> Option<Bounds<Pixels>> {
        if !self.processes.moved.take() || self.page != Page::Processes {
            return None;
        }
        let at = self.controls.borrow().focused(window)?;
        match &*at {
            LIST => Some(self.row_place(self.processes.table.at(), window)),
            closer::FIELDS => self.processes.closer.as_ref()?.place(),
            _ => None,
        }
    }

    fn focus_on(&mut self, name: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.controls.get_mut().handle(name, cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Chooses what was pressed, by what was drawn there (SM-REQ-414). Whether it could be.
    fn press_row(&mut self, key: &Key, cx: &mut Context<Self>) -> bool {
        let done = self.processes.table.press(key);
        self.chose(cx);
        done
    }

    /// What is looked at closer goes with what is chosen, and stays when nothing is (SM-REQ-421).
    fn chose(&mut self, cx: &mut Context<Self>) {
        if let (Some(closer), Some(Of::Process(of))) =
            (&self.processes.closer, self.processes.table.chosen_one())
        {
            if !closer.of.id().is(of.id()) {
                self.look_closer(of);
            }
        }
        cx.notify();
    }

    fn look_closer(&mut self, of: Arc<Entry>) {
        if let Some(hub) = &mut self.processes.hub {
            hub.read_again(of.id(), Instant::now());
        }
        self.processes.closer = Some(Closer::new(of));
    }

    /// What Enter and two presses do: a process is looked at closer, and a group opened or closed (SM-REQ-419).
    fn open_row(
        &mut self,
        key: &Key,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Key::Group(_) = key {
            self.press_row(key, cx);
            let row = self.processes.table.row_at();
            let is_open = row.filter(|r| r.key == *key).and_then(|r| r.is_open);
            if let Some(is_open) = is_open {
                self.open_or_close(key, !is_open, cx);
            }
            return;
        }
        if !self.press_row(key, cx) {
            return self.say_why_not_chosen(key, cx);
        }
        if let Some(Of::Process(of)) = self.processes.table.chosen_one() {
            self.look_closer(of);
            if by_keyboard {
                self.focus_on(closer::FIELDS, window, cx);
            }
        }
    }

    fn say_why_not_chosen(&mut self, key: &Key, cx: &mut Context<Self>) {
        self.say(self.why_not_chosen(key), cx);
    }

    fn why_not_chosen(&self, key: &Key) -> SharedString {
        if self.processes.table.snapshot().is_none() {
            return self.processes.nothing();
        }
        let why = match self.processes.table.why_not(key) {
            Lost::Ended => words::NOT_CHOSEN_ENDED,
            Lost::Unseen => words::NOT_CHOSEN_UNSEEN,
            Lost::Unsure | Lost::Ungrouped => words::NOT_CHOSEN_UNSURE,
        };
        why.text()
    }

    fn open_or_close(&mut self, key: &Key, is_open: bool, cx: &mut Context<Self>) {
        self.processes.table.open(key, is_open, Instant::now());
        cx.notify();
    }

    fn open_all(&mut self, is_open: bool, cx: &mut Context<Self>) {
        self.processes.table.open_all(is_open, Instant::now());
        self.show_row();
        cx.notify();
    }

    fn go_to_row(&mut self, go: Go, cx: &mut Context<Self>) {
        if self.processes.table.go(go, Instant::now()).is_some() {
            self.show_row();
            self.chose(cx);
        }
    }

    fn go_aside(&mut self, is_right: bool, cx: &mut Context<Self>) {
        if self.processes.table.aside(is_right, Instant::now()) {
            self.show_row();
            self.chose(cx);
        }
    }

    pub(super) fn go_to_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Processes || self.asking.is_some() {
            return;
        }
        self.close_popup(window, cx);
        self.focus_on(SEARCH, window, cx);
        self.processes.search.update(cx, |s, cx| s.select_all(cx));
    }

    fn typed(&mut self, said: Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => self.search(cx),
            Said::Enter | Said::Down => self.focus_on(LIST, window, cx),
            // The other keys are bound for all of the window.
            _ => {}
        }
    }

    /// At once, and how much it is is said when no more is typed.
    fn search(&mut self, cx: &mut Context<Self>) {
        let processes = &mut self.processes;
        let query = Query::new(processes.search.read(cx).text(), processes.with_commands);
        let was = processes.table.chosen_one();
        let lost = processes.table.look_for(query, Instant::now());
        self.processes.word = SharedString::default();
        self.told_lost(lost, was, cx);
        self.processes.counting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPED).await;
            let _ = this.update(cx, |this, cx| {
                let count = match this.processes.table.is_looking() {
                    true if this.processes.table.count().0 == 0 => words::NONE_FOUND.text(),
                    _ => this.count(),
                };
                this.read_aloud(&count);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.processes.search.update(cx, |s, cx| s.set("", cx));
        self.search(cx);
    }

    fn search_commands(&mut self, cx: &mut Context<Self>) {
        self.processes.with_commands = !self.processes.with_commands;
        self.search(cx);
    }

    fn count(&self) -> SharedString {
        let (found, all) = self.processes.table.count();
        match self.processes.table.is_looking() {
            true => words::COUNT_FOUND.with(&[&found.to_string(), &all.to_string()]),
            false => words::COUNT_ALL.with(&[&all.to_string()]),
        }
    }

    /// Escape, when nothing is over the page.
    pub(super) fn dismiss_in_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Processes {
            return;
        }
        let at = self.controls.get_mut().focused(window);
        let is_at_search = at.as_ref().is_some_and(|at| at == SEARCH);
        if is_at_search && !self.processes.search.read(cx).text().is_empty() {
            self.clear_search(cx);
        } else if at.is_some_and(|at| at.starts_with(closer::PREFIX)) {
            self.close_closer(window, cx);
        }
    }

    fn close_closer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.processes.closer = None;
        self.focus_on(LIST, window, cx);
    }

    /// The parent of the one that is looked at closer, if it is certain that it is still there (SM-REQ-423).
    fn parent(&self) -> Option<Identity> {
        let closer = self.processes.closer.as_ref()?;
        let (id, _) = closer.of.parent.as_ref()?;
        let is_paused = self.processes.pause != Pause::No;
        let snapshot = self.processes.table.snapshot()?;
        let is_there = matches!(snapshot.find(id), Found::There(_));
        // Of the past it is not certain either, and that is said when it is tried.
        (closer.fate == Fate::Here && (is_there || is_paused)).then_some(*id)
    }

    fn go_to_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.parent() else { return };
        self.processes.search.update(cx, |s, cx| s.set("", cx));
        self.processes.counting = None;
        if self.processes.table.choose_one(&id, Instant::now()) {
            self.show_row();
            self.focus_on(LIST, window, cx);
            self.chose(cx);
        } else {
            self.say(words::PARENT_NOT_THERE.text(), cx);
        }
    }

    /// Opens the folder of the program's file, and never the file (SM-REQ-424).
    fn open_place(&mut self, of: &Entry, cx: &mut Context<Self>) {
        let Some(path) = of.text(|d| &d.path).value().filter(|p| !p.is_empty()) else {
            return;
        };
        // What is opened by an administrator's program would be one too (SM-REQ-120).
        if self.elevated {
            return self.say(words::OPEN_PLACE_ADMINISTRATOR.text(), cx);
        }
        if path.is_cut() {
            return self.place_shown(Err(NoPlace::Odd), cx);
        }
        let (path, mail) = (path.kept().to_vec(), self.mail.clone());
        // It may wait for a disk.
        std::thread::spawn(move || {
            mail.send(Letter::Place(crate::system::show_file(&path)));
        });
    }

    pub(super) fn place_shown(&mut self, result: Result<(), NoPlace>, cx: &mut Context<Self>) {
        let word = match result {
            Ok(()) => return,
            Err(NoPlace::Odd) => words::OPEN_PLACE_NOT.with(&[&words::OPEN_PLACE_ODD.text()]),
            Err(NoPlace::Gone) => words::OPEN_PLACE_GONE.text(),
            Err(NoPlace::Failed) => words::OPEN_PLACE_FAILED.text(),
        };
        self.say(word, cx);
    }

    /// The box to search in is drawn in pixels, and has to be told of the size of text.
    pub(super) fn fit_search(&mut self, window: &Window, cx: &mut Context<Self>) {
        let size = f32::from(window.rem_size()) * 0.875;
        if std::mem::replace(&mut self.processes.size, size) != size {
            self.processes
                .search
                .update(cx, |search, cx| search.resize(size, cx));
        }
    }

    /// In lengths of the text.
    fn widen(&mut self, field: Field, to: f32, window: &Window, cx: &mut Context<Self>) {
        let to = (to.clamp(WIDTHS.0, WIDTHS.1) * 4.).round() / 4.;
        self.processes.widths.insert(field.key().to_owned(), to);
        self.placed(window);
        cx.notify();
    }

    fn widths_back(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.processes.widths.clear();
        self.processes.aside = px(0.);
        self.placed(window);
        cx.notify();
    }
}

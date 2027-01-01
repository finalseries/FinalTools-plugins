//! What the pages have in common that are a list with a box to search in, and one of its rows looked at closer: what is
//! started when the person signs in, the services, and the connections. What is in a row, and what can be done with it, is
//! each page's own ([`Pane`]); [`view`] draws them.

mod view;

use std::cell::Cell as Flag;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    px, AnyElement, Bounds, Context, Div, Entity, Focusable, Pixels, ScrollHandle, ScrollStrategy,
    SharedString, Task, UniformListScrollHandle, Window,
};
use line_field::{Field as Line, Said};

use super::processes::popup::What;
use super::processes::{closer, search_box, Pause};
use super::saying::Saying;
use super::steady::Steady;
use super::{Page, Shell};
use crate::listing::{Listable, Listed, Lost, Table};
use crate::processes::copy;
use crate::processes::field::{Cell, State};
use crate::processes::table::Go;
use crate::processes::Entry;
use crate::services::Service;
use crate::theme::Palette;
use crate::words::{self, Word};

/// As on the page of processes.
const STILL: Duration = Duration::from_secs(3);
pub const TYPED: Duration = Duration::from_millis(500);

/// One thing there is to know of a row.
pub trait Column: Copy + Eq + 'static {
    fn name(self) -> Word;
    /// Its name among the controls.
    fn key(self) -> &'static str;
    /// What another program says, and not this one.
    fn is_of_others(self) -> bool;
    /// The largest comes first when it is chosen (SM-REQ-409).
    fn is_number(self) -> bool {
        false
    }
    /// What there is to know about its value.
    fn what(self) -> Option<Word> {
        None
    }
    /// It may be very long.
    fn is_long(self) -> bool {
        false
    }
}

/// How the row is that is looked at closer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Here,
    /// Nobody knows of it at the moment, and why.
    Unknown(State),
    /// It is not in the list any more, and when that was found, in milliseconds since 1970.
    Gone(i64),
}

/// How one is that is in the list. When it went is not kept there.
pub(super) fn fate<R>(of: &Listed<R>) -> Fate {
    match of.is_gone {
        true => Fate::Gone(0),
        false => Fate::Here,
    }
}

/// The words of one page.
pub struct Words {
    pub title: Word,
    /// What is in the box to search in, and all that is to be said of it.
    pub short: Word,
    pub hint: Word,
    /// How many there are, and how many were found of them.
    pub count: Word,
    pub found: Word,
    pub none_found: Word,
    pub clear: Word,
    pub gone: Word,
    pub lost: Word,
    pub not_chosen: Word,
    pub nothing_chosen: Word,
}

pub type Does = Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;
/// Of a menu: what it is called, why it cannot be done, and what it does.
pub type Item = (SharedString, Option<SharedString>, Does);

pub type KeyOf<P> = <<P as Pane>::Row as Listable>::Key;
pub type QueryOf<P> = <<P as Pane>::Row as Listable>::Query;

/// Something that stands beside a value, as short as it is in a list.
#[derive(Clone)]
pub enum Beside {
    Own(SharedString),
    /// The services that run in that process (SM-REQ-810).
    Services(Arc<Vec<Arc<Service>>>),
}

/// Does something with the page of that kind, or else what is not one of them.
macro_rules! on_pane {
    ($page:expr, $p:ident => $does:expr, _ => $or:expr) => {
        match $page {
            $crate::shell::Page::Startup => {
                type $p = $crate::shell::startup::OfStartup;
                $does
            }
            $crate::shell::Page::Services => {
                type $p = $crate::shell::services::OfServices;
                $does
            }
            $crate::shell::Page::Links => {
                type $p = $crate::shell::links::OfLinks;
                $does
            }
            _ => $or,
        }
    };
}
pub(super) use on_pane;

pub trait Pane: Sized + 'static {
    type Field: Column;
    type Row: Listable<Field = Self::Field>;

    const PAGE: Page;
    /// How the names of its controls begin.
    const KEY: &'static str;
    /// The list, the box to search in, and what is looked at closer, among the controls.
    const LIST: &'static str;
    const SEARCH: &'static str;
    const FIELDS: &'static str;
    const WORDS: Words;
    const COLUMNS: &'static [Self::Field];
    /// The same as they are on the screen, from the left. What a setting or a copy counts by is the order above.
    const SHOWN: &'static [Self::Field];
    /// The one that is below the first, in smaller letters.
    const UNDER: Option<Self::Field>;
    /// How high a row is where there is room for the columns, in lengths of the text.
    const ROW: f32;
    /// The room for what is at the end of a row.
    const END: f32 = 0.;
    fn end_room(_: &Shell) -> f32 {
        Self::END
    }
    /// The same where that is not always so.
    fn shown(_: &Shell) -> &'static [Self::Field] {
        Self::SHOWN
    }
    fn lines(_: &Shell) -> [&'static [Self::Field]; 2] {
        Self::LINES
    }
    /// Of one that is looked at closer.
    const ALL: &'static [Self::Field];
    /// Where there is little room each row has two lines. The last of each takes what is left.
    const LINES: [&'static [Self::Field]; 2];
    /// With less room than this, in lengths of the text, the columns say nothing any more.
    const ROOM: f32;
    /// What is looked at closer stays when it is not in the list any more.
    const STAYS: bool;
    /// One of the same key is the same again, also after it was gone.
    const RETURNS: bool;

    fn of(shell: &Shell) -> &List<Self>;
    fn of_mut(shell: &mut Shell) -> &mut List<Self>;

    /// What a row is called, wherever it is spoken of.
    fn name(row: &Self::Row) -> String;
    fn cell(shell: &Shell, row: &Self::Row, field: Self::Field, fate: Fate) -> Cell;
    /// The same as short as it is in a list.
    fn short(shell: &Shell, row: &Self::Row, field: Self::Field, fate: Fate) -> Cell {
        Self::cell(shell, row, field, fate)
    }
    /// The same where each row has two lines, and no title says what it is.
    fn in_lines(shell: &Shell, row: &Self::Row, field: Self::Field, fate: Fate) -> Cell {
        Self::short(shell, row, field, fate)
    }
    /// Whether it is worth reading out with each row.
    fn is_said(_: &Self::Row, _: Self::Field) -> bool {
        true
    }
    /// Whether it is nothing much, so that it does not stand out among the others.
    fn is_faint(_: &Self::Row, _: Self::Field) -> bool {
        false
    }
    fn beside(shell: &Shell, row: &Self::Row, field: Self::Field, fate: Fate) -> Vec<Beside>;
    /// A picture before a value, and what is at the end of a row. Neither says anything that is not said in words, too.
    fn mark(_: &Shell, _: &Self::Row, _: Self::Field, _: Fate, _: Palette) -> Option<AnyElement> {
        None
    }
    fn end(_: &Shell, _: &Self::Row, _: Palette, _: &mut Context<Shell>) -> Option<AnyElement> {
        None
    }
    /// What stands above the rest of one that is looked at closer, and its picture there.
    const HEAD: Self::Field = Self::ALL[0];
    fn picture(_: &Shell, _: &Self::Row, _: Palette) -> Option<AnyElement> {
        None
    }
    /// The process it is of, for its name as people know it.
    fn program<'a>(_: &'a Shell, _: &Self::Row) -> Option<&'a Entry> {
        None
    }
    /// It belongs to the one above it, whose first value is not written once more.
    fn is_joined(_: &Self::Row, _: &Self::Row) -> bool {
        false
    }
    /// How many belong together, and what they come to, where that is said.
    fn joined(_: &[&Self::Row]) -> Option<SharedString> {
        None
    }
    fn wide(of: Div, field: Self::Field) -> Div;

    fn query(shell: &Shell, cx: &gpui::App) -> Option<QueryOf<Self>>;
    /// What else than a text is looked for, as people read it.
    fn filter(_: &Shell) -> Option<String> {
        None
    }
    fn clear_filter(_: &mut Shell) {}
    fn sort(shell: &mut Shell, by: Self::Field, falling: bool, cx: &mut Context<Shell>);
    fn copy_row(shell: &mut Shell, row: &Self::Row, cx: &mut Context<Shell>);
    fn copy_cell(
        shell: &mut Shell,
        row: &Self::Row,
        field: Self::Field,
        fate: Fate,
        cx: &mut Context<Shell>,
    );

    /// What all of it comes to, and what there is to know first.
    fn headline(shell: &Shell) -> SharedString;
    fn remark(shell: &Shell) -> SharedString;
    /// What is beside that.
    fn beside_headline(_: &Shell, _: &mut Context<Shell>) -> Vec<AnyElement> {
        Vec::new()
    }
    /// What is above the list: by what it is shown, and what is done with the one that is chosen.
    fn above(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement>;
    fn tools(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement>;
    /// What is below it, and in its place when there is nothing in it.
    fn below(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement>;
    fn nothing(shell: &Shell) -> Word;
    /// Of what is looked at closer: what is beside its name, what there is to be said of it, and what can be done.
    fn tags(shell: &Shell, row: &Self::Row) -> Vec<SharedString>;
    fn notes(shell: &Shell, row: &Self::Row, fate: Fate) -> Vec<SharedString>;
    fn buttons(shell: &Shell, prefix: &str, cx: &mut Context<Shell>) -> Vec<AnyElement>;
    fn menu(shell: &Shell, row: &Self::Row) -> Vec<Item>;
    /// Another one is looked at closer, or none.
    fn looked(_: &Shell) {}
    /// One was opened to be looked at closer, be it the same again, another took its place, or that was closed.
    fn opened_or_closed(_: &mut Shell) {}
}

pub struct Closer<R> {
    /// The field the keyboard is at.
    pub at: usize,
    pub row: R,
    pub fate: Fate,
}

pub struct List<P: Pane> {
    pub table: Table<P::Row>,
    pub still: Option<Instant>,
    pub list: UniformListScrollHandle,
    pub search: Entity<Line>,
    counting: Option<Task<()>>,
    pub closer: Option<Closer<P::Row>>,
    fields: ScrollHandle,
    /// The keyboard has gone to another row or field, which is to be in sight.
    pub moved: Flag<bool>,
    said: Steady,
    /// What was chosen, also while nobody knows of it, and why that is.
    chosen: Option<P::Row>,
    lack: Option<State>,
    /// The last word on what was done here.
    pub word: Saying,
    pub pause: Pause,
    /// When what is shown was read, in milliseconds since 1970.
    pub clock: Option<i64>,
}

impl<P: Pane> List<P> {
    pub fn new(
        order: (P::Field, bool),
        colors: &Rc<Flag<Palette>>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> List<P> {
        let hint = P::WORDS.hint.text();
        List {
            table: Table::new(order.0, order.1),
            still: None,
            list: UniformListScrollHandle::new(),
            search: search_box(
                P::WORDS.short.text(),
                hint,
                colors,
                Shell::typed_in::<P>,
                window,
                cx,
            ),
            counting: None,
            closer: None,
            fields: ScrollHandle::new(),
            moved: Flag::new(false),
            said: Steady::default(),
            chosen: None,
            lack: None,
            word: Saying::default(),
            pause: Pause::No,
            clock: None,
        }
    }

    /// The field the keyboard is at in what is looked at closer, as long as that is open.
    pub fn field(&self) -> Option<usize> {
        self.closer.as_ref().map(|closer| closer.at)
    }

    /// How many were found is not said of another page.
    pub fn left(&mut self) {
        self.counting = None;
    }

    fn keep_still(&mut self) {
        self.still = Some(Instant::now() + STILL);
    }

    fn show_row(&self) {
        let to = self.table.at();
        self.list.scroll_to_item(to, ScrollStrategy::Nearest);
        self.moved.set(true);
    }

    /// What is looked at closer goes with what is chosen.
    fn follow(&mut self) {
        let row = self.table.chosen_row();
        self.chosen = row.cloned();
        self.lack = None;
        if let (Some(row), Some(closer)) = (row, &mut self.closer) {
            closer.row = row.clone();
            closer.fate = Fate::Here;
        }
    }
}

impl Shell {
    /// Shows what was read at `clock`. `lacking` says why nobody knows whether one is there.
    pub(super) fn take_rows<P: Pane>(
        &mut self,
        rows: Vec<P::Row>,
        lacking: impl Fn(&KeyOf<P>) -> Option<State>,
        clock: i64,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let is_open = self.asking.is_some() || self.has_popup();
        let list = P::of_mut(self);
        let is_still = is_open || list.still.is_some_and(|still| now < still);
        let is_unknown = |key: &KeyOf<P>| lacking(key).is_some();
        let was = list.chosen.clone();
        let lost = list.table.take(rows, is_unknown, is_still, now);
        list.clock = Some(clock);
        if list.pause == Pause::Ending {
            list.pause = Pause::No;
        }
        list.lack = list.table.chosen().and_then(&lacking);
        if let Some(row) = list.table.chosen_row() {
            list.chosen = Some(row.clone());
        }
        if let Some(closer) = &mut list.closer {
            let is_over = matches!(closer.fate, Fate::Gone(_));
            match list.table.find(closer.row.key()) {
                _ if is_over && !P::RETURNS => {}
                Some(row) => {
                    closer.row = row.clone();
                    closer.fate = Fate::Here;
                }
                None => match lacking(closer.row.key()) {
                    Some(why) if !is_over => closer.fate = Fate::Unknown(why),
                    None if !is_over => closer.fate = Fate::Gone(clock),
                    _ => {}
                },
            }
        }
        self.told_lost_row::<P>(lost, was, cx);
        cx.notify();
    }

    fn told_lost_row<P: Pane>(
        &mut self,
        lost: Option<Lost>,
        was: Option<P::Row>,
        cx: &mut Context<Self>,
    ) {
        let Some(lost) = lost else { return };
        let list = P::of_mut(self);
        list.chosen = None;
        if !P::STAYS {
            list.closer = None;
        }
        let word = match lost {
            Lost::Gone => P::WORDS.lost,
            Lost::Unseen => words::LOST_UNSEEN,
        };
        let name = move || was.as_ref().map_or_else(String::new, P::name);
        self.say_on(P::PAGE, Saying::of(move || word.with(&[&name()])), cx);
    }

    pub(super) fn adopt_search<P: Pane>(&mut self, cx: &mut Context<Self>) {
        let field = P::of(self).search.focus_handle(cx);
        self.controls.get_mut().adopt(P::SEARCH, field);
    }

    /// Where the row or the field is that the keyboard has gone to.
    pub(super) fn listed_place<P: Pane>(
        &self,
        at: &str,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        let list = P::of(self);
        if at == P::LIST {
            Some(self.listed_row_place::<P>(window))
        } else if at == P::FIELDS {
            closer::place_in(list.field()?, &list.fields)
        } else {
            None
        }
    }

    /// By what was drawn there. Whether it could be chosen.
    pub(super) fn press_listed<P: Pane>(&mut self, key: &KeyOf<P>, cx: &mut Context<Self>) -> bool {
        let list = P::of_mut(self);
        let done = list.table.press(key);
        if !done && !P::STAYS {
            list.closer = None;
        }
        self.follow_in::<P>();
        P::looked(self);
        cx.notify();
        done
    }

    /// What was noted of the one that was looked at closer is not of another one.
    fn follow_in<P: Pane>(&mut self) {
        let list = P::of_mut(self);
        let key = |list: &List<P>| Some(list.closer.as_ref()?.row.key().clone());
        let was = key(list);
        list.follow();
        if key(list) != was {
            P::opened_or_closed(self);
        }
    }

    /// What Enter and two presses do, and nothing else (SM-REQ-714, 827).
    pub(super) fn open_listed<P: Pane>(
        &mut self,
        key: &KeyOf<P>,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.press_listed::<P>(key, cx) {
            return self.say(P::WORDS.not_chosen, cx);
        }
        let list = P::of_mut(self);
        let row = list.table.chosen_row().cloned();
        list.closer = row.map(|row| Closer {
            at: 0,
            row,
            fate: Fate::Here,
        });
        list.fields.set_offset(gpui::Point::default());
        P::opened_or_closed(self);
        P::looked(self);
        if by_keyboard {
            self.focus_on(P::FIELDS, window, cx);
        }
    }

    /// The same button again closes it.
    pub(super) fn look_or_not_in<P: Pane>(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if P::of(self).closer.is_some() {
            return self.close_listed::<P>(window, cx);
        }
        match self.chosen_in::<P>().map(|row| row.key().clone()) {
            Ok(key) => self.open_listed::<P>(&key, false, window, cx),
            Err(why) => self.say(why, cx),
        }
    }

    fn close_listed<P: Pane>(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        P::of_mut(self).closer = None;
        P::opened_or_closed(self);
        self.focus_on(P::LIST, window, cx);
    }

    pub(super) fn go_in<P: Pane>(&mut self, go: Go, cx: &mut Context<Self>) {
        let list = P::of_mut(self);
        if let Some(is_chosen) = list.table.go(go, Instant::now()) {
            if !is_chosen && !P::STAYS {
                list.closer = None;
            }
            self.follow_in::<P>();
            P::of(self).show_row();
            P::looked(self);
            cx.notify();
        }
    }

    /// Chooses that one wherever it is, and nothing is looked for any more. Whether it is there.
    pub(super) fn choose_listed<P: Pane>(
        &mut self,
        key: &KeyOf<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        P::clear_filter(self);
        let list = P::of_mut(self);
        list.search.update(cx, |s, cx| s.set("", cx));
        list.table.look_for(None, Instant::now());
        list.counting = None;
        let is_there = self.press_listed::<P>(key, cx);
        if is_there {
            P::of(self).show_row();
            self.focus_on(P::LIST, window, cx);
        }
        is_there
    }

    /// By this column; the other way round if it was already (SM-REQ-409).
    fn sort_in<P: Pane>(&mut self, by: P::Field, cx: &mut Context<Self>) {
        let (was, falling) = P::of(self).table.order();
        let falling = match was == by {
            true => !falling,
            false => by.is_number(),
        };
        P::sort(self, by, falling, cx);
        let word = match falling {
            true => words::SORTED_FALLING,
            false => words::SORTED_RISING,
        };
        self.read_aloud(&word.with(&[&by.name().text()]));
        cx.notify();
    }

    fn typed_in<P: Pane>(&mut self, said: Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => self.search_in::<P>(cx),
            Said::Enter | Said::Down => self.focus_on(P::LIST, window, cx),
            _ => {}
        }
    }

    /// At once, and how much it is is said when no more is typed.
    pub(super) fn search_in<P: Pane>(&mut self, cx: &mut Context<Self>) {
        let query = P::query(self, cx);
        let list = P::of_mut(self);
        let was = list.chosen.clone();
        let lost = list.table.look_for(query, Instant::now());
        list.word = Saying::default();
        self.told_lost_row::<P>(lost, was, cx);
        let counting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPED).await;
            let _ = this.update(cx, |this, cx| {
                let count = this.count_in::<P>();
                this.read_aloud(&count);
                cx.notify();
            });
        });
        P::of_mut(self).counting = Some(counting);
        cx.notify();
    }

    fn clear_in<P: Pane>(&mut self, cx: &mut Context<Self>) {
        P::clear_filter(self);
        P::of(self).search.clone().update(cx, |s, cx| s.set("", cx));
        self.search_in::<P>(cx);
    }

    /// How many were found by what, and how many there are (SM-REQ-830).
    pub(super) fn count_in<P: Pane>(&self) -> SharedString {
        let table = &P::of(self).table;
        let (found, all) = table.count();
        if all == 0 {
            // Nothing is said to be so many before it is known.
            return P::nothing(self).text();
        }
        let count = match table.is_looking() {
            true if found == 0 => P::WORDS.none_found.text(),
            true => P::WORDS.found.with(&[&found.to_string(), &all.to_string()]),
            false => return P::WORDS.count.with(&[&all.to_string()]),
        };
        match P::filter(self) {
            Some(filter) => words::FILTERED_BY.with(&[&count, &filter]),
            None => count,
        }
    }

    /// Escape, when nothing is over the page.
    pub(super) fn dismiss_in<P: Pane>(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        let at = at.as_deref().unwrap_or_default();
        if at == P::SEARCH && !P::of(self).search.read(cx).text().is_empty() {
            P::of(self).search.clone().update(cx, |s, cx| s.set("", cx));
            self.search_in::<P>(cx);
        } else if at == P::FIELDS || at.starts_with(&view::of_closer::<P>()) {
            self.close_listed::<P>(window, cx);
        }
    }

    fn open_menu_in<P: Pane>(
        &mut self,
        key: &KeyOf<P>,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.press_listed::<P>(key, cx) {
            return self.say(P::WORDS.not_chosen, cx);
        }
        self.open_popup(What::Listed(at), "menu-0".into(), window, cx);
    }

    fn open_menu_in_by_keyboard<P: Pane>(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = P::of(self).table.key_seen(Instant::now()) else {
            return;
        };
        let place = self.listed_row_place::<P>(window);
        let at = place.origin + gpui::point(px(24.), place.size.height);
        self.open_menu_in::<P>(&key, at, window, cx);
    }

    /// The usual key: of a field that is looked at that one, or else the row that is chosen (SM-REQ-742, 837, 838).
    pub(super) fn copy_in<P: Pane>(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        match at.is_some_and(|at| at == P::FIELDS) {
            true => self.copy_field_in::<P>(cx),
            false => self.copy_row_in::<P>(cx),
        }
    }

    fn copy_field_in<P: Pane>(&mut self, cx: &mut Context<Self>) {
        let closer = P::of(self).closer.as_ref();
        if let Some((at, row, fate)) = closer.map(|c| (c.at, c.row.clone(), c.fate)) {
            P::copy_cell(self, &row, P::ALL[at], fate, cx);
        }
    }

    fn copy_row_in<P: Pane>(&mut self, cx: &mut Context<Self>) {
        match self.chosen_in::<P>().cloned() {
            Ok(row) => P::copy_row(self, &row, cx),
            Err(why) => self.say(why, cx),
        }
    }

    /// The row that is chosen, or why there is none that something could be done with.
    pub(super) fn chosen_in<P: Pane>(&self) -> Result<&P::Row, SharedString> {
        let list = P::of(self);
        list.table.chosen_row().ok_or_else(|| match list.lack {
            Some(why) => why.whole(),
            None => P::WORDS.nothing_chosen.text(),
        })
    }

    /// The one that can be done something with: the one that is looked at closer, which may not be there any more, or else
    /// the row that is chosen.
    pub(super) fn meant_in<P: Pane>(&self, is_closer: bool) -> Result<&P::Row, SharedString> {
        let closer = P::of(self).closer.as_ref().filter(|_| is_closer);
        match closer.map(|closer| (closer.fate, &closer.row)) {
            Some((Fate::Here, row)) => Ok(row),
            Some((Fate::Unknown(why), _)) => Err(why.whole()),
            Some((Fate::Gone(_), _)) => Err(P::WORDS.gone.text()),
            None => self.chosen_in::<P>(),
        }
    }

    /// All of its columns as they are shown.
    pub(super) fn copy_cells<P: Pane>(&self, row: &P::Row) {
        let titles: Vec<Word> = P::COLUMNS.iter().map(|f| f.name()).collect();
        let cells = P::COLUMNS
            .iter()
            .map(|f| P::cell(self, row, *f, Fate::Here));
        let cells: Vec<Cell> = cells.collect();
        self.copy(move |names| copy::table(&titles, &cells, names));
    }

    pub(super) fn copy_one<P: Pane>(&self, row: &P::Row, field: P::Field, fate: Fate) {
        let cell = P::cell(self, row, field, fate);
        self.copy(move |names| copy::cell(&cell, names));
    }

    /// Stops reading for the page, or has it go on (SM-REQ-415, 827). Whether it goes on.
    pub(super) fn pause_in<P: Pane>(&mut self, cx: &mut Context<Self>) -> bool {
        let list = P::of_mut(self);
        let goes_on = list.pause == Pause::Yes;
        list.pause = match goes_on {
            true => Pause::Ending,
            false => Pause::Yes,
        };
        if let Some(paused) = self.paused_in::<P>().filter(|_| !goes_on) {
            self.read_aloud(&paused);
        }
        cx.notify();
        goes_on
    }

    /// That what is shown is of the past, and of when.
    pub(super) fn paused_in<P: Pane>(&self) -> Option<SharedString> {
        let list = P::of(self);
        if list.pause == Pause::No {
            return None;
        }
        let at = list.clock.map(super::processes::time_of);
        let at = at.unwrap_or_else(|| words::LOADING.text().to_string());
        Some(words::PAUSED.with(&[&at]))
    }
}

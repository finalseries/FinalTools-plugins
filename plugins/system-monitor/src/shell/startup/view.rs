//! How the page is drawn. In a window with little room each row has two lines, and nothing has to be moved aside.

use std::ops::Range;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, point, px, relative, rems, size, uniform_list, AnyElement, Bounds, Context, Div,
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Role, SharedString, Window,
};

use super::super::controls::Region;
use super::super::processes::closer::{FieldList, OneField};
use super::super::processes::list::{tag, BAR, WIDE};
use super::super::values::{named_quietly, spoken};
use super::super::view::{words_of, NARROW};
use super::super::{Down, End, Home, PageDown, PageUp, Shell, Up};
use super::{name, FIELDS, LIST, SEARCH};
use crate::processes::field::State as Lacking;
use crate::processes::table::Go;
use crate::source::Shown;
use crate::startup::hub::{Row, Told};
use crate::startup::item::State;
use crate::startup::table::{
    beside_name, cell, notes, place_name, why_locked, Field, Listed, ALL, COLUMNS,
};
use crate::startup::Key;
use crate::theme::{color, Palette};
use crate::words::{self, Word};

/// How the names of the controls of what is looked at closer begin.
pub const OF_CLOSER: &str = "startup-closer-";
const TITLE: &str = "startup-title-";

/// How high a row is, in lengths of the text: of one line, and of two.
const LINE: f32 = 1.75;
const LINES: f32 = 3.1;
/// With less room than this beside each other the columns say nothing any more.
const ROOM: f32 = 50.;

const LISTED: FieldList = FieldList {
    name: FIELDS,
    count: ALL.len(),
    at: |this| Some((this.startup.closer?, &this.startup.fields)),
    go: |this, to| {
        this.startup.closer = Some(to);
        this.startup.moved.set(true);
    },
};

/// How wide a column is.
fn wide(of: Div, field: Field) -> Div {
    match field {
        Field::State => of.flex_none().w(rems(6.5)),
        Field::Scope => of.flex_none().w(rems(5.5)),
        Field::Source => of.flex_none().w(rems(8.5)),
        Field::Name => of.flex_basis(relative(0.4)).flex_grow(1.).min_w_0(),
        _ => of.flex_basis(relative(0.3)).flex_grow(1.).min_w_0(),
    }
}

/// The same for the same row, wherever it is.
fn id_of(key: &Key) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("startup-{:x}", hasher.finish())
}

/// What is said of a row, all of it as it is now.
fn said(of: &Listed) -> String {
    let mut all = vec![spoken(&cell(&of.row, Field::Name))];
    if of.is_gone {
        all.push(words::STARTUP_GONE.text().to_string());
    }
    let beside = beside_name(&of.row).into_iter();
    all.extend(beside.map(|word| word.text().to_string()));
    for field in &COLUMNS[1..] {
        let value = spoken(&cell(&of.row, *field));
        all.push(format!("{} {value}", field.name().text()));
    }
    all.join(&words::AND.text())
}

impl Shell {
    fn has_columns(&self, window: &Window) -> bool {
        let whole = window.viewport_size().width / window.rem_size();
        let pages = if whole < NARROW { 0. } else { 12. };
        let is_beside = self.startup.closer.is_some() && whole >= WIDE;
        let closer = if is_beside { 24.5 } else { 0. };
        whole - pages - closer - 1.5 >= ROOM
    }

    /// How high a row is, in lengths of the text.
    pub(in super::super) fn startup_row(&self, window: &Window) -> f32 {
        match self.has_columns(window) {
            true => LINE,
            false => LINES,
        }
    }

    /// Where the row the keyboard is at is in the window, whether it can be seen or not.
    pub(super) fn startup_row_place(&self, window: &Window) -> Bounds<Pixels> {
        let list = self.startup.list.0.borrow().base_handle.clone();
        let high = window.rem_size() * self.startup_row(window);
        let view = list.bounds();
        let top = view.top() + list.offset().y + high * self.startup.table.at() as f32;
        let top = top.clamp(view.top(), (view.bottom() - high).max(view.top()));
        Bounds::new(point(view.left(), top), size(view.size.width, high))
    }

    pub(in super::super) fn startup_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.processes.colors.set(self.colors());
        let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
        let above = self.above_startup(window, cx);
        let list = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.startup_list(window, cx))
            .child(self.below_startup(cx));
        let closer = self.startup_closer(window, cx).map(|closer| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .map(|d| match is_wide {
                    true => d.w(rems(24.)),
                    false => d.flex_grow(1.),
                })
                .child(closer)
        });
        let both = div()
            .flex_grow(1.)
            .flex_shrink_0()
            .flex()
            .when(!is_wide, |d| d.flex_col())
            .gap_2()
            .child(list)
            .children(closer);
        let page = div().flex_1().min_h_0().flex().flex_col().gap_2();
        self.dragged(page.child(above).child(both), cx)
            .into_any_element()
    }

    fn above_startup(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_text = !self.startup.search.read(cx).text().is_empty();
        let search = self.search_view(SEARCH, &self.startup.search, window, cx);
        let clear = has_text.then(|| {
            self.button(
                "startup-clear",
                words::SEARCH_CLEAR.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_startup_search(cx),
            )
        });
        let mut buttons = vec![
            self.switch_button("startup-switch", cx),
            self.startup_place_button("startup-place", cx),
        ];
        buttons.push(self.startup_settings_button("startup-settings", cx));
        let row = || div().flex().flex_wrap().items_center().gap_1();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(row().child(search).children(clear))
            .child(row().children(buttons))
    }

    /// The one button that changes anything here. It says what it does, or why it does nothing.
    fn switch_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let row = self.startup.table.chosen_row().cloned();
        let label = switch_word(row.as_ref());
        let why = match &row {
            Some(row) => {
                self.offers(row);
                self.why_not_switched(row)
            }
            None => Some(words::STARTUP_NOTHING_CHOSEN.text()),
        };
        let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| match &row
        {
            Some(row) => this.switch_startup(row, window, cx),
            None => this.say(words::STARTUP_NOTHING_CHOSEN.text(), cx),
        };
        self.button_or_why(id, label.text(), why, Region::Page, cx, does)
    }

    fn startup_place_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let why = self.why_no_startup_place();
        self.button_or_why(
            id,
            words::OPEN_PLACE.text(),
            why,
            Region::Page,
            cx,
            |this, _, cx| this.open_startup_place(cx),
        )
    }

    fn startup_settings_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        self.button(
            id,
            words::STARTUP_SETTINGS.text(),
            Region::Page,
            cx,
            |this, _, cx| this.open_startup_settings(cx),
        )
    }

    fn startup_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let has_columns = self.has_columns(window);
        let titles = COLUMNS.map(|field| {
            let title = self.startup_title(field, cx);
            match has_columns {
                true => wide(div(), field).child(title.w_full()),
                false => div().flex_none().child(title),
            }
        });
        let titles = div()
            .flex_none()
            .w_full()
            .flex()
            .when(!has_columns, |d| d.flex_wrap())
            .when(has_columns, |d| d.pr(BAR))
            .border_b_1()
            .border_color(color(colors.line))
            .bg(color(colors.side))
            .children(titles);
        let body = match self.startup.table.rows().is_empty() {
            true => self.no_startup_rows(cx),
            false => self.startup_rows(window, cx),
        };
        div()
            .flex_1()
            .min_h(rems(14.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(color(colors.line))
            .bg(color(colors.card))
            .child(titles)
            .child(body)
    }

    fn startup_title(&self, field: Field, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let colors = self.colors();
        let (by, falling) = self.startup.table.order();
        let name = field.name().text();
        let label = match (by == field, falling) {
            (true, true) => words::SORTED_FALLING.with(&[&name]),
            (true, false) => words::SORTED_RISING.with(&[&name]),
            _ => name.clone(),
        };
        let arrow = (by == field).then_some(if falling { "\u{2193}" } else { "\u{2191}" });
        let inside = div()
            .w_full()
            .px_1()
            .py(rems(0.15))
            .flex()
            .items_center()
            .gap_1()
            .rounded_sm()
            .hover(|d| d.bg(color(colors.hover)))
            .when(by == field, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(div().min_w_0().truncate().child(name))
            .children(arrow);
        self.pressable(
            format!("{TITLE}{}", field.key()).into(),
            Role::Button,
            label,
            Some(Region::Page),
            cx,
            move |this, _, cx| this.sort_startup(field, cx),
        )
        .p_0()
        .child(inside)
    }

    /// Which places are still to come, and what is wrong with the others.
    fn startup_places(&self) -> (Vec<String>, Vec<SharedString>) {
        let (mut reading, mut wrong) = (Vec::new(), Vec::new());
        for (of, shown) in &self.startup.places {
            let place = place_name(*of);
            let why = match shown {
                Shown::Reading => {
                    reading.push(place);
                    continue;
                }
                Shown::Value(Ok(())) => continue,
                Shown::Value(Err(why)) => Lacking::NotRead(*why),
                Shown::Unavailable(lack) => Lacking::Unavailable(*lack),
            };
            wrong.push(words::IS.with(&[&place, &why.whole()]));
        }
        (reading, wrong)
    }

    /// Why there is not one row.
    pub(super) fn no_startup_word(&self) -> Word {
        let (_, all) = self.startup.table.count();
        let (reading, wrong) = self.startup_places();
        match all > 0 {
            true => words::STARTUP_NONE_FOUND,
            false if !reading.is_empty() || self.startup.places.is_empty() => words::LOADING,
            // It is never said that there are none when that is not known (SM-EDGE-710).
            false if !wrong.is_empty() => words::STARTUP_NONE_READ,
            false => words::STARTUP_NONE,
        }
    }

    fn no_startup_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_none_found = self.startup.table.count().1 > 0;
        let word = self.no_startup_word();
        let clear = is_none_found.then(|| {
            self.button(
                "startup-none-clear",
                words::SEARCH_CLEAR.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_startup_search(cx),
            )
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(words_of("startup-none", word.text()))
            .children(clear)
            .into_any_element()
    }

    fn startup_rows(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (handle, mark) = self.controls.borrow_mut().part_in_page(LIST, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let table = &self.startup.table;
        let count = table.rows().len();
        let rows = cx.processor(|this: &mut Shell, range: Range<usize>, window, cx| {
            let rows = this.startup.table.rows().clone();
            let range = range.start.min(rows.len())..range.end.min(rows.len());
            let handle = this.controls.borrow_mut().handle(LIST, cx);
            let is_focused = handle.is_focused(window);
            let has_columns = this.has_columns(window);
            range
                .map(|n| this.startup_row_view(n, &rows[n], has_columns, is_focused, cx))
                .collect::<Vec<_>>()
        });
        let list = uniform_list("startup-rows", count, rows)
            .track_scroll(&self.startup.list)
            .size_full();
        // The one the keyboard is at is there for a screen reader also when it is out of sight.
        let at = table.row_at().map(|row| {
            let place = self.startup_row_place(window);
            let view = self.startup.list.0.borrow().base_handle.bounds();
            let id = format!("at-{}", id_of(row.key()));
            self.startup_node(id, table.at(), row, cx)
                .aria_active_descendant()
                .absolute()
                .left_0()
                .top(place.top() - view.top())
                .w_full()
                .h(place.size.height)
        });
        let sight = {
            let view = self.startup.list.0.borrow().base_handle.bounds().size;
            let count = view.height / (window.rem_size() * self.startup_row(window));
            (count as isize - 1).max(1)
        };
        let go =
            |go: Go| move |this: &mut Shell, cx: &mut Context<Shell>| this.go_in_startup(go, cx);
        let (down, up) = (go(Go::By(1)), go(Go::By(-1)));
        let (first, last) = (go(Go::First), go(Go::Last));
        let (page_down, page_up) = (go(Go::By(sight)), go(Go::By(-sight)));
        div()
            .id(LIST)
            .role(Role::ListBox)
            .aria_label(words::STARTUP.text())
            .aria_size_of_set(count)
            .track_focus(&handle)
            .flex_1()
            .min_h_0()
            .relative()
            .on_action(cx.listener(move |this, _: &Down, _, cx| down(this, cx)))
            .on_action(cx.listener(move |this, _: &Up, _, cx| up(this, cx)))
            .on_action(cx.listener(move |this, _: &Home, _, cx| first(this, cx)))
            .on_action(cx.listener(move |this, _: &End, _, cx| last(this, cx)))
            .on_action(cx.listener(move |this, _: &PageDown, _, cx| page_down(this, cx)))
            .on_action(cx.listener(move |this, _: &PageUp, _, cx| page_up(this, cx)))
            .on_key_down(cx.listener(Self::key_at_startup))
            .on_mouse_move(cx.listener(|this, _, _, _| this.keep_startup_still()))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.keep_startup_still()))
            .children(at)
            .child(mark)
            .child(
                div()
                    .id("startup-others")
                    .role(Role::Group)
                    .aria_size_of_set(count)
                    .absolute()
                    .inset_0()
                    .right(BAR)
                    .child(list),
            )
            .children(self.down_bar(window, cx))
            .into_any_element()
    }

    fn key_at_startup(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = e.keystroke.modifiers;
        if held.alt || held.platform || held.control || e.is_held {
            return;
        }
        match (held.shift, e.keystroke.key.as_str()) {
            (false, "enter") => {
                let key = self.startup.table.key_seen(std::time::Instant::now());
                if let Some(key) = key {
                    self.open_startup(&key, true, window, cx);
                }
            }
            (false, "menu") | (true, "f10") => self.open_startup_menu_by_keyboard(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What a screen reader has of a row, and does with it.
    fn startup_node(
        &self,
        id: String,
        n: usize,
        row: &Listed,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let key = row.key().clone();
        let come_to = std::rc::Rc::new(cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.focus_on(LIST, window, cx);
                this.press_startup(&key, cx);
            }
        }));
        let press = come_to.clone();
        named_quietly(
            div().id(SharedString::from(id)).role(Role::ListBoxOption),
            said(row),
        )
        .aria_position_in_set(n)
        .aria_selected(self.startup.table.chosen() == Some(row.key()))
        .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
        .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
    }

    fn startup_row_view(
        &self,
        n: usize,
        row: &Listed,
        has_columns: bool,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let is_chosen = self.startup.table.chosen() == Some(row.key());
        let is_at = self.startup.table.at() == n;
        let own = match is_chosen {
            true => colors.of_chosen(),
            false => colors,
        };
        let (key, other) = (row.key().clone(), row.key().clone());
        let pressed = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            this.focus_on(LIST, window, cx);
            match e.click_count {
                2 => this.open_startup(&key, false, window, cx),
                _ => {
                    this.press_startup(&key, cx);
                }
            }
        });
        let menu = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            this.focus_on(LIST, window, cx);
            this.open_startup_menu(&other, e.position, window, cx);
            cx.stop_propagation();
        });
        let part = |field| self.startup_cell(n, row, field, own);
        let inside = match has_columns {
            true => div()
                .flex()
                .items_center()
                .children(COLUMNS.map(|field| wide(div(), field).child(part(field)))),
            false => {
                let below = [Field::State, Field::Scope, Field::Source]
                    .map(|field| div().flex_none().child(part(field)));
                let path = div().flex_1().min_w_0().child(part(Field::Path));
                let below = div()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .text_xs()
                    // Below the name, whose cell begins further in than the others.
                    .pl_1()
                    .children(below)
                    .child(path);
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(part(Field::Name))
                    .child(below)
            }
        };
        let inside = inside
            .relative()
            .size_full()
            .overflow_hidden()
            .border_1()
            .border_color(match is_at && is_focused {
                true => color(colors.focus),
                false => gpui::transparent_black(),
            })
            .when(is_chosen, |d| {
                // Not by the colour behind it alone.
                let bar = div().absolute().left_0().top_0().h_full().w(px(4.));
                d.bg(color(colors.chosen))
                    .text_color(color(colors.on_chosen))
                    .child(bar.bg(color(colors.focus)))
            })
            .when(!is_chosen, |d| d.hover(|d| d.bg(color(colors.hover))))
            .on_mouse_down(MouseButton::Left, pressed)
            .on_mouse_down(MouseButton::Right, menu);
        let node = (!is_at).then(|| {
            self.startup_node(id_of(row.key()), n, row, cx)
                .absolute()
                .inset_0()
        });
        div()
            .h(rems(if has_columns { LINE } else { LINES }))
            .w_full()
            .relative()
            .overflow_hidden()
            .children(node)
            .child(inside)
            .into_any_element()
    }

    fn startup_cell(
        &self,
        n: usize,
        row: &Listed,
        field: Field,
        colors: Palette,
    ) -> gpui::Stateful<Div> {
        let value = cell(&row.row, field);
        let is_name = field == Field::Name;
        let shown = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .children(self.in_line(&value, field.is_of_others(), colors));
        let tags = is_name.then(|| {
            let gone = row.is_gone.then_some(words::STARTUP_GONE);
            let all = gone.into_iter().chain(beside_name(&row.row));
            all.map(|word| tag(word.text(), colors)).collect::<Vec<_>>()
        });
        div()
            .id(format!("startup-cell-{n}-{}", field.key()))
            .w_full()
            .min_w_0()
            .px_1()
            .when(is_name, |d| d.pl_2())
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .child(shown)
            .children(tags.into_iter().flatten())
            .tooltip(self.tip_of(value, None))
    }

    fn below_startup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let table = &self.startup.table;
        let (reading, wrong) = self.startup_places();
        let mut lines: Vec<(String, SharedString)> = Vec::new();
        let mut note = |id: String, word: SharedString| lines.push((id, word));
        if table.count().1 > 0 {
            note("startup-count".into(), self.startup_count());
        }
        if let Some(row) = table.chosen_row() {
            let chosen = words::IS_CHOSEN.with(&[&name(row)]);
            note("startup-chosen".into(), chosen);
            if let Some(locked) = row.item.locked() {
                note("startup-locked".into(), why_locked(locked));
            }
        }
        if !reading.is_empty() {
            let all = reading.join(&words::LIST.text());
            let word = words::STARTUP_STILL_READING.with(&[&all]);
            note("startup-reading".into(), word);
        }
        for (n, wrong) in wrong.into_iter().enumerate() {
            note(format!("startup-wrong-{n}"), wrong);
        }
        note("startup-what".into(), words::STARTUP_WHAT.text());
        let lines = lines
            .into_iter()
            .map(|(id, word)| div().min_w_0().child(words_of(id, word)));
        let word = (!self.startup.word.is_empty()).then(|| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(colors.text))
                .child(words_of("startup-word", self.startup.word.clone()))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .text_xs()
            .line_height(relative(1.5))
            .text_color(color(colors.faint))
            // It is always there, so that the rows do not move when something is said.
            .child(div().min_h(rems(1.2)).children(word))
            .children(self.records_view(cx))
            .children(lines.collect::<Vec<_>>())
    }

    /// What is wrong with the records, and what the person can do about that (SM-REQ-736, SM-EDGE-714).
    fn records_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (word, begins) = match self.startup.records.as_ref()? {
            Told::Known { has_unknown: false } => return None,
            Told::Known { has_unknown: true } => (words::RECORDS_UNKNOWN.text(), false),
            Told::Busy => (words::RECORDS_BUSY.text(), false),
            Told::Broken(will_drop) => {
                let mut text = words::RECORDS_BROKEN.text().to_string();
                if let Some(name) = will_drop {
                    text.push_str(&words::WILL_DROP.with(&[name]));
                }
                (text.into(), true)
            }
        };
        let colors = self.colors();
        let begin = begins.then(|| {
            let button = self.button(
                "startup-begin",
                words::RECORDS_BEGIN.text(),
                Region::Page,
                cx,
                |this, _, cx| this.begin_records_anew(cx),
            );
            div().flex().child(button)
        });
        Some(
            div()
                .p_1()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.notice))
                .text_color(color(colors.text))
                .child(words_of("startup-records", word))
                .children(begin),
        )
    }

    fn startup_closer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.startup.closer?;
        let row = self.startup.table.chosen_row()?;
        let colors = self.colors();
        let title = div()
            .id("startup-closer")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(name(row))
            .child(
                self.in_full(&cell(row, Field::Name))
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD),
            );
        let by_us = row.by_us.map(|_| tag(words::BY_US.text(), colors));
        let locked = row.item.locked().map(why_locked);
        let locked = locked.or_else(|| {
            // What stands in the way for now, but not that another is being switched.
            (!self.startup.is_busy()).then(|| self.why_not_switched(row))?
        });
        let notes = notes(row).into_iter().map(Word::text).chain(locked);
        let notes = notes.enumerate().map(|(n, word)| {
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.notice))
                .child(words_of(format!("startup-note-{n}"), word))
        });
        let notes: Vec<_> = notes.collect();
        let buttons = [
            self.switch_button(format!("{OF_CLOSER}switch"), cx),
            self.startup_place_button(format!("{OF_CLOSER}place"), cx),
            self.startup_settings_button(format!("{OF_CLOSER}settings"), cx),
            self.button(
                format!("{OF_CLOSER}copy"),
                words::COPY_FIELD.text(),
                Region::Page,
                cx,
                |this, _, cx| this.copy_startup_field(cx),
            ),
            self.button(
                format!("{OF_CLOSER}close"),
                words::CLOSE.text(),
                Region::Page,
                cx,
                |this, window, cx| this.close_startup(window, cx),
            ),
        ];
        let fields = ALL.map(|field| OneField {
            key: field.key(),
            name: field.name(),
            what: field.is_claim().then_some(words::CLAIMED),
            value: cell(row, field),
            is_long: field == Field::Command,
        });
        Some(
            div()
                .id("startup-closer-all")
                .role(Role::Group)
                .aria_label(words::DETAILS.text())
                .flex_1()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(color(colors.line))
                .bg(color(colors.card))
                .child(title)
                .children(by_us.map(|by_us| div().flex().child(by_us)))
                .children(notes)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(buttons),
                )
                .children(self.fields_of(LISTED, fields.into(), window, cx))
                .into_any_element(),
        )
    }

    /// What can be done with the row that is chosen.
    pub(in super::super) fn startup_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        type Does = Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;
        let mut items: Vec<(SharedString, Option<SharedString>, Does)> = Vec::new();
        if let Some(row) = self.startup.table.chosen_row() {
            let (key, own) = (row.item.key.clone(), row.clone());
            items.push((
                words::DETAILS.text(),
                None,
                Box::new(move |this, window, cx| this.open_startup(&key, true, window, cx)),
            ));
            items.push((
                switch_word(Some(row)).text(),
                self.why_not_switched(row),
                Box::new(move |this, window, cx| this.switch_startup(&own, window, cx)),
            ));
            items.push((
                words::OPEN_PLACE.text(),
                self.why_no_startup_place(),
                Box::new(|this, _, cx| this.open_startup_place(cx)),
            ));
            items.push((
                words::STARTUP_SETTINGS.text(),
                None,
                Box::new(|this, _, cx| this.open_startup_settings(cx)),
            ));
            items.push((
                words::COPY_ROW.text(),
                None,
                Box::new(|this, _, cx| this.copy_startup_row(cx)),
            ));
            for field in COLUMNS {
                items.push((
                    words::COPY_CELL.with(&[&field.name().text()]),
                    None,
                    Box::new(move |this, _, cx| this.copy_startup_cell(field, cx)),
                ));
            }
        } else {
            // It has gone while the menu was open.
            items.push((words::CLOSE.text(), None, Box::new(|_, _, _| ())));
        }
        let items = items.into_iter().enumerate();
        let items = items.map(|(n, (label, why, does))| {
            let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.close_popup(window, cx);
                does(this, window, cx);
            };
            self.menu_item(format!("menu-{n}").into(), label, why, cx, does)
        });
        self.menu_of(None, items.collect(), window)
    }
}

/// What can be done to it. Of one whose state is not known, what would be done if it was on.
fn switch_word(row: Option<&Row>) -> Word {
    match row.map(|row| row.item.state) {
        Some(State::Off) => words::SWITCH_ON,
        _ => words::SWITCH_OFF,
    }
}

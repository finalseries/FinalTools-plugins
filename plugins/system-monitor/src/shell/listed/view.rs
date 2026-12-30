//! How such a page is drawn. In a window with little room each row has two lines, and nothing has to be moved aside.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, point, px, relative, rems, size, uniform_list, AnyElement, Bounds, Context, Div,
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Role, SharedString, Window,
};

use super::super::controls::Region;
use super::super::processes::closer::{FieldList, OneField, ROOM};
use super::super::processes::list::{tag, BAR, WIDE};
use super::super::services::names_of;
use super::super::steady;
use super::super::values::{named_quietly, spoken};
use super::super::view::{words_of, NARROW};
use super::super::{Down, End, Home, PageDown, PageUp, Shell, Up};
use super::{Beside, Column, Fate, Item, KeyOf, Pane};
use crate::listing::{Listable, Listed};
use crate::processes::table::Go;
use crate::theme::{color, Palette};
use crate::words;

/// How high a row is, in lengths of the text: of one line, and of two.
const LINE: f32 = 1.75;
const LINES: f32 = 3.1;

/// How the names of the controls of what is looked at closer begin.
pub fn of_closer<P: Pane>() -> String {
    format!("{}-closer-", P::KEY)
}

fn fields_of<P: Pane>() -> FieldList {
    FieldList {
        least: ROOM,
        name: P::FIELDS,
        title: words::DETAILS,
        count: |_| P::ALL.len(),
        at: |this| {
            let list = P::of(this);
            Some((list.field()?, &list.fields))
        },
        go: |this, to| {
            let list = P::of_mut(this);
            if let Some(closer) = &mut list.closer {
                closer.at = to;
                list.moved.set(true);
            }
        },
        enter: None,
    }
}

/// The same for the same row, wherever it is.
fn id_of<P: Pane>(key: &KeyOf<P>) -> String {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("{}-{:x}", P::KEY, hasher.finish())
}

fn fate<R>(of: &Listed<R>) -> Fate {
    match of.is_gone {
        true => Fate::Gone(0),
        false => Fate::Here,
    }
}

impl Beside {
    fn spoken(&self) -> String {
        match self {
            Beside::Own(word) => word.to_string(),
            Beside::Services(all) => names_of(all),
        }
    }
}

impl Shell {
    /// A band as it is above or below a list.
    pub(in super::super) fn band(&self, id: &'static str, word: SharedString) -> Div {
        let colors = self.colors();
        div()
            .px_2()
            .rounded_sm()
            .border_1()
            .border_color(color(colors.edge))
            .bg(color(colors.notice))
            .text_color(color(colors.text))
            .child(words_of(id, word))
    }

    pub(super) fn beside_view(&self, id: String, of: &Beside, colors: Palette) -> AnyElement {
        match of {
            Beside::Own(word) => tag(word.clone(), colors).into_any_element(),
            Beside::Services(all) => self.services_tag(id, all, colors),
        }
    }

    fn has_columns<P: Pane>(&self, window: &Window) -> bool {
        let whole = window.viewport_size().width / window.rem_size();
        let pages = if whole < NARROW { 0. } else { 12. };
        let is_beside = P::of(self).closer.is_some() && whole >= WIDE;
        let closer = if is_beside { 24.5 } else { 0. };
        whole - pages - closer - 1.5 >= P::ROOM
    }

    /// How high a row is, in lengths of the text.
    pub(in super::super) fn listed_row<P: Pane>(&self, window: &Window) -> f32 {
        match self.has_columns::<P>(window) {
            true => LINE,
            false => LINES,
        }
    }

    /// Where the row the keyboard is at is in the window, whether it can be seen or not.
    pub(super) fn listed_row_place<P: Pane>(&self, window: &Window) -> Bounds<Pixels> {
        let own = P::of(self);
        let list = own.list.0.borrow().base_handle.clone();
        let high = window.rem_size() * self.listed_row::<P>(window);
        let view = list.bounds();
        let top = view.top() + list.offset().y + high * own.table.at() as f32;
        let top = top.clamp(view.top(), (view.bottom() - high).max(view.top()));
        Bounds::new(point(view.left(), top), size(view.size.width, high))
    }

    pub(in super::super) fn listed_page<P: Pane>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.processes.colors.set(self.colors());
        let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
        let above = self.above_in::<P>(window, cx);
        let list = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.listed_view::<P>(window, cx))
            .child(self.below_in::<P>(cx));
        let closer = self.listed_closer::<P>(window, cx).map(|closer| {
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

    fn above_in<P: Pane>(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_view(P::SEARCH, &P::of(self).search, window, cx);
        let is_looking = P::of(self).table.is_looking() || self.has_text_in::<P>(cx);
        let clear = is_looking.then(|| {
            self.button(
                format!("{}-clear", P::KEY),
                P::WORDS.clear.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_in::<P>(cx),
            )
        });
        let row = || div().flex().flex_wrap().items_center().gap_1();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(row().child(search).children(clear))
            .child(row().children(P::above(self, cx)))
    }

    fn has_text_in<P: Pane>(&self, cx: &Context<Self>) -> bool {
        !P::of(self).search.read(cx).text().is_empty()
    }

    fn listed_view<P: Pane>(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let has_columns = self.has_columns::<P>(window);
        let titles = P::COLUMNS.iter().map(|field| {
            let title = self.listed_title::<P>(*field, cx);
            match has_columns {
                true => P::wide(div(), *field).child(title.w_full()),
                false => div().flex_none().child(title),
            }
        });
        let titles: Vec<_> = titles.collect();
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
        let body = match P::of(self).table.rows().is_empty() {
            true => self.no_rows_in::<P>(cx),
            false => self.listed_rows::<P>(window, cx),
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

    fn listed_title<P: Pane>(
        &self,
        field: P::Field,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let colors = self.colors();
        let (by, falling) = P::of(self).table.order();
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
            format!("{}-title-{}", P::KEY, field.key()).into(),
            Role::Button,
            label,
            Some(Region::Page),
            cx,
            move |this, _, cx| this.sort_in::<P>(field, cx),
        )
        .p_0()
        .child(inside)
    }

    fn no_rows_in<P: Pane>(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_none_found = P::of(self).table.count().1 > 0;
        let word = match is_none_found {
            true => P::WORDS.none_found,
            false => P::nothing(self),
        };
        let clear = is_none_found.then(|| {
            self.button(
                format!("{}-none-clear", P::KEY),
                P::WORDS.clear.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_in::<P>(cx),
            )
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(words_of(format!("{}-none", P::KEY), word.text()))
            .children(clear)
            .into_any_element()
    }

    fn listed_rows<P: Pane>(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (handle, mark) = self.controls.borrow_mut().part_in_page(P::LIST, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let is_focused = handle.is_focused(window);
        let own = P::of(self);
        let count = own.table.rows().len();
        let rows = cx.processor(|this: &mut Shell, range: Range<usize>, window, cx| {
            let rows = P::of(this).table.rows().clone();
            let range = range.start.min(rows.len())..range.end.min(rows.len());
            let handle = this.controls.borrow_mut().handle(P::LIST, cx);
            let is_focused = handle.is_focused(window);
            let has_columns = this.has_columns::<P>(window);
            range
                .map(|n| this.listed_row_view::<P>(n, &rows[n], has_columns, is_focused, cx))
                .collect::<Vec<_>>()
        });
        let list = uniform_list(SharedString::from(format!("{}-rows", P::KEY)), count, rows)
            .track_scroll(&own.list)
            .size_full();
        let at = self.row_at_in::<P>(is_focused, window, cx);
        let seat = {
            let id = own.table.row_at().map(|row| said_id::<P>(row.key()));
            own.said.seat(id.as_ref(), (own.table.at(), count))
        };
        let sight = {
            let view = own.list.0.borrow().base_handle.bounds().size;
            let count = view.height / (window.rem_size() * self.listed_row::<P>(window));
            (count as isize - 1).max(1)
        };
        let go = |go: Go| move |this: &mut Shell, cx: &mut Context<Shell>| this.go_in::<P>(go, cx);
        let (down, up) = (go(Go::By(1)), go(Go::By(-1)));
        let (first, last) = (go(Go::First), go(Go::Last));
        let (page_down, page_up) = (go(Go::By(sight)), go(Go::By(-sight)));
        div()
            .id(P::LIST)
            .role(Role::ListBox)
            .aria_label(P::WORDS.title.text())
            .aria_size_of_set(seat.1)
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
            .on_key_down(cx.listener(Self::key_in::<P>))
            .on_mouse_move(cx.listener(|this, _, _, _| P::of_mut(this).keep_still()))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| P::of_mut(this).keep_still()))
            .children(at)
            .child(mark)
            .child(
                div()
                    .id(SharedString::from(format!("{}-others", P::KEY)))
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

    /// The one the keyboard is at is there for a screen reader also when it is out of sight.
    fn row_at_in<P: Pane>(
        &self,
        is_focused: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let own = P::of(self);
        let row = own.table.row_at()?;
        let place = self.listed_row_place::<P>(window);
        let view = own.list.0.borrow().base_handle.bounds();
        let told = steady::Row {
            id: said_id::<P>(row.key()),
            name: self.said_in::<P>(row),
            place: (place.top() - view.top(), place.size.height),
            seat: (own.table.at(), own.table.rows().len()),
        };
        let told = own.said.told(told, is_focused, window, cx);
        Some(
            self.listed_node::<P>(told.id, told.seat.0, told.name, row, cx)
                .aria_active_descendant()
                .absolute()
                .left_0()
                .top(told.place.0)
                .w_full()
                .h(told.place.1),
        )
    }

    fn key_in<P: Pane>(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = e.keystroke.modifiers;
        if held.alt || held.platform || held.control || e.is_held {
            return;
        }
        match (held.shift, e.keystroke.key.as_str()) {
            (false, "enter") => {
                let key = P::of(self).table.key_seen(std::time::Instant::now());
                if let Some(key) = key {
                    self.open_listed::<P>(&key, true, window, cx);
                }
            }
            (false, "menu") | (true, "f10") => self.open_menu_in_by_keyboard::<P>(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What is said of a row, all of it as it is now.
    fn said_in<P: Pane>(&self, of: &Listed<P::Row>) -> String {
        let mut all = Vec::new();
        for (n, field) in P::COLUMNS.iter().enumerate() {
            let value = spoken(&P::cell(self, &of.row, *field, fate(of)));
            all.push(match n {
                0 => value,
                _ => format!("{} {value}", field.name().text()),
            });
            if n == 0 && of.is_gone {
                all.push(P::WORDS.gone.text().to_string());
            }
            let beside = P::beside(self, &of.row, *field);
            all.extend(beside.iter().map(Beside::spoken));
        }
        all.join(&words::AND.text())
    }

    /// What a screen reader has of a row, and does with it.
    fn listed_node<P: Pane>(
        &self,
        id: SharedString,
        n: usize,
        name: String,
        row: &Listed<P::Row>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let key = row.key().clone();
        let come_to = Rc::new(cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.focus_on(P::LIST, window, cx);
                this.press_listed::<P>(&key, cx);
            }
        }));
        let press = come_to.clone();
        named_quietly(div().id(id).role(Role::ListBoxOption), name)
            .aria_position_in_set(n)
            .aria_selected(P::of(self).table.chosen() == Some(row.key()))
            .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
            .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
    }

    fn listed_row_view<P: Pane>(
        &self,
        n: usize,
        row: &Listed<P::Row>,
        has_columns: bool,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let is_chosen = P::of(self).table.chosen() == Some(row.key());
        let is_at = P::of(self).table.at() == n;
        let own = match is_chosen {
            true => colors.of_chosen(),
            false => colors,
        };
        let (key, other) = (row.key().clone(), row.key().clone());
        let pressed = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            this.focus_on(P::LIST, window, cx);
            match e.click_count {
                2 => this.open_listed::<P>(&key, false, window, cx),
                _ => {
                    this.press_listed::<P>(&key, cx);
                }
            }
        });
        let menu = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            this.focus_on(P::LIST, window, cx);
            this.open_menu_in::<P>(&other, e.position, window, cx);
            cx.stop_propagation();
        });
        let part = |field| self.listed_cell::<P>(n, row, field, own);
        let line = |fields: &'static [P::Field]| {
            let last = fields.len() - 1;
            let parts = fields.iter().enumerate().map(move |(n, field)| {
                let of = div().min_w_0();
                let of = if n == last {
                    of.flex_1()
                } else {
                    of.flex_none()
                };
                (of, *field)
            });
            let parts: Vec<_> = parts.map(|(of, field)| of.child(part(field))).collect();
            div()
                .flex()
                .items_center()
                .overflow_hidden()
                .children(parts)
        };
        let inside = match has_columns {
            true => {
                let cells = P::COLUMNS
                    .iter()
                    .map(|field| P::wide(div(), *field).child(part(*field)));
                div()
                    .flex()
                    .items_center()
                    .children(cells.collect::<Vec<_>>())
            }
            // The cell of what is above begins further in than the others.
            false => div()
                .flex()
                .flex_col()
                .justify_center()
                .child(line(P::LINES[0]))
                .child(line(P::LINES[1]).text_xs().pl_1()),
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
            let id = id_of::<P>(row.key()).into();
            self.listed_node::<P>(id, n, self.said_in::<P>(row), row, cx)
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

    fn listed_cell<P: Pane>(
        &self,
        n: usize,
        row: &Listed<P::Row>,
        field: P::Field,
        colors: Palette,
    ) -> gpui::Stateful<Div> {
        let value = P::cell(self, &row.row, field, fate(row));
        let is_first = field == P::COLUMNS[0];
        // Beside it may be something with a tip of its own.
        let shown = div()
            .id(format!("{}-value-{n}-{}", P::KEY, field.key()))
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .children(self.in_line(&value, field.is_of_others(), colors))
            .tooltip(self.tip_of(value, None));
        let gone = (is_first && row.is_gone).then(|| Beside::Own(P::WORDS.gone.text()));
        let tags = gone.into_iter().chain(P::beside(self, &row.row, field));
        let beside = |(at, of): (usize, Beside)| {
            let id = format!("{}-beside-{n}-{}-{at}", P::KEY, field.key());
            self.beside_view(id, &of, colors)
        };
        let tags: Vec<_> = tags.enumerate().map(beside).collect();
        div()
            .id(format!("{}-cell-{n}-{}", P::KEY, field.key()))
            .w_full()
            .min_w_0()
            .px_1()
            .when(is_first, |d| d.pl_2())
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .child(shown)
            .children(tags)
    }

    fn below_in<P: Pane>(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let own = P::of(self);
        let mut lines: Vec<AnyElement> = Vec::new();
        let mut note = |id: String, word: SharedString| {
            lines.push(div().min_w_0().child(words_of(id, word)).into_any_element());
        };
        if own.table.count().1 > 0 {
            note(format!("{}-count", P::KEY), self.count_in::<P>());
        }
        if let Some(row) = own.table.chosen_row() {
            let chosen = words::IS_CHOSEN.with(&[&P::name(row)]);
            note(format!("{}-chosen", P::KEY), chosen);
        }
        let word = (!own.word.is_empty()).then(|| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(colors.text))
                .child(words_of(format!("{}-word", P::KEY), own.word.clone()))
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
            .children(lines)
            .children(P::below(self, cx))
    }

    fn listed_closer<P: Pane>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let closer = P::of(self).closer.as_ref()?;
        let (row, fate) = (&closer.row, closer.fate);
        let colors = self.colors();
        let title = div()
            .id(SharedString::from(format!("{}-closer", P::KEY)))
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(P::name(row))
            .child(
                self.in_full(&P::cell(self, row, P::ALL[0], Fate::Here))
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD),
            );
        let tags: Vec<_> = P::tags(self, row)
            .into_iter()
            .map(|word| tag(word, colors))
            .collect();
        let gone = match fate {
            Fate::Gone(at) => {
                let at = super::super::processes::time_of(at);
                Some(words::GONE_SINCE.with(&[P::WORDS.gone.text().as_str(), &at]))
            }
            _ => None,
        };
        let gone = gone.map(|gone| {
            div()
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.danger))
                .text_color(color(colors.danger))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of(format!("{}-gone", P::KEY), gone))
        });
        let notes = P::notes(self, row, fate).into_iter().enumerate();
        let notes = notes.map(|(n, word)| {
            div()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.notice))
                .child(words_of(format!("{}-note-{n}", P::KEY), word))
        });
        let notes: Vec<_> = notes.collect();
        let prefix = of_closer::<P>();
        let mut buttons = P::buttons(self, &prefix, cx);
        let copy = self.button(
            format!("{prefix}copy"),
            words::COPY_FIELD.text(),
            Region::Page,
            cx,
            |this, _, cx| this.copy_field_in::<P>(cx),
        );
        let close = self.button(
            format!("{prefix}close"),
            words::CLOSE.text(),
            Region::Page,
            cx,
            |this, window, cx| this.close_listed::<P>(window, cx),
        );
        buttons.extend([copy.into_any_element(), close.into_any_element()]);
        let fields = P::ALL.iter().map(|field| OneField {
            key: field.key().into(),
            name: field.name().text(),
            what: field.what(),
            value: P::cell(self, row, *field, fate),
            is_long: field.is_long(),
        });
        let fields = self.fields_of(fields_of::<P>(), fields.collect(), window, cx);
        Some(
            div()
                .id(SharedString::from(format!("{}-closer-all", P::KEY)))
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
                .when(!tags.is_empty(), |d| {
                    d.child(div().flex().flex_wrap().gap_1().children(tags))
                })
                .children(gone)
                .children(notes)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(buttons),
                )
                .children(fields)
                .into_any_element(),
        )
    }

    /// What can be done with the row that is chosen.
    pub(in super::super) fn menu_in<P: Pane>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut items: Vec<Item> = Vec::new();
        if let Some(row) = P::of(self).table.chosen_row() {
            let key = row.key().clone();
            items.push((
                words::DETAILS.text(),
                None,
                Box::new(move |this, window, cx| this.open_listed::<P>(&key, true, window, cx)),
            ));
            items.extend(P::menu(self, row));
            items.push((
                words::COPY_ROW.text(),
                None,
                Box::new(|this, _, cx| this.copy_row_in::<P>(cx)),
            ));
            for field in P::COLUMNS {
                items.push((
                    words::COPY_CELL.with(&[&field.name().text()]),
                    None,
                    Box::new(move |this, _, cx| {
                        if let Some(row) = P::of(this).table.chosen_row().cloned() {
                            P::copy_cell(this, &row, *field, Fate::Here, cx);
                        }
                    }),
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

/// Of the row the keyboard is at.
fn said_id<P: Pane>(key: &KeyOf<P>) -> SharedString {
    format!("at-{}", id_of::<P>(key)).into()
}

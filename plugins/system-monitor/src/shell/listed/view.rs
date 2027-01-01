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
use super::super::icons;
use super::super::processes::closer::{FieldList, OneField, ROOM};
use super::super::processes::list::{BAR, WIDE};
use super::super::services::names_of;
use super::super::steady;
use super::super::values::pill;
use super::super::values::{named_quietly, spoken};
use super::super::view::{words_of, PAGE};
use super::super::{Down, End, Home, PageDown, PageUp, Shell, Up};
use super::{fate, Beside, Column, Fate, Item, KeyOf, Pane};
use crate::listing::{Listable, Listed};
use crate::metrics::outside::Outside;
use crate::processes::field::Part;
use crate::processes::table::Go;
use crate::processes::Entry;
use crate::theme::{color, display, Palette};
use crate::words;

/// How high a row is where it has two lines, in lengths of the text.
const LINES: f32 = 3.1;
/// How far what is in the list stays from its edges, and the room at both sides of a value.
const INSET: f32 = 0.375;
const PAD: f32 = 0.6;
/// How wide what is looked at closer is where it is beside the list, and how far from it.
const CLOSER: f32 = 19.;
const GAP: f32 = 0.75;
/// Below this height of the window, in lengths of the text, less is said above the list.
const LOW: f32 = 34.;

/// How a row is drawn beside those round it.
/// What is said of those that belong together, if anything.
type Joined = Option<SharedString>;

#[derive(Clone)]
struct How {
    has_columns: bool,
    /// None of one that belongs to the one above it.
    joined: Option<Joined>,
    /// The one below it does not belong to it.
    is_last: bool,
}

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

impl Beside {
    fn spoken(&self) -> String {
        match self {
            Beside::Own(word) => word.to_string(),
            Beside::Services(all) => names_of(all),
        }
    }
}

impl Shell {
    /// What is said of all that is shown, among what is above a list.
    pub(in super::super) fn band(&self, id: &'static str, word: SharedString) -> Div {
        let colors = self.colors();
        div()
            .px(rems(0.6))
            .py(rems(0.15))
            .rounded_full()
            .when(colors.contrast, |d| {
                d.border_1().border_color(color(colors.edge))
            })
            .bg(color(colors.notice))
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .child(words_of(id, word))
    }

    pub(super) fn beside_view(&self, id: String, of: &Beside, colors: Palette) -> AnyElement {
        match of {
            Beside::Own(word) => pill(word.clone(), colors).into_any_element(),
            Beside::Services(all) => self.services_tag(id, all, colors),
        }
    }

    fn has_columns<P: Pane>(&self, window: &Window) -> bool {
        let whole = window.viewport_size().width / window.rem_size();
        let is_beside = P::of(self).closer.is_some() && whole >= WIDE;
        let closer = if is_beside { CLOSER + GAP } else { 0. };
        whole - 2. * (PAGE + INSET) - closer - 1. >= P::ROOM
    }

    /// How high a row is, in lengths of the text.
    pub(in super::super) fn listed_row<P: Pane>(&self, window: &Window) -> f32 {
        match self.has_columns::<P>(window) {
            true => P::ROW,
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
        let rem = window.rem_size();
        let is_wide = window.viewport_size().width / rem >= WIDE;
        let is_low = window.viewport_size().height / rem < LOW;
        let above = self.above_in::<P>(window, cx);
        let head = self.headline_in::<P>(is_low, cx);
        let list = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(rems(0.4))
            .child(self.listed_view::<P>(window, cx))
            .child(self.below_in::<P>(cx));
        let closer = self.listed_closer::<P>(window, cx).map(|closer| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .map(|d| match is_wide {
                    true => d.w(rems(CLOSER)),
                    false => d.flex_grow(1.),
                })
                .child(closer)
        });
        let both = div()
            .flex_grow(1.)
            .flex_shrink_0()
            .flex()
            .when(!is_wide, |d| d.flex_col())
            .gap(rems(GAP))
            .child(list)
            .children(closer);
        let page = div().flex_1().min_h_0().flex().flex_col().gap(rems(GAP));
        self.dragged(page.child(above).child(head).child(both), cx)
            .into_any_element()
    }

    /// By what it is shown at the left, and what is done with it at the right.
    fn above_in<P: Pane>(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_view(P::SEARCH, &P::of(self).search, window, cx);
        let is_looking = P::of(self).table.is_looking() || self.has_text_in::<P>(cx);
        let clear = is_looking.then(|| {
            self.tool(
                format!("{}-clear", P::KEY),
                P::WORDS.clear.text(),
                icons::close,
                false,
                cx,
                |this, _, cx| this.clear_in::<P>(cx),
            )
        });
        let is_open = P::of(self).closer.is_some();
        let look = match is_open {
            true => words::LOOK_NOT,
            false => words::LOOK,
        };
        let look = self.tool(
            format!("{}-look", P::KEY),
            look.text(),
            icons::info,
            is_open,
            cx,
            |this, window, cx| this.look_or_not_in::<P>(window, cx),
        );
        let row = || div().flex().flex_wrap().items_center().gap(rems(0.35));
        row()
            .flex_none()
            .justify_between()
            .child(row().children(P::above(self, cx)))
            .child(
                row()
                    .flex_1()
                    .justify_end()
                    .child(search)
                    .children(clear)
                    .child(look)
                    .children(P::tools(self, cx)),
            )
    }

    /// What all of it comes to, and how much there is.
    fn headline_in<P: Pane>(&self, is_low: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let own = P::of(self);
        let word = P::headline(self);
        let count = (own.table.count().1 > 0)
            .then(|| words_of(format!("{}-count", P::KEY), self.count_in::<P>()));
        div()
            .flex_none()
            .px(rems(INSET))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(rems(0.5))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("{}-headline", P::KEY)))
                            .role(Role::Heading)
                            .aria_level(1)
                            .aria_label(word.clone())
                            .font(display())
                            .font_weight(FontWeight::BOLD)
                            .text_size(rems(if is_low { 1.05 } else { 1.45 }))
                            .line_height(relative(1.3))
                            .child(word),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x(rems(0.9))
                            .text_color(color(colors.faint))
                            .children(count)
                            .when(!is_low, |d| {
                                let id = format!("{}-remark", P::KEY);
                                d.child(words_of(id, P::remark(self)))
                            }),
                    ),
            )
            .children(P::beside_headline(self, cx))
    }

    fn has_text_in<P: Pane>(&self, cx: &Context<Self>) -> bool {
        !P::of(self).search.read(cx).text().is_empty()
    }

    fn listed_view<P: Pane>(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let has_columns = self.has_columns::<P>(window);
        let title = |field: P::Field, cx: &mut Context<Self>| self.listed_title::<P>(field, cx);
        let titles: Vec<_> = match has_columns {
            true => {
                let titles = P::shown(self).iter().map(|field| {
                    let under = P::UNDER.filter(|_| *field == P::shown(self)[0]);
                    let under = under.map(|under| title(under, cx).flex_none());
                    let of = div().flex().child(title(*field, cx).max_w_full());
                    P::wide(of.children(under), *field)
                });
                titles.collect()
            }
            false => {
                let all = P::COLUMNS.iter();
                all.map(|field| div().flex_none().child(title(*field, cx)))
                    .collect()
            }
        };
        let end = Some(P::end_room(self)).filter(|room| has_columns && *room > 0.);
        let end = end.map(|room| div().flex_none().w(rems(room)));
        let titles = div()
            .flex_none()
            .w_full()
            .min_h(rems(2.1))
            .pl(rems(INSET))
            .pr(rems(INSET))
            .flex()
            .items_center()
            .text_xs()
            .when(!has_columns, |d| d.flex_wrap())
            .when(has_columns, |d| d.pr(BAR + window.rem_size() * INSET))
            .border_b_1()
            .border_color(color(colors.line))
            .children(titles)
            .children(end);
        let body = match P::of(self).table.rows().is_empty() {
            true => self.no_rows_in::<P>(cx),
            false => self.listed_rows::<P>(window, cx),
        };
        self.ground()
            .flex_1()
            .min_h(rems(14.))
            .flex()
            .flex_col()
            .overflow_hidden()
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
            .px(rems(PAD))
            .py(rems(0.2))
            .flex()
            .items_center()
            .gap(rems(0.15))
            .rounded(rems(0.4))
            .hover(|d| d.bg(color(colors.hover)))
            .text_color(color(match by == field {
                true => colors.text,
                false => colors.faint,
            }))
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
        .rounded(rems(0.4))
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
            this.processes.faces.make_room(cx);
            let first = range.start;
            let made = range.map(|n| {
                let belongs = |n: usize| {
                    let (above, of) = (rows.get(n.wrapping_sub(1)), rows.get(n));
                    has_columns
                        && above.zip(of).is_some_and(|(above, of)| {
                            !above.is_gone && !of.is_gone && P::is_joined(&above.row, &of.row)
                        })
                };
                // The first in sight has it also when it belongs to one that is not.
                let is_first = n == first || !belongs(n);
                let joined = is_first.then(|| {
                    let from = (0..=n).rev().find(|n| !belongs(*n)).unwrap_or(n);
                    let to = (n + 1..).find(|n| !belongs(*n)).unwrap_or(n + 1);
                    let all: Vec<&P::Row> = rows[from..to].iter().map(|of| &of.row).collect();
                    P::joined(&all)
                });
                let how = How {
                    has_columns,
                    joined,
                    is_last: !belongs(n + 1),
                };
                this.listed_row_view::<P>(n, &rows[n], how, is_focused, cx)
            });
            made.collect::<Vec<_>>()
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
        let all_said = P::COLUMNS.iter().filter(|f| P::is_said(&of.row, **f));
        for (n, field) in all_said.enumerate() {
            let value = spoken(&P::cell(self, &of.row, *field, fate(of)));
            all.push(match n {
                0 => value,
                _ => format!("{} {value}", field.name().text()),
            });
            if n == 0 && of.is_gone {
                all.push(P::WORDS.gone.text().to_string());
            }
            let beside = P::beside(self, &of.row, *field, fate(of));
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
        how: How,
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
        let part = |field| self.listed_cell::<P>(n, row, field, &how, own);
        let end = P::end(self, &row.row, own, cx);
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
        let inside = match how.has_columns {
            true => {
                let cells = P::shown(self).iter().map(|field| {
                    let of = part(*field);
                    let under = P::UNDER.filter(|_| *field == P::shown(self)[0]);
                    let under = under.map(|under| {
                        let faint = color(own.faint);
                        div().text_xs().text_color(faint).child(part(under))
                    });
                    match under {
                        None => P::wide(div(), *field).child(of),
                        Some(under) => {
                            let mark = P::mark(self, &row.row, *field, fate(row), own);
                            let mark = mark.map(|mark| div().flex_none().pl(rems(PAD)).child(mark));
                            let both = div().flex_1().min_w_0().child(of).child(under);
                            let of = div().flex().items_center().children(mark);
                            P::wide(of, *field).child(both)
                        }
                    }
                });
                let cells: Vec<_> = cells.collect();
                div().flex().items_center().children(cells)
            }
            false => {
                let mark = P::mark(self, &row.row, P::shown(self)[0], fate(row), own);
                let of = P::lines(self);
                let lines = div()
                    .flex_1()
                    .min_w_0()
                    .child(line(of[0]))
                    .child(line(of[1]).text_xs().text_color(color(own.faint)));
                div()
                    .flex()
                    .items_center()
                    .pl(rems(PAD))
                    .children(mark)
                    .child(lines)
            }
        };
        let ring = (is_at && is_focused).then(|| {
            let ring = if is_chosen {
                colors.on_chosen
            } else {
                colors.focus
            };
            div()
                .absolute()
                .inset(px(if is_chosen { 2. } else { 0. }))
                .rounded(rems(0.45))
                .border_2()
                .border_color(color(ring))
        });
        let end = end.map(|end| {
            let of = div().flex_none().w(rems(P::end_room(self)));
            of.flex().justify_center().child(end)
        });
        let inside = inside
            .relative()
            .h_full()
            .mx(rems(INSET))
            .rounded(rems(0.55))
            .overflow_hidden()
            .children(end)
            .children(ring)
            .map(|d| match is_chosen {
                true => d
                    .bg(color(colors.chosen))
                    .text_color(color(colors.on_chosen)),
                false => d.hover(|d| d.bg(color(colors.hover))),
            })
            .on_mouse_down(MouseButton::Left, pressed)
            .on_mouse_down(MouseButton::Right, menu);
        let node = (!is_at).then(|| {
            let id = id_of::<P>(row.key()).into();
            self.listed_node::<P>(id, n, self.said_in::<P>(row), row, cx)
                .absolute()
                .inset_0()
        });
        // Between those that do not belong together.
        let line = (how.is_last && !is_chosen).then(|| {
            div()
                .absolute()
                .bottom_0()
                .left(rems(INSET + PAD))
                .right(rems(INSET + PAD))
                .h(px(1.))
                .bg(color(colors.line))
        });
        div()
            .h(rems(if how.has_columns { P::ROW } else { LINES }))
            .w_full()
            .relative()
            .overflow_hidden()
            .children(node)
            .children(line)
            .child(inside)
            .into_any_element()
    }

    fn listed_cell<P: Pane>(
        &self,
        n: usize,
        row: &Listed<P::Row>,
        field: P::Field,
        how: &How,
        colors: Palette,
    ) -> gpui::Stateful<Div> {
        let is_first = field == P::shown(self)[0];
        let is_beside_mark = is_first && (P::UNDER.is_some() || !how.has_columns);
        let cell = div()
            .id(format!("{}-cell-{n}-{}", P::KEY, field.key()))
            .w_full()
            .min_w_0()
            .px(rems(PAD))
            .flex()
            .items_center()
            .gap(rems(0.5))
            .overflow_hidden();
        let count = match (is_first && how.has_columns, &how.joined) {
            // It is written of the one above.
            (true, None) => return cell,
            (true, Some(joined)) => joined.clone(),
            _ => None,
        };
        let value = match how.has_columns {
            true => P::short(self, &row.row, field, fate(row)),
            false => P::in_lines(self, &row.row, field, fate(row)),
        };
        let whole = P::cell(self, &row.row, field, fate(row));
        let is_title = field == P::SHOWN[0];
        let title = is_title.then(|| P::program(self, &row.row)).flatten();
        let (value, whole, file, what) = match title.map(Entry::title) {
            Some((said, Some(file))) => {
                let of = |of: &Outside| vec![Part::Outside(of.clone())];
                let mut whole = of(said);
                whole.push(Part::Own(words::SPACED.with(&[""])));
                whole.extend(of(file));
                (of(said), whole, Some(of(file)), Some(words::TITLE_WHAT))
            }
            _ => (value, whole, None, None),
        };
        let mark = (!is_beside_mark)
            .then(|| P::mark(self, &row.row, field, fate(row), colors))
            .flatten();
        let file = file.map(|file| {
            div()
                .min_w_0()
                .flex_shrink(3.)
                .flex()
                .overflow_hidden()
                .text_xs()
                .text_color(color(colors.faint))
                .children(self.in_line(&file, true, colors))
        });
        // Beside it may be something with a tip of its own.
        let shown = div()
            .id(format!("{}-value-{n}-{}", P::KEY, field.key()))
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems(0.4))
            .overflow_hidden()
            .when(is_first, |d| d.font_weight(FontWeight::MEDIUM))
            .when(P::is_faint(&row.row, field), |d| {
                d.text_color(color(colors.faint))
            })
            .children(self.in_line(&value, field.is_of_others(), colors))
            .children(file)
            .tooltip(self.tip_of(whole, what));
        let gone = (is_first && row.is_gone).then(|| Beside::Own(P::WORDS.gone.text()));
        let tags = gone
            .into_iter()
            .chain(P::beside(self, &row.row, field, fate(row)));
        let beside = |(at, of): (usize, Beside)| {
            let id = format!("{}-beside-{n}-{}-{at}", P::KEY, field.key());
            self.beside_view(id, &of, colors)
        };
        let tags: Vec<_> = tags.enumerate().map(beside).collect();
        let count = count.map(|count| {
            let faint = color(colors.faint);
            div().flex_none().text_xs().text_color(faint).child(count)
        });
        cell.children(mark)
            .child(shown)
            .children(tags)
            .children(count)
    }

    fn below_in<P: Pane>(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let own = P::of(self);
        let mut lines: Vec<AnyElement> = Vec::new();
        let mut note = |id: String, word: SharedString| {
            lines.push(div().min_w_0().child(words_of(id, word)).into_any_element());
        };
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
            .px(rems(INSET))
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
        let own = P::cell(self, row, P::HEAD, Fate::Here);
        let (name, file) = match P::program(self, row).map(Entry::title) {
            Some((said, Some(_))) => (vec![Part::Outside(said.clone())], Some(own)),
            _ => (own, None),
        };
        let title = div()
            .id(SharedString::from(format!("{}-closer", P::KEY)))
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(P::name(row))
            .flex_1()
            .min_w_0()
            .child(
                self.in_full(&name)
                    .font(display())
                    .text_base()
                    .line_height(relative(1.3))
                    .font_weight(FontWeight::BOLD),
            )
            .children(file.map(|file| {
                let faint = color(colors.faint);
                self.in_full(&file).text_xs().text_color(faint)
            }));
        let prefix = of_closer::<P>();
        let close = self.tool(
            format!("{prefix}close"),
            words::CLOSE.text(),
            icons::close,
            false,
            cx,
            |this, window, cx| this.close_listed::<P>(window, cx),
        );
        let head = div()
            .flex_none()
            .flex()
            .items_start()
            .gap(rems(0.7))
            .children(P::picture(self, row, colors))
            .child(title)
            .child(close);
        let tags: Vec<_> = P::tags(self, row)
            .into_iter()
            .map(|word| pill(word, colors))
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
                .text_color(color(colors.danger))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of(format!("{}-gone", P::KEY), gone))
        });
        let notes = P::notes(self, row, fate).into_iter().enumerate();
        let notes = notes.map(|(n, word)| {
            div()
                .px(rems(0.6))
                .py(rems(0.35))
                .rounded(rems(0.6))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
                .bg(color(colors.notice))
                .text_xs()
                .child(words_of(format!("{}-note-{n}", P::KEY), word))
        });
        let notes: Vec<_> = notes.collect();
        let mut buttons = P::buttons(self, &prefix, cx);
        let copy = self.tool(
            format!("{prefix}copy"),
            words::COPY_FIELD.text(),
            icons::copy,
            false,
            cx,
            |this, _, cx| this.copy_field_in::<P>(cx),
        );
        buttons.push(copy.into_any_element());
        let fields = P::ALL.iter().map(|field| OneField {
            key: field.key().into(),
            name: field.name().text(),
            what: field.what(),
            value: P::cell(self, row, *field, fate),
            is_long: field.is_long(),
        });
        let fields = self.fields_of(fields_of::<P>(), fields.collect(), window, cx);
        Some(
            self.ground()
                .id(SharedString::from(format!("{}-closer-all", P::KEY)))
                .role(Role::Group)
                .aria_label(words::DETAILS.text())
                .flex_1()
                .p(rems(0.875))
                .flex()
                .flex_col()
                .gap(rems(0.625))
                .child(head)
                .when(!tags.is_empty(), |d| {
                    d.child(div().flex().flex_wrap().gap_1().children(tags))
                })
                .children(gone)
                .children(notes)
                .children(fields)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(rems(0.25))
                        .children(buttons),
                )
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

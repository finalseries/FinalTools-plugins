//! The list: what is above it, its titles, its rows, and what is said below it. The name stays where it is, and the other
//! columns can be moved aside below it (SM-EDGE-412).

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, point, px, relative, rems, size, uniform_list, AnyElement, Bounds, ClickEvent, Context,
    Div, DragMoveEvent, Empty, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Role,
    ScrollEvent, SharedString, Window,
};

use super::super::controls::{Kind, Region};
use super::super::values::{named_quietly, spoken};
use super::super::view::words_of;
use super::super::{Down, End, Home, Page, PageDown, PageUp, Shell, Up};
use super::{name_of, Pause, RowSaid, LIST, SEARCH};
use crate::processes::field::{missing, Cell, Field, Part, State};
use crate::processes::search::Hit;
use crate::processes::table::{Go, Key, Of, Row, Seen, View};
use crate::source::Shown;
use crate::theme::{color, Palette};
use crate::words;

/// How high a row is, in lengths of the text.
const ROW: f32 = 1.75;
/// From this width on, in lengths of the text, what is looked at closer is beside the list and not below it.
const WIDE: f32 = 62.;
/// How wide the bars are by which the list can be moved with the pointer.
const BAR: Pixels = px(11.);
/// How far a row is moved for each that it is under, and for how many of them (SM-EDGE-405).
const STEP: f32 = 0.9;
const STEPS: usize = 12;

/// What is dragged: the edge of a column, or what shows how far the list is moved.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dragged {
    Edge(Field),
    Down,
    Aside,
}

/// Where the columns are.
struct Across {
    name: Pixels,
    /// All others, each with how far it is from the first of them.
    others: Vec<(Field, Pixels, Pixels)>,
    /// How wide they are together, and how much of that can be seen.
    whole: Pixels,
    seen: Pixels,
    aside: Pixels,
}

/// All of a cell, for the pointer.
struct Tip {
    view: Box<dyn Fn() -> AnyElement>,
    colors: Palette,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl_2().pt_3().child(
            div()
                .max_w(rems(36.))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(color(self.colors.edge))
                .bg(color(self.colors.card))
                .text_color(color(self.colors.text))
                .font_family("Microsoft YaHei UI")
                .text_sm()
                .child((self.view)()),
        )
    }
}

/// What is said beside the name of a row. It is there to be seen and heard, and takes no part in the order, the groups, the
/// search or what is copied: those only know [`Field`]s. (08 names the services of a process here.)
fn beside_name(row: &Row) -> Vec<SharedString> {
    let mut all = Vec::new();
    if row.has_ended {
        all.push(words::ENDED.text());
    }
    match row.seen {
        Seen::Always | Seen::Found(Hit::Own) => {}
        Seen::Found(Hit::Command) => all.push(words::FOUND_BY_COMMAND.text()),
        Seen::Above => all.push(words::FOUND_BELOW.text()),
        Seen::Members(n) => all.push(words::FOUND_MEMBERS.with(&[&n.to_string()])),
    }
    all
}

impl Shell {
    fn across(&self, window: &Window) -> Across {
        let rem = window.rem_size();
        let processes = &self.processes;
        let room = processes.list.0.borrow().base_handle.bounds().size.width;
        // It is not known before the first frame.
        let room = match room > px(0.) {
            true => room,
            false => window.viewport_size().width - BAR,
        };
        let width = |field| rem * processes.width(field);
        let mut whole = px(0.);
        let mut others = Vec::new();
        for field in self.settings.columns().into_iter().skip(1) {
            others.push((field, whole, width(field)));
            whole += width(field);
        }
        let name = width(Field::Name).min(room * 0.6);
        let seen = (room - name).max(px(0.));
        Across {
            name,
            others,
            whole,
            seen,
            aside: processes.aside.clamp(px(0.), (whole - seen).max(px(0.))),
        }
    }

    fn move_aside(&mut self, to: Pixels, window: &Window, cx: &mut Context<Self>) {
        let across = self.across(window);
        self.processes.aside = to.clamp(px(0.), (across.whole - across.seen).max(px(0.)));
        cx.notify();
    }

    /// Brings the title the keyboard has come to into sight.
    pub(in super::super) fn show_title(
        &mut self,
        name: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let across = self.across(window);
        let mut others = across.others.iter();
        let of = others.find(|(field, _, _)| name.strip_prefix(TITLE) == Some(field.key()));
        if let Some((field, from, wide)) = of {
            let to = match *wide > across.seen && !field_is_right(*field) {
                // Not all of it has room, and its name is at its beginning.
                true => *from,
                false => across.aside.min(*from).max(*from + *wide - across.seen),
            };
            if to != across.aside {
                self.move_aside(to, window, cx);
            }
        }
    }

    /// Where a row is in the window, whether it can be seen or not.
    pub(super) fn row_place(&self, n: usize, window: &Window) -> Bounds<Pixels> {
        let list = self.processes.list.0.borrow().base_handle.clone();
        let (view, high) = (list.bounds(), window.rem_size() * ROW);
        let top = view.top() + list.offset().y + high * n as f32;
        let top = top.clamp(view.top(), (view.bottom() - high).max(view.top()));
        Bounds::new(point(view.left(), top), size(view.size.width, high))
    }

    pub(in super::super) fn processes_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let processes = &self.processes;
        processes.colors.set(self.colors());
        let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
        let closer = self.closer_view(window, cx);
        let list = div()
            .flex_1()
            .min_w_0()
            .min_h(rems(12.))
            .flex()
            .flex_col()
            .gap_1()
            .child(self.list_view(window, cx))
            .child(self.below(window, cx));
        let closer = closer.map(|closer| {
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
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.above(window, cx))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .flex()
                    .when(!is_wide, |d| d.flex_col())
                    .gap_2()
                    .child(list)
                    .children(closer),
            )
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, window, cx| {
                let dragged = *e.drag(cx);
                this.drag(dragged, e.event.position, window, cx);
            }))
            .into_any_element()
    }

    fn above(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let processes = &self.processes;
        let (handle, mark) = self.controls.borrow_mut().part_in_page(SEARCH, cx);
        let reached = self.is_reached(Some(Region::Page));
        let is_focused = handle.is_focused(window);
        handle.tab_stop(reached);
        let long = processes.search.read(cx).text().encode_utf16().count();
        let search = div()
            .key_context("Typing")
            .relative()
            .child(mark)
            .flex_1()
            .min_w(rems(14.))
            .h(rems(2.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded_md()
            .border_2()
            .border_color(color(if is_focused {
                colors.focus
            } else {
                colors.edge
            }))
            .bg(color(colors.card))
            .child(div().flex_1().h_full().child(processes.search.clone()))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(words::SEARCH_LENGTH.with(&[&long.to_string()])),
            );
        let commands = self.control(
            "processes-commands",
            words::SEARCH_COMMANDS.text(),
            Kind::Check(processes.with_commands),
            Some(Region::Page),
            cx,
            |this, _, cx| this.search_commands(cx),
        );
        let clear = (long > 0).then(|| {
            self.button(
                "processes-clear",
                words::SEARCH_CLEAR.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_search(cx),
            )
        });
        let how = processes.table.how();
        let views = [
            (View::Groups, words::VIEW_GROUPS),
            (View::List, words::VIEW_LIST),
            (View::Tree, words::VIEW_TREE),
        ];
        let views = views.into_iter().enumerate().map(|(n, (view, name))| {
            let kind = Kind::Choice(how.view == view);
            let id = format!("processes-view-{n}");
            self.control(
                id,
                name.text(),
                kind,
                Some(Region::Page),
                cx,
                move |this, _, cx| {
                    this.view_by(n, cx);
                },
            )
            .aria_position_in_set(n)
        });
        let views = div()
            .id("processes-views")
            .role(Role::RadioGroup)
            .aria_label(words::VIEW.text())
            .aria_size_of_set(3)
            .flex()
            .children(views.collect::<Vec<_>>());
        let mut buttons = Vec::new();
        if how.view != View::List {
            for (name, word, is_open) in [
                ("processes-open", words::OPEN_ALL, true),
                ("processes-close", words::CLOSE_ALL, false),
            ] {
                buttons.push(self.button(
                    name,
                    word.text(),
                    Region::Page,
                    cx,
                    move |this, _, cx| this.open_all(is_open, cx),
                ));
            }
        }
        buttons.push(self.button(
            "processes-columns",
            words::CHOOSE_COLUMNS.text(),
            Region::Page,
            cx,
            |this, window, cx| this.open_columns(window, cx),
        ));
        let pause = match processes.pause == Pause::Yes {
            true => words::GO_ON,
            false => words::PAUSE,
        };
        buttons.push(self.button(
            "processes-pause",
            pause.text(),
            Region::Page,
            cx,
            |this, window, cx| this.pause_or_go_on(window, cx),
        ));
        let chosen = processes.table.chosen_one();
        buttons.extend(self.end_buttons_of_chosen(chosen.as_ref(), cx));
        let paused = self.paused().map(|paused| {
            div()
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.notice))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of("processes-paused", paused))
        });
        let row = || div().flex().flex_wrap().items_center().gap_1();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(row().child(search).children(clear).child(commands))
            .child(row().child(views).children(buttons).children(paused))
    }

    fn list_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let processes = &self.processes;
        let rows = processes.table.rows().clone();
        let across = self.across(window);
        let is_empty = rows.is_empty();
        let body = match is_empty {
            true => self.no_rows(cx),
            false => self.rows_view(rows, window, cx),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(color(colors.line))
            .bg(color(colors.card))
            .child(self.titles(&across, cx))
            .child(body)
            .when(across.whole > across.seen, |d| {
                d.child(self.aside_bar(&across, cx))
            })
    }

    fn no_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let processes = &self.processes;
        let is_there = matches!(processes.state, Shown::Value(()));
        let is_none_found = is_there && processes.table.is_looking();
        let word = match is_none_found {
            true => words::NONE_FOUND.text(),
            false => processes.nothing(),
        };
        // Beside it is the one in the box, and this is where it is needed.
        let clear = is_none_found.then(|| {
            self.button(
                "processes-none-clear",
                words::SEARCH_CLEAR.text(),
                Region::Page,
                cx,
                |this, _, cx| this.clear_search(cx),
            )
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(words_of("processes-none", word))
            .children(clear)
            .into_any_element()
    }

    fn titles(&self, across: &Across, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let others = across.others.iter().map(|(field, from, wide)| {
            self.title(*field, *wide, cx)
                .absolute()
                .top_0()
                .left(*from - across.aside)
        });
        let others: Vec<_> = others.collect();
        div()
            .flex_none()
            .w_full()
            .h(rems(2.))
            .flex()
            .border_b_1()
            .border_color(color(colors.line))
            .bg(color(colors.side))
            .child(self.title(Field::Name, across.name, cx).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .children(others),
            )
    }

    fn title(&self, field: Field, wide: Pixels, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let how = self.processes.table.how();
        let is_by = how.sort == field;
        let name = field.name().text();
        let label = match (is_by, how.falling) {
            (true, true) => words::SORTED_FALLING.with(&[&name]),
            (true, false) => words::SORTED_RISING.with(&[&name]),
            _ => name.clone(),
        };
        let arrow = is_by.then(|| {
            let arrow = if how.falling { "\u{2193}" } else { "\u{2191}" };
            div().flex_none().child(arrow)
        });
        let inside = div()
            .w_full()
            .h_full()
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .when(field_is_right(field), |d| d.justify_end())
            .rounded_sm()
            .hover(|d| d.bg(color(colors.hover)))
            .when(is_by, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(div().min_w_0().truncate().child(name.clone()))
            .children(arrow);
        let what = match field {
            Field::Name => (how.view == View::Groups).then_some(words::GROUPS_WHAT),
            _ => field.what(),
        };
        let id = format!("{TITLE}{}", field.key());
        let tip = self.tip(move || {
            let what = what.map(|what| div().child(what.text()));
            let name = div().font_weight(FontWeight::SEMIBOLD).child(name.clone());
            div().child(name).children(what).into_any_element()
        });
        let button = self
            .pressable(
                id.into(),
                // Of a heading of a column it is not said that it can be pressed.
                Role::Button,
                label,
                Some(Region::Page),
                cx,
                move |this, _, cx| this.sort_by(field, cx),
            )
            .child(inside)
            .when_some(what, |d, what| d.aria_description(what.text()))
            .p_0()
            .size_full()
            .tooltip(tip);
        let edge = div()
            .id(format!("edge-{}", field.key()))
            .absolute()
            .right_0()
            .top_0()
            .h_full()
            .w(px(7.))
            .border_r_1()
            .border_color(color(colors.line))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.processes.drag = (e.position.x, wide);
                    cx.stop_propagation();
                }),
            )
            .on_drag(Dragged::Edge(field), |_, _, _, cx| cx.new(|_| Empty));
        div().w(wide).h_full().relative().child(button).child(edge)
    }

    fn tip(
        &self,
        view: impl Fn() -> AnyElement + Clone + 'static,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        let colors = self.colors();
        move |_, cx| {
            let view = view.clone();
            let tip = Tip {
                view: Box::new(view),
                colors,
            };
            cx.new(|_| tip).into()
        }
    }

    fn rows_view(
        &self,
        rows: Arc<Vec<Row>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let processes = &self.processes;
        let is_flat = processes.table.how().view == View::List;
        let (handle, mark) = self.controls.borrow_mut().part_in_page(LIST, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let is_focused = handle.is_focused(window);
        let count = rows.len();
        let list = uniform_list(
            "processes-rows",
            count,
            cx.processor(|this, range: Range<usize>, window, cx| this.rows(range, window, cx)),
        )
        .track_scroll(&processes.list)
        .size_full();
        div()
            .id(LIST)
            .role(if is_flat { Role::ListBox } else { Role::Tree })
            .aria_label(words::PROCESSES.text())
            .aria_size_of_set(self.seat().1)
            .track_focus(&handle)
            .flex_1()
            .min_h_0()
            .relative()
            .on_action(cx.listener(|this, _: &Down, _, cx| this.go_to_row(Go::By(1), cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.go_to_row(Go::By(-1), cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.go_to_row(Go::First, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.go_to_row(Go::Last, cx)))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                this.go_to_row(Go::By(this.rows_in_sight(window)), cx);
            }))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                this.go_to_row(Go::By(-this.rows_in_sight(window)), cx);
            }))
            .on_key_down(cx.listener(Self::key_at_rows))
            .on_mouse_move(cx.listener(|this, _, _, _| this.keep_still()))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.keep_still()))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let by = e.delta.pixel_delta(window.rem_size() * ROW);
                if by.x != px(0.) {
                    this.move_aside(this.processes.aside - by.x, window, cx);
                }
            }))
            // The one the keyboard is at first: it is what a screen reader is at, also when it is out of sight.
            .children(self.row_at_keyboard(is_focused, window, cx))
            .child(mark)
            .child(
                // How many there are is taken from what the rows are in, and only the one above keeps what it was.
                div()
                    .id("processes-others")
                    .role(Role::Group)
                    .aria_size_of_set(count)
                    .absolute()
                    .inset_0()
                    .right(BAR)
                    .child(list),
            )
            .children(self.down_bar(count, window, cx))
            .into_any_element()
    }

    fn rows_in_sight(&self, window: &Window) -> isize {
        let list = self.processes.list.0.borrow().base_handle.bounds();
        let count = list.size.height / (window.rem_size() * ROW);
        (count as isize - 1).max(1)
    }

    fn key_at_rows(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let of = &e.keystroke;
        let held = of.modifiers;
        if held.alt || held.platform {
            return;
        }
        match (held.control, held.shift, of.key.as_str()) {
            (false, false, "right") => self.go_aside(true, cx),
            (false, false, "left") => self.go_aside(false, cx),
            (true, false, "right" | "left") => {
                let by = window.rem_size() * 6.;
                let by = if of.key == "right" { by } else { -by };
                self.move_aside(self.processes.aside + by, window, cx);
            }
            // Held down it is one press.
            (false, false, "enter") if e.is_held => {}
            (false, false, "enter") => {
                let row = self.processes.table.row_seen(Instant::now());
                let key = row.map(|r| r.key.clone());
                if let Some(key) = key {
                    self.open_row(&key, true, window, cx);
                }
            }
            (false, false, "menu") | (false, true, "f10") if !e.is_held => {
                self.open_menu_by_keyboard(window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Which row the keyboard is at, and of how many. As long as it stays there these are what they were when it came:
    /// Narrator reads the whole row out again when they change (SM-REQ-440). What they are now is among the words then.
    fn seat(&self) -> (usize, usize) {
        let table = &self.processes.table;
        let now = (table.at(), table.rows().len());
        let said = self.processes.said.borrow();
        let id = table.row_at().map(|row| said_id(&row.key));
        // Also as the keyboard leaves, when a screen reader is still at it, but not when it comes back.
        let last = said
            .as_ref()
            .filter(|last| Some(&last.id) == id.as_ref() && last.was_focused);
        last.map_or(now, |last| last.seat)
    }

    /// Nothing to be seen: the row as a screen reader has it. It is the same one from one update to the next, and only
    /// another when the keyboard comes to another.
    fn row_at_keyboard(
        &self,
        is_focused: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let table = &self.processes.table;
        let row = table.row_at()?;
        let view = self.processes.list.0.borrow().base_handle.bounds();
        let place = self.row_place(table.at(), window);
        let id = said_id(&row.key);
        let seat = self.seat();
        let mut name = self.name_of(row);
        if seat != (table.at(), table.rows().len()) {
            let now = [table.at() + 1, table.rows().len()].map(|n| n.to_string());
            name.push_str(&words::AND.text());
            name.push_str(&words::NOW_AT.with(&[&now[0], &now[1]]));
        }
        let mut place = (place.top() - view.top(), place.size.height);
        let mut said = self.processes.said.borrow_mut();
        // Of something that changes in any other way at the same time, another name is told, and the whole row read out
        // again (SM-REQ-440). So it goes to its new place one frame after its words have changed.
        if let Some(last) = said.as_ref().filter(|last| last.id == id) {
            if last.name != name && last.place != place {
                place = last.place;
                let shell = cx.entity_id();
                window.on_next_frame(move |_, cx| cx.notify(shell));
            }
        }
        *said = Some(RowSaid {
            id: id.clone(),
            name: name.clone(),
            place,
            seat,
            was_focused: is_focused,
        });
        Some(
            self.said_of(id, seat.0, name, row, cx)
                .aria_active_descendant()
                .absolute()
                .left_0()
                .top(place.0)
                .w_full()
                .h(place.1),
        )
    }

    /// What is said of a row, all of it as it is now.
    fn name_of(&self, row: &Row) -> String {
        let table = &self.processes.table;
        let mut said: Vec<String> = Vec::new();
        for field in self.settings.columns() {
            let cell = spoken(&self.cell_of(&row.of, field, row.has_ended));
            said.push(match field {
                Field::Name => cell,
                _ => format!("{} {cell}", field.name().text()),
            });
        }
        said.splice(1..1, beside_name(row).iter().map(|w| w.to_string()));
        if table.how().view != View::List {
            let level = (row.level + 1).to_string();
            said.push(words::LEVEL_IS.with(&[&level]).to_string());
        }
        said.join(&words::AND.text())
    }

    /// What a screen reader has of a row, and does with it.
    fn said_of(
        &self,
        id: SharedString,
        n: usize,
        name: String,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let table = &self.processes.table;
        let is_flat = table.how().view == View::List;
        let on = |key: &Key, does: fn(&mut Shell, &Key, &mut Window, &mut Context<Shell>)| {
            let key = key.clone();
            let does = cx.listener(move |this, _: &(), window, cx| {
                if this.is_reached(Some(Region::Page)) {
                    does(this, &key, window, cx);
                }
            });
            move |_: Option<&gpui::accesskit::ActionData>,
                  window: &mut Window,
                  cx: &mut gpui::App| {
                does(&(), window, cx);
            }
        };
        let come_to =
            |this: &mut Shell, key: &Key, window: &mut Window, cx: &mut Context<Shell>| {
                this.focus_on(LIST, window, cx);
                this.press_row(key, cx);
            };
        let node = div().id(id).role(match is_flat {
            true => Role::ListBoxOption,
            false => Role::TreeItem,
        });
        named_quietly(node, name)
            .aria_position_in_set(n)
            .aria_selected(table.chosen() == Some(&row.key))
            .when_some(row.is_open, |d, is_open| d.aria_expanded(is_open))
            .on_a11y_action(Action::Focus, on(&row.key, come_to))
            .on_a11y_action(Action::Click, on(&row.key, come_to))
            .when(row.is_open.is_some(), |d| {
                d.on_a11y_action(
                    Action::Expand,
                    on(&row.key, |this, key, _, cx| {
                        this.open_or_close(key, true, cx)
                    }),
                )
                .on_a11y_action(
                    Action::Collapse,
                    on(&row.key, |this, key, _, cx| {
                        this.open_or_close(key, false, cx)
                    }),
                )
            })
    }

    fn rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let across = self.across(window);
        let is_focused = {
            let mut controls = self.controls.borrow_mut();
            controls.handle(LIST, cx).is_focused(window)
        };
        let rows = self.processes.table.rows().clone();
        let range = range.start.min(rows.len())..range.end.min(rows.len());
        let made = range.map(|n| self.row_view(n, &rows[n], &across, is_focused, cx));
        made.collect()
    }

    fn row_view(
        &self,
        n: usize,
        row: &Row,
        across: &Across,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let table = &self.processes.table;
        let is_chosen = table.chosen() == Some(&row.key);
        let is_at = table.at() == n;
        let seen = across.aside..across.aside + across.seen;
        let others = across
            .others
            .iter()
            .filter(|(_, from, wide)| *from < seen.end && *from + *wide > seen.start)
            .map(|(field, from, wide)| {
                self.cell_view(n, row, *field, cx)
                    .absolute()
                    .top_0()
                    .left(*from - across.aside)
                    .w(*wide)
            });
        let others: Vec<_> = others.collect();
        let key = row.key.clone();
        let pressed = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            this.focus_on(LIST, window, cx);
            match e.click_count {
                2 => this.open_row(&key, false, window, cx),
                _ => {
                    this.press_row(&key, cx);
                }
            }
        });
        let inside = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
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
            .child(
                self.cell_view(n, row, Field::Name, cx)
                    .flex_none()
                    .w(across.name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .children(others),
            );
        // The one the keyboard is at is there for a screen reader already.
        let row = match is_at {
            true => div().into_any_element(),
            false => self
                .said_of(id_of(&row.key).into(), n, self.name_of(row), row, cx)
                .absolute()
                .inset_0()
                .into_any_element(),
        };
        div()
            .h(rems(ROW))
            .w_full()
            .relative()
            .overflow_hidden()
            .child(row)
            .child(inside)
            .into_any_element()
    }

    fn cell_view(
        &self,
        n: usize,
        row: &Row,
        field: Field,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let cell = self.cell_of(&row.of, field, row.has_ended);
        let colors = match self.processes.table.chosen() == Some(&row.key) {
            true => self.colors().of_chosen(),
            false => self.colors(),
        };
        let menu = {
            let key = row.key.clone();
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                this.focus_on(LIST, window, cx);
                this.open_menu(&key, Some(field), e.position, window, cx);
                cx.stop_propagation();
            })
        };
        let shown = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .when(field_is_right(field), |d| d.justify_end())
            .children(self.in_line(&cell, field.is_of_others(), colors));
        let is_name = field == Field::Name;
        let is_group = matches!(row.of, Of::Group(_));
        let tip = self.tip_of(cell, (is_name && is_group).then_some(words::GROUPS_WHAT));
        div()
            .id(format!("cell-{n}-{}", field.key()))
            .h_full()
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .on_mouse_down(MouseButton::Right, menu)
            .tooltip(tip)
            .map(|d| match is_name {
                true => {
                    let beside = beside_name(row).into_iter().map(|word| tag(word, colors));
                    d.children(self.before_name(row, colors, cx))
                        .child(shown.flex_initial())
                        .children(beside.collect::<Vec<_>>())
                }
                false => d.child(shown),
            })
    }

    /// How deep it is, and whether it is open.
    fn before_name(&self, row: &Row, colors: Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        let step = rems(STEP * row.level.min(STEPS) as f32);
        all.push(div().flex_none().w(step).into_any_element());
        if row.level > STEPS {
            all.push(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child((row.level + 1).to_string())
                    .into_any_element(),
            );
        }
        let sign = div()
            .flex_none()
            .w(rems(1.1))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_base();
        all.push(match row.is_open {
            None => sign.into_any_element(),
            Some(is_open) => {
                let key = row.key.clone();
                let turn = cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.focus_on(LIST, window, cx);
                    this.open_or_close(&key, !is_open, cx);
                    cx.stop_propagation();
                });
                sign.cursor_pointer()
                    .hover(|d| d.bg(color(colors.line)))
                    .on_mouse_down(MouseButton::Left, turn)
                    .child(if is_open { "\u{25BE}" } else { "\u{25B8}" })
                    .into_any_element()
            }
        });
        all
    }

    /// All that is in the cell, which may be cut off there, and the reasons.
    fn tip_of(
        &self,
        cell: Cell,
        what: Option<words::Word>,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        let colors = self.colors();
        self.tip(move || {
            let part = |part: &Part| {
                let words: SharedString = match part {
                    Part::Own(text) => text.clone(),
                    Part::Missing(count) => missing(*count),
                    Part::State(state) => state.whole(),
                    Part::Outside(of) if of.is_empty() => words::BLANK.text(),
                    Part::Outside(of) => {
                        // Marks have an edge here too, and are elements of their own.
                        return super::super::values::whole_of(of, colors).into_any_element();
                    }
                };
                div().min_w_0().child(words).into_any_element()
            };
            let parts: Vec<_> = cell.iter().map(part).collect();
            let what = what.map(|what| div().text_xs().child(what.text()));
            div()
                .child(div().flex().flex_wrap().items_center().children(parts))
                .children(what)
                .into_any_element()
        })
    }

    fn bar(&self) -> Div {
        div().bg(color(self.colors().side))
    }

    fn thumb(&self, id: &'static str, what: Dragged) -> gpui::Stateful<Div> {
        let colors = self.colors();
        div()
            .id(id)
            .absolute()
            .rounded_full()
            .bg(color(colors.edge))
            .on_drag(what, |_, _, _, cx| cx.new(|_| Empty))
    }

    /// How far down the list is, to be seen and dragged.
    fn down_bar(
        &self,
        count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let list = self.processes.list.0.borrow().base_handle.clone();
        let view = list.bounds().size.height;
        let whole = window.rem_size() * ROW * count as f32;
        if whole <= view || view <= px(0.) {
            return None;
        }
        let long = thumb_length(view, whole);
        let at = (view - long) * ((-list.offset().y) / (whole - view)).clamp(0., 1.);
        let thumb = self
            .thumb("down-thumb", Dragged::Down)
            .left(px(2.))
            .w(px(7.))
            .top(at)
            .h(long)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    let list = this.processes.list.0.borrow().base_handle.clone();
                    this.processes.drag = (e.position.y, -list.offset().y);
                    cx.stop_propagation();
                }),
            );
        let bar = self.bar().id("down-bar").on_click(cx.listener(
            move |this, e: &ClickEvent, window, cx| {
                let list = this.processes.list.0.borrow().base_handle.clone();
                let is_below = e.position().y - list.bounds().top() > at;
                this.scroll_rows(
                    -list.offset().y + if is_below { view } else { -view },
                    window,
                    cx,
                );
            },
        ));
        Some(
            bar.absolute()
                .right_0()
                .top_0()
                .h_full()
                .w(BAR)
                .child(thumb),
        )
    }

    fn scroll_rows(&mut self, to: Pixels, window: &Window, cx: &mut Context<Self>) {
        let list = self.processes.list.0.borrow().base_handle.clone();
        let whole = window.rem_size() * ROW * self.processes.table.rows().len() as f32;
        let most = (whole - list.bounds().size.height).max(px(0.));
        list.set_offset(point(px(0.), -to.clamp(px(0.), most)));
        cx.notify();
    }

    fn aside_bar(&self, across: &Across, cx: &mut Context<Self>) -> impl IntoElement {
        let long = thumb_length(across.seen, across.whole);
        let most = across.whole - across.seen;
        let at = (across.seen - long) * (across.aside / most);
        let from = across.aside;
        let thumb = self
            .thumb("aside-thumb", Dragged::Aside)
            .top(px(2.))
            .h(px(7.))
            .left(across.name + at)
            .w(long)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.processes.drag = (e.position.x, from);
                    cx.stop_propagation();
                }),
            );
        let by = across.seen * 0.8;
        let middle = across.name + at;
        self.bar()
            .id("aside-bar")
            .flex_none()
            .relative()
            .w_full()
            .h(BAR)
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let left = this.processes.list.0.borrow().base_handle.bounds().left();
                let is_right = e.position().x - left > middle;
                this.move_aside(from + if is_right { by } else { -by }, window, cx);
            }))
            .child(thumb)
    }

    fn drag(
        &mut self,
        dragged: Dragged,
        to: gpui::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (from, was) = self.processes.drag;
        match dragged {
            Dragged::Edge(field) => {
                let wide = (was + to.x - from) / window.rem_size();
                self.widen(field, wide, window, cx);
            }
            Dragged::Down => {
                let view = self
                    .processes
                    .list
                    .0
                    .borrow()
                    .base_handle
                    .bounds()
                    .size
                    .height;
                let whole = window.rem_size() * ROW * self.processes.table.rows().len() as f32;
                let room = view - thumb_length(view, whole);
                if room > px(0.) {
                    let by = (whole - view) * ((to.y - from) / room);
                    self.scroll_rows(was + by, window, cx);
                }
            }
            Dragged::Aside => {
                let across = self.across(window);
                let room = across.seen - thumb_length(across.seen, across.whole);
                if room > px(0.) {
                    let by = (across.whole - across.seen) * ((to.x - from) / room);
                    self.move_aside(was + by, window, cx);
                }
            }
        }
    }

    fn below(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let processes = &self.processes;
        let table = &processes.table;
        let mut notes: Vec<AnyElement> = Vec::new();
        let mut note = |id: &'static str, word: SharedString| {
            notes.push(div().min_w_0().child(words_of(id, word)).into_any_element());
        };
        if table.snapshot().is_some() {
            note("processes-count", self.count());
        }
        if let Some(of) = table.chosen_one() {
            note("processes-chosen", words::IS_CHOSEN.with(&[&name_of(&of)]));
        }
        if table.how().view == View::Groups {
            note("processes-groups", words::GROUPS_WHAT.text());
        }
        if self.settings.columns().contains(&Field::Moved) {
            note("processes-moved", words::MOVED_NOTE.text());
        }
        if let Some(snapshot) = table.snapshot() {
            if snapshot.cards_missing > 0 {
                let count = snapshot.cards_missing.to_string();
                note("processes-cards", words::CARDS_MISSING.with(&[&count]));
            }
        }
        let is_focused = {
            let mut controls = self.controls.borrow_mut();
            controls.handle(LIST, cx).is_focused(window)
        };
        let missing = table.row_at().filter(|_| is_focused);
        if let Some(missing) = missing.and_then(|row| self.missing(row)) {
            note("processes-missing", words::MISSING_WHY.with(&[&missing]));
        }
        let refused = table.snapshot().map_or(0, |s| s.refused);
        // One for all of them, and not one for each (SM-REQ-408).
        let refused = (refused > 0 && !self.elevated).then(|| {
            let why = self.button(
                "processes-refused-why",
                words::REFUSED_WHY.text(),
                Region::Page,
                cx,
                |this, window, cx| this.go(Page::About, window, cx),
            );
            let word = words::REFUSED.with(&[&refused.to_string()]);
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(words_of("processes-refused", word))
                .child(why)
        });
        let word = (!processes.word.is_empty()).then(|| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(colors.text))
                .child(words_of("processes-word", processes.word.clone()))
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
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_4()
                    .children(notes)
                    .children(refused),
            )
    }

    /// The reasons of what is not there in a row, which the pointer gets at the cell.
    fn missing(&self, row: &Row) -> Option<String> {
        let mut all = Vec::new();
        for field in self.settings.columns() {
            for part in self.cell_of(&row.of, field, row.has_ended) {
                if let Part::State(state @ (State::Unavailable(_) | State::NotRead(_))) = part {
                    let why = words::IS.with(&[&field.name().text(), &state.whole()]);
                    all.push(why.to_string());
                }
            }
        }
        (!all.is_empty()).then(|| all.join(&words::AND.text()))
    }
}

/// How the names of the titles begin.
pub const TITLE: &str = "title-";

fn tag(word: SharedString, colors: Palette) -> Div {
    div()
        .flex_none()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(color(colors.edge))
        .text_xs()
        .child(word)
}

fn thumb_length(seen: Pixels, whole: Pixels) -> Pixels {
    (seen * (seen / whole)).max(px(24.)).min(seen)
}

/// Numbers are below each other by their last digits.
fn field_is_right(field: Field) -> bool {
    matches!(
        field,
        Field::Pid
            | Field::Processor
            | Field::Private
            | Field::Moved
            | Field::Cards
            | Field::Threads
    )
}

/// Of the row the keyboard is at.
fn said_id(key: &Key) -> SharedString {
    format!("at-{}", id_of(key)).into()
}

/// The same for the same row, wherever it is.
fn id_of(key: &Key) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("row-{:x}", hasher.finish())
}

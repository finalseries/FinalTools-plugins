//! The list: what is above it, its titles, its rows, and what is said below it. The name stays where it is, and the other
//! columns can be moved aside below it (SM-EDGE-412).

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, point, px, relative, rems, size, uniform_list, AnyElement, Bounds, ClickEvent, Context,
    Div, DragMoveEvent, Empty, Entity, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    Pixels, Role, ScrollEvent, ScrollHandle, SharedString, Window,
};

use line_field::Field as Line;

use super::super::controls::{together, Kind, Region};
use super::super::icons::{self, icon};
use super::super::listed::{on_pane, Pane};
use super::super::services::names_of;
use super::super::steady;
use super::super::values::{named_quietly, pill, spoken};
use super::super::view::words_of;
use super::super::{Down, End, Home, Page, PageDown, PageUp, Shell, Up};
use super::tiles::of_field;
use super::{name_of, Pause, LIST, SEARCH};
use crate::processes::field::{
    amount, amount_of_group, members, missing, Cell, Field, Part, State,
};
use crate::processes::search::Hit;
use crate::processes::table::{Go, Key, Of, Row, Seen, View};
use crate::processes::Entry;
use crate::source::Shown;
use crate::theme::{color, Palette};
use crate::words;

/// How high a row is, in lengths of the text.
const ROW: f32 = 2.4;
/// How far what is chosen stays from the edges of the list, and the room right of the last column, for the button above it.
const INSET: f32 = 0.375;
const GUTTER: f32 = 1.1;
/// Below this height of the window, in lengths of the text, the tiles are without their curves.
const LOW: f32 = 36.;
/// From this width on, in lengths of the text, what is looked at closer is beside the list and not below it.
pub const WIDE: f32 = 58.;
/// How wide the bars are by which the list can be moved with the pointer.
pub const BAR: Pixels = px(11.);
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
        let room = (room - rem * (2. * INSET + GUTTER)).max(px(0.));
        let mut whole = px(0.);
        let mut others = Vec::new();
        for field in self.columns().into_iter().skip(1) {
            others.push((field, whole, width(field)));
            whole += width(field);
        }
        // The names have all that the others leave, until the person says otherwise; and never more than that, or than is
        // needed for the others to be seen.
        let most = (room * 0.6).max(room - whole);
        let name = match processes.widths.contains_key(Field::Name.key()) {
            true => width(Field::Name).min(most),
            false => most.min(width(Field::Name).max(room - whole)),
        };
        let seen = (room - name).max(px(0.));
        Across {
            name,
            others,
            whole,
            seen,
            aside: processes.aside.clamp(px(0.), (whole - seen).max(px(0.))),
        }
    }

    /// How wide the names are now, in lengths of the text.
    pub(super) fn name_width(&self, window: &Window) -> f32 {
        self.across(window).name / window.rem_size()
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
            .gap(rems(0.4))
            .child(self.list_view(window, cx))
            .child(self.below(window, cx));
        let closer = closer.map(|closer| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .map(|d| match is_wide {
                    true => d.w(rems(17.5)),
                    false => d.flex_grow(1.),
                })
                .child(closer)
        });
        let is_low = window.viewport_size().height / window.rem_size() < LOW;
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(rems(0.75))
            .child(self.above(window, cx))
            .children(self.tiles_view(is_low, cx))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .flex()
                    .when(!is_wide, |d| d.flex_col())
                    .gap(rems(0.75))
                    .child(list)
                    .children(closer),
            )
            .map(|d| self.dragged(d, cx))
            .into_any_element()
    }

    /// A box to look for something in a list, with how much there is in it.
    pub(in super::super) fn search_view(
        &self,
        name: &'static str,
        search: &Entity<Line>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.colors();
        let (handle, mark) = self.controls.borrow_mut().part_in_page(name, cx);
        let reached = self.is_reached(Some(Region::Page));
        let is_focused = handle.is_focused(window);
        handle.tab_stop(reached);
        let long = search.read(cx).text().encode_utf16().count();
        let is_long = long > 200;
        div()
            .key_context("Typing")
            .relative()
            .child(mark)
            .flex_1()
            .min_w(rems(11.))
            .max_w(rems(22.))
            .h(rems(2.))
            .px(rems(0.6))
            .flex()
            .items_center()
            .gap(rems(0.45))
            .rounded(rems(0.6))
            .border_2()
            .border_color(match (is_focused, colors.contrast) {
                (true, _) => color(colors.focus),
                (false, true) => color(colors.edge),
                _ => gpui::transparent_black(),
            })
            .bg(color(match is_focused {
                true => colors.card,
                false => colors.fill,
            }))
            .child(icon(icons::find, 0.95, color(colors.faint)))
            .child(div().flex_1().h_full().child(search.clone()))
            .children(is_long.then(|| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(words::SEARCH_LENGTH.with(&[&long.to_string()]))
            }))
    }

    /// Has it follow the pointer when a bar or an edge in it is dragged.
    pub(in super::super) fn dragged(&self, of: Div, cx: &mut Context<Self>) -> Div {
        of.on_drag_move(cx.listener(|this, e: &DragMoveEvent<Dragged>, window, cx| {
            let dragged = *e.drag(cx);
            this.drag(dragged, e.event.position, window, cx);
        }))
    }

    /// What the rows of this page are scrolled by, and how high all of them are together.
    fn rows_of_page(&self, window: &Window) -> (ScrollHandle, Pixels) {
        let (list, high, count) = on_pane!(self.page, P => {
            let own = P::of(self);
            (&own.list, self.listed_row::<P>(window), own.table.rows().len())
        }, _ => (&self.processes.list, ROW, self.processes.table.rows().len()));
        let list = list.0.borrow().base_handle.clone();
        (list, window.rem_size() * high * count as f32)
    }

    /// What the page is shown by, and what is done with the one that is chosen.
    fn above(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let processes = &self.processes;
        let is_empty = processes.search.read(cx).text().is_empty();
        let search = self.search_view(SEARCH, &processes.search, window, cx);
        let clear = (!is_empty).then(|| {
            self.tool(
                "processes-clear",
                words::SEARCH_CLEAR.text(),
                icons::close,
                false,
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
        let views = together(colors)
            .id("processes-views")
            .role(Role::RadioGroup)
            .aria_label(words::VIEW.text())
            .aria_size_of_set(3)
            .children(views.collect::<Vec<_>>());
        let (pause, picture) = match processes.pause == Pause::Yes {
            true => (words::GO_ON, icons::play),
            false => (words::PAUSE, icons::pause),
        };
        let pause = self.tool(
            "processes-pause",
            pause.text(),
            picture,
            processes.pause == Pause::Yes,
            cx,
            |this, window, cx| this.pause_or_go_on(window, cx),
        );
        let more = self.tool(
            MORE,
            words::MORE.text(),
            icons::more,
            false,
            cx,
            |this, window, cx| this.open_more(window, cx),
        );
        let is_open = processes.closer.is_some();
        let look = match is_open {
            true => words::LOOK_NOT,
            false => words::LOOK,
        };
        let look = self.tool(
            "processes-look",
            look.text(),
            icons::info,
            is_open,
            cx,
            |this, window, cx| this.look_or_not(window, cx),
        );
        let chosen = processes.table.chosen_one();
        let end = self.end_button_of_chosen(chosen.as_ref(), cx);
        let paused = self.paused().map(|paused| {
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
                .child(words_of("processes-paused", paused))
        });
        let row = || div().flex().flex_wrap().items_center().gap(rems(0.35));
        row()
            .flex_none()
            .justify_between()
            .child(row().child(views).child(pause).child(more).children(paused))
            .child(
                row()
                    .flex_1()
                    .justify_end()
                    .child(search)
                    .children(clear)
                    .child(look)
                    .child(end),
            )
    }

    fn list_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let processes = &self.processes;
        let rows = processes.table.rows().clone();
        let across = self.across(window);
        self.processes.titled.set((across.name, across.seen));
        let is_empty = rows.is_empty();
        let body = match is_empty {
            true => self.no_rows(cx),
            false => self.rows_view(rows, window, cx),
        };
        self.ground()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.titles(&across, colors, cx))
            .child(body)
            .when(across.whole > across.seen, |d| {
                d.child(self.aside_bar(&across, window, cx))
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

    fn titles(&self, across: &Across, colors: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let others = across.others.iter().map(|(field, from, wide)| {
            self.title(*field, *wide, cx)
                .absolute()
                .top_0()
                .left(*from - across.aside)
        });
        let others: Vec<_> = others.collect();
        let colums = self.pressable(
            COLUMNS.into(),
            Role::Button,
            words::CHOOSE_COLUMNS.text(),
            Some(Region::Page),
            cx,
            |this, window, cx| this.open_columns(window, cx),
        );
        let face = div()
            .size(rems(1.5))
            .flex()
            .items_center()
            .justify_center()
            .rounded(rems(0.4))
            .hover(|d| d.bg(color(colors.hover)))
            .child(icon(icons::plus, 0.85, color(colors.faint)));
        let tip = || div().child(words::CHOOSE_COLUMNS.text()).into_any_element();
        div()
            .flex_none()
            .w_full()
            .h(rems(2.1))
            .pl(rems(INSET))
            .flex()
            .items_center()
            .text_xs()
            .border_b_1()
            .border_color(color(colors.line))
            .child(self.title(Field::Name, across.name, cx).flex_none())
            .child(
                div()
                    .flex_none()
                    .w(across.seen)
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .children(others),
            )
            .child(colums.p_0().child(face).tooltip(self.tip(tip)))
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
        let own = of_field(field, colors.of).unwrap_or(colors.text);
        let inside = div()
            .size_full()
            .px(rems(PAD))
            .flex()
            .items_center()
            .gap(rems(0.15))
            .when(field_is_right(field), |d| d.justify_end())
            .rounded(rems(0.4))
            .hover(|d| d.bg(color(colors.hover)))
            .text_color(color(if is_by { own } else { colors.faint }))
            .when(is_by, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(div().min_w_0().truncate().child(field.title().text()))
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
            .rounded(rems(0.4))
            .size_full()
            .tooltip(tip);
        // It is there to be seen when the pointer comes to it.
        let edge = div()
            .id(format!("edge-{}", field.key()))
            .absolute()
            .right_0()
            .top(rems(0.4))
            .bottom(rems(0.4))
            .w(px(7.))
            .border_r_1()
            .border_color(gpui::transparent_black())
            .hover(|d| d.border_color(color(colors.edge)))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.processes.drag = (e.position.x, wide);
                    cx.stop_propagation();
                }),
            )
            .on_drag(Dragged::Edge(field), |_, _, _, cx| cx.new(|_| Empty));
        let columns = cx.listener(|this, _: &MouseDownEvent, window, cx| {
            this.open_columns(window, cx);
            cx.stop_propagation();
        });
        div()
            .w(wide)
            .h_full()
            .relative()
            .on_mouse_down(MouseButton::Right, columns)
            .child(button)
            .child(edge)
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
            .children(self.down_bar(window, cx))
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

    /// Which row the keyboard is at, and of how many, as a screen reader has it.
    fn seat(&self) -> (usize, usize) {
        let table = &self.processes.table;
        let id = table.row_at().map(|row| said_id(&row.key));
        let now = (table.at(), table.rows().len());
        self.processes.said.seat(id.as_ref(), now)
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
        let told = steady::Row {
            id: said_id(&row.key),
            name: self.name_of(row),
            place: (place.top() - view.top(), place.size.height),
            seat: (table.at(), table.rows().len()),
        };
        let told = self.processes.said.told(told, is_focused, window, cx);
        Some(
            self.said_of(told.id, told.seat.0, told.name, row, cx)
                .aria_active_descendant()
                .absolute()
                .left_0()
                .top(told.place.0)
                .w_full()
                .h(told.place.1),
        )
    }

    /// What is said of a row, all of it as it is now.
    fn name_of(&self, row: &Row) -> String {
        let table = &self.processes.table;
        let mut said: Vec<String> = Vec::new();
        for field in self.columns() {
            let cell = spoken(&self.cell_of(&row.of, field, row.has_ended));
            said.push(match (field, &row.of) {
                // What it says of itself comes first, as it is to be seen.
                (Field::Name, Of::Process(of)) => match of.title() {
                    (said, Some(_)) => format!("{} {cell}", said.spoken()),
                    _ => cell,
                },
                (Field::Name, _) => cell,
                _ => format!("{} {cell}", field.name().text()),
            });
        }
        let services = self.processes.services_of_row(row);
        let services = services.map(|all| names_of(all));
        let beside = beside_name(row).into_iter().map(|w| w.to_string());
        said.splice(1..1, beside.chain(services));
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
        if self.processes.titled.get() != (across.name, across.seen) {
            // The window has another size, which is only known now: the titles are drawn for the one before.
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let is_focused = {
            let mut controls = self.controls.borrow_mut();
            controls.handle(LIST, cx).is_focused(window)
        };
        let rows = self.processes.table.rows().clone();
        let range = range.start.min(rows.len())..range.end.min(rows.len());
        self.processes.faces.make_room(cx);
        let most = self.most(&rows);
        let made = range.map(|n| self.row_view(n, &rows[n], &across, most, is_focused, cx));
        made.collect()
    }

    /// The most that any row has of what they are in order by. None if that is not measured.
    fn most(&self, rows: &[Row]) -> Option<f64> {
        let field = self.processes.table.how().sort;
        // Of one that has ended nothing is shown any more.
        let rows = rows.iter().filter(|row| !row.has_ended);
        let all = rows.filter_map(|row| amount_of(row, field));
        all.reduce(f64::max).filter(|most| *most > 0.)
    }

    fn row_view(
        &self,
        n: usize,
        row: &Row,
        across: &Across,
        most: Option<f64>,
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
                self.cell_view(n, row, *field, most, cx)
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
        let inside = div()
            .relative()
            .h_full()
            .mx(rems(INSET))
            .rounded(rems(0.55))
            .flex()
            .items_center()
            .map(|d| match is_chosen {
                true => d
                    .bg(color(colors.chosen))
                    .text_color(color(colors.on_chosen)),
                false => d
                    .when(n % 2 == 1, |d| d.bg(color(colors.side)))
                    .hover(|d| d.bg(color(colors.hover))),
            })
            .children(ring)
            .on_mouse_down(MouseButton::Left, pressed)
            .child(
                self.cell_view(n, row, Field::Name, None, cx)
                    .flex_none()
                    .w(across.name),
            )
            .child(
                div()
                    .flex_none()
                    .w(across.seen)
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
        most: Option<f64>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let cell = self.cell_of(&row.of, field, row.has_ended);
        let is_chosen = self.processes.table.chosen() == Some(&row.key);
        let own = self.colors();
        let colors = match is_chosen {
            true => own.of_chosen(),
            false => own,
        };
        let menu = {
            let key = row.key.clone();
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                this.focus_on(LIST, window, cx);
                this.open_menu(&key, Some(field), e.position, window, cx);
                cx.stop_propagation();
            })
        };
        if field == Field::Name {
            return self
                .name_view(n, row, cell, colors, cx)
                .on_mouse_down(MouseButton::Right, menu);
        }
        let is_right = field_is_right(field);
        let is_by = self.processes.table.how().sort == field;
        let amount = amount_of(row, field).filter(|_| !row.has_ended);
        // What is not in it is before the number, so that all of them end below each other.
        let (lacks, rest): (Cell, Cell) = match is_right {
            true => cell
                .iter()
                .cloned()
                .partition(|p| matches!(p, Part::Missing(_))),
            false => (Cell::new(), cell.clone()),
        };
        let mut inside = self.in_line(&lacks, false, colors);
        inside.extend(self.in_line(&rest, field.is_of_others(), colors));
        // How much of the most that any has that is.
        let bar = most.filter(|_| is_by).zip(amount).map(|(most, amount)| {
            let shade = match (is_chosen, of_field(field, own.of)) {
                (false, Some(shade)) => color(shade),
                _ => color(colors.text),
            };
            let part = (amount / most).clamp(0., 1.) as f32;
            div()
                .absolute()
                .bottom(rems(0.22))
                .right(rems(PAD))
                .w(rems(3.))
                .h(px(3.))
                .rounded_full()
                .bg(shade.opacity(0.16))
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .h_full()
                        .rounded_full()
                        .bg(shade)
                        .when(part > 0., |d| d.w(relative(part)).min_w(px(3.))),
                )
        });
        let tip = self.tip_of(cell, None);
        div()
            .id(format!("cell-{n}-{}", field.key()))
            .h_full()
            .px(rems(PAD))
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Right, menu)
            .tooltip(tip)
            .child(
                div()
                    .id(format!("value-{n}-{}", field.key()))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(rems(0.2))
                    .overflow_hidden()
                    .when(is_right, |d| d.justify_end())
                    .when(field == Field::Pid, |d| d.text_xs())
                    .when(field == Field::Pid || amount == Some(0.), |d| {
                        d.text_color(color(colors.faint))
                    })
                    .when(is_by && field.is_measured(), |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                    })
                    .children(inside),
            )
            .children(bar)
    }

    /// Its icon, what people know it by, and its file.
    fn name_view(
        &self,
        n: usize,
        row: &Row,
        cell: Cell,
        colors: Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let is_group = matches!(row.of, Of::Group(_));
        let first = first_of(&row.of);
        let (title, file) = first.title();
        let name = Cell::from([Part::Outside(title.clone())]);
        let name = div()
            .min_w_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .font_weight(FontWeight::MEDIUM)
            .children(self.in_line(&name, true, colors));
        let members: Cell = cell
            .iter()
            .filter(|p| matches!(p, Part::Members(_)))
            .cloned()
            .collect();
        let members = self.in_line(&members, true, colors);
        let file = file.map(|file| {
            let file = Cell::from([Part::Outside(file.clone())]);
            div()
                .min_w_0()
                // What it is called says more, and gives way later.
                .flex_shrink(3.)
                .flex()
                .items_center()
                .overflow_hidden()
                .text_xs()
                .text_color(color(colors.faint))
                .children(self.in_line(&file, true, colors))
        });
        let what = match (file.is_some(), is_group) {
            (true, _) => Some(words::TITLE_WHAT),
            (false, true) => Some(words::GROUPS_WHAT),
            _ => None,
        };
        let mut whole = cell;
        if file.is_some() {
            let said = [
                Part::Outside(title.clone()),
                Part::Own(words::SPACED.with(&[""])),
            ];
            whole.splice(0..0, said);
        }
        let shown = div()
            .id(format!("value-{n}-name"))
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .overflow_hidden()
            .tooltip(self.tip_of(whole, what))
            .child(name)
            .children(members)
            .children(file);
        // The services have a tip of their own beside it.
        let services = self.processes.services_of_row(row);
        let services = services.map(|all| self.services_tag(format!("services-{n}"), all, colors));
        let beside = beside_name(row).into_iter().map(|word| pill(word, colors));
        let beside: Vec<_> = beside.collect();
        div()
            .id(format!("cell-{n}-name"))
            .h_full()
            .pr(rems(PAD))
            .flex()
            .items_center()
            .gap(rems(0.5))
            .children(self.before_name(row, colors, cx))
            .child(self.face(first, 1.625, colors))
            .child(shown)
            .children(services)
            .children(beside)
    }

    /// How deep it is, and whether it is open.
    fn before_name(&self, row: &Row, colors: Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        let step = rems(STEP * row.level.min(STEPS) as f32);
        if row.level > 0 {
            all.push(div().flex_none().w(step).into_any_element());
        }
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
            .justify_center();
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
                    .on_mouse_down(MouseButton::Left, turn)
                    .child(icon(
                        if is_open {
                            icons::opened
                        } else {
                            icons::closed
                        },
                        0.7,
                        color(colors.faint),
                    ))
                    .into_any_element()
            }
        });
        all
    }

    /// All that is in the cell, which may be cut off there, and the reasons.
    pub(in super::super) fn tip_of(
        &self,
        cell: Cell,
        what: Option<words::Word>,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        let colors = self.colors();
        self.tip(move || {
            let part = |part: &Part| {
                let words: SharedString = match part {
                    Part::Own(text) | Part::Small(text) | Part::Unseen(text) => text.clone(),
                    Part::Members(count) => members(*count),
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
        div()
    }

    fn thumb(&self, id: &'static str, what: Dragged) -> gpui::Stateful<Div> {
        let colors = self.colors();
        div()
            .id(id)
            .absolute()
            .rounded_full()
            .bg(color(colors.edge).opacity(if colors.contrast { 1. } else { 0.55 }))
            .hover(|d| d.bg(color(colors.edge)))
            .on_drag(what, |_, _, _, cx| cx.new(|_| Empty))
    }

    /// How far down the list is, to be seen and dragged.
    pub(in super::super) fn down_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (list, whole) = self.rows_of_page(window);
        let view = list.bounds().size.height;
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
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    let (list, _) = this.rows_of_page(window);
                    this.processes.drag = (e.position.y, -list.offset().y);
                    cx.stop_propagation();
                }),
            );
        let bar = self.bar().id("down-bar").on_click(cx.listener(
            move |this, e: &ClickEvent, window, cx| {
                let (list, _) = this.rows_of_page(window);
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
        let (list, whole) = self.rows_of_page(window);
        let most = (whole - list.bounds().size.height).max(px(0.));
        list.set_offset(point(px(0.), -to.clamp(px(0.), most)));
        cx.notify();
    }

    fn aside_bar(
        &self,
        across: &Across,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let long = thumb_length(across.seen, across.whole);
        let most = across.whole - across.seen;
        let at = (across.seen - long) * (across.aside / most);
        let before = across.name + window.rem_size() * INSET;
        let from = across.aside;
        let thumb = self
            .thumb("aside-thumb", Dragged::Aside)
            .top(px(2.))
            .h(px(7.))
            .left(before + at)
            .w(long)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.processes.drag = (e.position.x, from);
                    cx.stop_propagation();
                }),
            );
        let by = across.seen * 0.8;
        let middle = before + at;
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
                let (list, whole) = self.rows_of_page(window);
                let view = list.bounds().size.height;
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
        let at = table.row_at().filter(|_| is_focused);
        if let Some(all) = at.and_then(|row| processes.services_of_row(row)) {
            note("processes-services", names_of(all).into());
        }
        if let Some(word) = self.why_no_services(&processes.hosted) {
            note("processes-services-lack", word);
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
            .px(rems(0.4))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    // The button in it is higher than a line, and the rows are not to move when it comes.
                    .min_h(rems(1.7))
                    .gap_x_4()
                    .children(word)
                    .children(notes)
                    .children(refused),
            )
    }

    /// The reasons of what is not there in a row, which the pointer gets at the cell.
    fn missing(&self, row: &Row) -> Option<String> {
        let mut all = Vec::new();
        for field in self.columns() {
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

/// How far what is in a column is from its edges.
const PAD: f32 = 0.45;

/// What brings up the choice of columns, and what else can be done here.
pub const COLUMNS: &str = "processes-columns";
pub const MORE: &str = "processes-more";

/// The one a row stands for.
pub fn first_of(of: &Of) -> &Entry {
    match of {
        Of::Process(of) => of,
        Of::Group(of) => &of.members[0],
    }
}

fn amount_of(row: &Row, field: Field) -> Option<f64> {
    match &row.of {
        Of::Process(of) => amount(of, field),
        Of::Group(of) => amount_of_group(of, field),
    }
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
            | Field::Traffic
            | Field::Cards
            | Field::Video
            | Field::OfCard(_)
            | Field::Borrowed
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

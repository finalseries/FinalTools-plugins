//! What comes over the page until something in it is chosen: what can be done with a row, which columns there are, and what
//! became of each process that was to be ended. Nothing here does anything to a process: [`super::ends`] asks first.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    anchored, deferred, div, point, px, relative, rems, AnyElement, Context, FontWeight,
    KeyDownEvent, Pixels, Point, Role, SharedString, Window,
};

use super::super::controls::{switched_off, Region};
use super::super::icons::{self, icon};
use super::super::listed::on_pane;
use super::super::view::words_of;
use super::super::Shell;
use super::ends::{Kind as End, EACH};
use super::list::{COLUMNS as COLUMNS_BUTTON, MORE};
use super::LIST;
use crate::processes::field::{Field, COLUMNS};
use crate::processes::table::{Key, Of, View};
use crate::settings::COLUMN;
use crate::theme::color;
use crate::words;

/// How the name of the control of a column begins.
const OF_COLUMN: &str = "column-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Look,
    Open(bool),
    CopyRow,
    CopyCell(Field),
    Place,
    End(End),
}

/// What else can be done with the list.
#[derive(Clone, Copy)]
enum More {
    Open(bool),
    Commands,
    Columns,
    Numbers,
}

pub enum What {
    /// Of the row that was drawn there, or why nothing can be done with it.
    Menu {
        at: Point<Pixels>,
        key: Key,
        acts: Vec<Act>,
        why_not: Option<SharedString>,
    },
    /// Of the row that is chosen on another page, at the place it was asked for.
    Listed(Point<Pixels>),
    /// Which columns there are, at the place that was asked for.
    Columns(Point<Pixels>),
    /// What else can be done with the list, below its button.
    More(Point<Pixels>),
    /// What the numbers in it are.
    Numbers,
    /// What became of each.
    Each,
    /// What of this computer is handed to others.
    Share,
}

pub struct Popup {
    pub what: What,
    /// The control that brought it up.
    back: SharedString,
}

impl Shell {
    pub(in super::super) fn has_popup(&self) -> bool {
        self.processes.popup.is_some()
    }

    pub(in super::super) fn is_at_popup(&self) -> bool {
        self.has_popup() && self.asking.is_none()
    }

    pub(in super::super) fn open_popup(
        &mut self,
        what: What,
        first: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controls = self.controls.get_mut();
        let back = controls.focused(window).unwrap_or_else(|| LIST.into());
        let first = controls.handle(first, cx);
        self.processes.popup_scroll.set_offset(Point::default());
        self.processes.popup = Some(Popup { what, back });
        window.focus(&first, cx);
        cx.notify();
    }

    /// The keyboard is where it was before. Whether there was one.
    pub(in super::super) fn close_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(popup) = self.processes.popup.take() else {
            return false;
        };
        let back = self.controls.get_mut().handle(popup.back, cx);
        window.focus(&back, cx);
        cx.notify();
        true
    }

    /// The row is chosen first; one that cannot be only has the keyboard, and nothing is done to the one that was chosen
    /// before (SM-REQ-414). `field` is where the pointer was; without one each can be copied.
    pub(super) fn open_menu(
        &mut self,
        key: &Key,
        field: Option<Field>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can = self.press_row(key, cx);
        let table = &self.processes.table;
        let row = table.row_at().filter(|r| r.key == *key);
        let mut acts = Vec::new();
        if can {
            match table.chosen_one() {
                Some(Of::Process(of)) => {
                    acts.push(Act::Look);
                    let path = of.text(|d| &d.path).value();
                    if path.is_some_and(|p| !p.is_empty()) {
                        acts.push(Act::Place);
                    }
                }
                Some(Of::Group(_)) => {}
                None => return,
            }
        }
        if let Some(is_open) = row.and_then(|r| r.is_open) {
            acts.push(Act::Open(!is_open));
        }
        if can {
            acts.push(Act::CopyRow);
            let columns = match field {
                Some(field) => vec![field],
                None => self.columns(),
            };
            let columns = columns.into_iter().filter(|f| !f.is_private());
            acts.extend(columns.map(Act::CopyCell));
            // Below all that changes nothing.
            match self.processes.table.chosen_one() {
                Some(Of::Process(_)) => acts.extend([Act::End(End::One), Act::End(End::Tree)]),
                Some(Of::Group(_)) => acts.push(Act::End(End::Group)),
                None => {}
            }
        }
        let why_not = (!can).then(|| self.why_not_chosen(key));
        if let Some(why) = &why_not {
            self.say(why.clone(), cx);
        }
        let what = What::Menu {
            at,
            key: key.clone(),
            acts,
            why_not,
        };
        self.open_popup(what, "menu-0".into(), window, cx);
    }

    /// Of the row the keyboard is at, and at its place.
    pub(super) fn open_menu_by_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let table = &self.processes.table;
        let Some(key) = table.row_seen(Instant::now()).map(|r| r.key.clone()) else {
            return;
        };
        let place = self.row_place(table.at(), window);
        let at = place.origin + point(px(24.), place.size.height);
        self.open_menu(&key, None, at, window, cx);
    }

    pub(super) fn open_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = format!("{OF_COLUMN}{}", Field::Name.key());
        let at = self.below_control(COLUMNS_BUTTON);
        self.open_popup(What::Columns(at), first.into(), window, cx);
    }

    /// Where what a button brings up begins.
    fn below_control(&self, name: &str) -> Point<Pixels> {
        let place = self.controls.borrow().place(name);
        place.map_or(Point::default(), |place| {
            place.bottom_left() + point(px(0.), px(4.))
        })
    }

    pub(super) fn open_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.below_control(MORE);
        self.open_popup(What::More(at), "more-0".into(), window, cx);
    }

    fn more_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let mut acts = Vec::new();
        if self.processes.table.how().view != View::List {
            acts.extend([More::Open(true), More::Open(false)]);
        }
        acts.extend([More::Commands, More::Columns, More::Numbers]);
        let items = acts.into_iter().enumerate().map(|(n, act)| {
            let (label, is_on) = match act {
                More::Open(true) => (words::OPEN_ALL, None),
                More::Open(false) => (words::CLOSE_ALL, None),
                More::Commands => (words::SEARCH_COMMANDS, Some(self.processes.with_commands)),
                More::Columns => (words::CHOOSE_COLUMNS, None),
                More::Numbers => (words::NUMBERS_WHAT, None),
            };
            let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.close_popup(window, cx);
                match act {
                    More::Open(is_open) => this.open_all(is_open, cx),
                    More::Commands => this.search_commands(cx),
                    More::Columns => this.open_columns(window, cx),
                    More::Numbers => {
                        this.open_popup(What::Numbers, "numbers-close".into(), window, cx);
                    }
                }
            };
            let name = format!("more-{n}").into();
            match is_on {
                None => self.menu_item(name, label.text(), None, cx, does),
                Some(is_on) => {
                    self.menu_check(name, (label.text(), label.text()), is_on, None, cx, does)
                }
            }
        });
        let items = items.collect();
        self.menu_of(None, items, window)
    }

    /// Of each column that is shown what its values are.
    fn numbers_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let faint = color(self.colors().faint);
        let mut all = vec![(words::VIEW_GROUPS, words::GROUPS_WHAT)];
        let columns = self.columns().into_iter();
        all.extend(columns.filter_map(|field| Some((field.name(), field.what()?))));
        let lines = all.into_iter().enumerate().map(|(n, (name, what))| {
            div()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(words_of(format!("number-{n}"), name.text())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(faint)
                        .child(words_of(format!("number-what-{n}"), what.text())),
                )
        });
        let lines: Vec<_> = lines.collect();
        let close = self.button(
            "numbers-close",
            words::CLOSE.text(),
            Region::Popup,
            cx,
            |this, window, cx| {
                this.close_popup(window, cx);
            },
        );
        self.popup_box()
            .role(Role::Dialog)
            .aria_label(words::NUMBERS_WHAT.text())
            .p(rems(1.25))
            .gap(rems(0.75))
            .w(rems(26.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .child(self.heading("numbers-title", words::NUMBERS_WHAT.text()))
            .children(lines)
            .child(div().flex().justify_end().child(close))
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            what: What::Menu { key, .. },
            ..
        }) = &self.processes.popup
        else {
            return;
        };
        let key = key.clone();
        self.close_popup(window, cx);
        if let Act::Open(is_open) = act {
            return self.open_or_close(&key, is_open, cx);
        }
        // It may have ended while the menu was open, and that was said.
        let table = &self.processes.table;
        let Some(of) = table.chosen_one().filter(|_| table.chosen() == Some(&key)) else {
            return;
        };
        match act {
            Act::Look => self.open_row(&key, true, window, cx),
            Act::CopyRow => self.copy_row(cx),
            Act::CopyCell(field) => {
                let cell = self.cell_of(&of, field, false);
                self.copy_cell(field, cell, cx);
            }
            Act::Place => {
                if let Of::Process(of) = of {
                    self.open_place(&of, cx);
                }
            }
            Act::End(kind) => self.end(kind, &of, false, cx),
            Act::Open(_) => {}
        }
    }

    pub(in super::super) fn show_each(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        self.open_popup(What::Each, EACH.into(), window, cx);
    }

    pub(in super::super) fn popup_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let popup = self.processes.popup.as_ref()?;
        let content = match &popup.what {
            What::Menu {
                at, acts, why_not, ..
            } => {
                let place = anchored().position(*at).snap_to_window_with_margin(px(8.));
                let menu = self.menu_view(acts, why_not.as_ref(), window, cx);
                place.child(menu).into_any_element()
            }
            What::Listed(at) => {
                let place = anchored().position(*at).snap_to_window_with_margin(px(8.));
                let menu =
                    on_pane!(self.page, P => self.menu_in::<P>(window, cx), _ => return None);
                place.child(menu).into_any_element()
            }
            What::Columns(at) => {
                let place = anchored().position(*at).snap_to_window_with_margin(px(8.));
                let columns = self.columns_view(window, cx);
                place.child(columns).into_any_element()
            }
            What::More(at) => {
                let place = anchored().position(*at).snap_to_window_with_margin(px(8.));
                place.child(self.more_view(window, cx)).into_any_element()
            }
            What::Numbers => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.numbers_view(cx))
                .into_any_element(),
            What::Each => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.each_view(window, cx))
                .into_any_element(),
            What::Share => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.share_view(window, cx))
                .into_any_element(),
        };
        // A press beside it only takes it away.
        let behind = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                this.close_popup(window, cx);
                cx.stop_propagation();
            }))
            .child(content);
        Some(deferred(behind).into_any_element())
    }

    pub(super) fn popup_box(&self) -> gpui::Stateful<gpui::Div> {
        let colors = self.colors();
        div()
            .id("popup")
            .occlude()
            // Else it would be taken for one beside it.
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .overflow_y_scroll()
            .track_scroll(&self.processes.popup_scroll)
            .p(rems(0.375))
            .flex()
            .flex_col()
            .rounded(rems(0.8))
            .border_1()
            .border_color(color(match colors.contrast {
                true => colors.edge,
                false => colors.line,
            }))
            .bg(color(colors.card))
            .shadow_lg()
    }

    fn menu_view(
        &self,
        acts: &[Act],
        why_not: Option<&SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut items = Vec::new();
        let (mut n, mut has_end) = (0, false);
        for act in acts
            .iter()
            .copied()
            .map(Some)
            .chain(acts.is_empty().then_some(None))
        {
            let label = match act {
                Some(Act::Look) => words::DETAILS.text(),
                Some(Act::Open(true)) => words::OPEN.text(),
                Some(Act::Open(false)) => words::CLOSE_UP.text(),
                Some(Act::CopyRow) => words::COPY_ROW.text(),
                Some(Act::CopyCell(field)) => words::COPY_CELL.with(&[&field.name().text()]),
                Some(Act::Place) => words::OPEN_PLACE.text(),
                Some(Act::End(kind)) => kind.name().text(),
                None => words::CLOSE.text(),
            };
            let why_not = match (act, self.processes.table.chosen_one()) {
                (Some(Act::End(kind)), Some(of)) => self.end_what(kind, &of, false).err(),
                _ => None,
            };
            let is_end = matches!(act, Some(Act::End(_)));
            if is_end && !std::mem::replace(&mut has_end, true) && !items.is_empty() {
                items.push(self.divider());
            }
            let name = format!("menu-{n}");
            n += 1;
            items.push(
                self.menu_item(
                    name.into(),
                    label,
                    why_not,
                    cx,
                    move |this, window, cx| match act {
                        Some(act) => this.act(act, window, cx),
                        None => drop(this.close_popup(window, cx)),
                    },
                ),
            );
        }
        let why = why_not.map(|why| {
            div()
                .px_3()
                .py_1()
                .max_w(rems(20.))
                .child(words_of("menu-why", why.clone()))
        });
        self.menu_of(why, items, window)
    }

    pub(in super::super) fn menu_of(
        &self,
        why: Option<gpui::Div>,
        items: Vec<impl IntoElement>,
        window: &Window,
    ) -> AnyElement {
        self.popup_box()
            .role(Role::Menu)
            .aria_label(words::MENU.text())
            .min_w(rems(10.))
            .max_h(window.viewport_size().height - px(16.))
            .children(why)
            .children(items)
            .into_any_element()
    }

    /// Between what belongs together.
    fn divider(&self) -> AnyElement {
        div()
            .flex_none()
            .h(px(1.))
            .mx(rems(0.6))
            .my(rems(0.3))
            .bg(color(self.colors().line))
            .into_any_element()
    }

    /// One that is there or not, with what there is to know of it at its end. What is said of it may be more than what is
    /// shown.
    fn menu_check(
        &self,
        name: SharedString,
        (shown, label): (SharedString, SharedString),
        is_on: bool,
        beside: Option<SharedString>,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> AnyElement {
        let colors = self.colors();
        let is_among_others = name.starts_with("more-");
        let mark = div().flex_none().w(rems(1.1));
        let mark = mark.when(is_on, |d| {
            d.child(icon(icons::tick, 0.8, color(colors.text)))
        });
        let inside = div()
            .flex()
            .items_center()
            .gap(rems(0.35))
            // Those beside it that are no marks begin where its words do.
            .when(is_among_others, |d| d.flex_row_reverse())
            .px(rems(if is_among_others { 0.7 } else { 0.5 }))
            .py(rems(0.22))
            .rounded(rems(0.45))
            .hover(|d| d.bg(color(colors.hover)))
            .child(mark)
            .child(div().flex_1().min_w_0().child(shown))
            .children(beside.map(|beside| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(beside)
            }));
        let region = Some(Region::Popup);
        self.pressable(name, Role::CheckBox, label, region, cx, does)
            .aria_toggled(is_on.into())
            .p_0()
            .rounded(rems(0.5))
            .flex_none()
            .child(inside)
            .into_any_element()
    }

    /// The same of one that is always there. The keyboard comes to it, as its width can be changed.
    fn fixed_line(
        &self,
        name: SharedString,
        (shown, label): (SharedString, SharedString),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tick = icon(icons::tick, 0.8, color(self.colors().faint));
        let inside = div()
            .flex()
            .items_center()
            .gap(rems(0.35))
            .px(rems(0.5))
            .py(rems(0.22))
            .child(div().flex_none().w(rems(1.1)).child(tick))
            .child(div().flex_1().min_w_0().child(shown));
        let region = Some(Region::Popup);
        let says = |this: &mut Shell, _: &mut Window, _: &mut Context<Shell>| {
            this.read_aloud(&words::COLUMN_FIXED.text());
        };
        self.pressable(name, Role::Button, label, region, cx, says)
            .aria_description(words::COLUMN_FIXED.text())
            .p_0()
            .rounded(rems(0.5))
            .flex_none()
            .child(inside)
            .into_any_element()
    }

    pub(in super::super) fn menu_item(
        &self,
        name: SharedString,
        label: SharedString,
        why_not: Option<SharedString>,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> AnyElement {
        let colors = self.colors();
        let is_off = why_not.is_some();
        let inside = div()
            .px(rems(0.7))
            .py(rems(0.22))
            .rounded(rems(0.45))
            .hover(|d| d.bg(color(colors.hover)))
            .when(is_off, |d| d.text_color(color(colors.faint)))
            .child(label.clone())
            .children(why_not.clone().map(|why| {
                div()
                    .max_w(rems(20.))
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(why)
            }));
        let region = Some(Region::Popup);
        self.pressable(name, Role::MenuItem, label, region, cx, does)
            .child(inside)
            .p_0()
            .rounded(rems(0.5))
            .flex_none()
            .when_some(why_not, |d, why| switched_off(d).aria_description(why))
            .into_any_element()
    }

    /// Those there are, which of them are shown, and how wide they are. The command line is none of them (SM-REQ-406).
    fn columns_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.settings.columns();
        let faint = color(self.colors().faint);
        let snapshot = self.processes.table.snapshot();
        let cards = snapshot.map_or(&[][..], |s| &s.cards);
        let kind = |n: u8| {
            let is_separate = cards.get(usize::from(n))?.is_separate?;
            Some(match is_separate {
                true => words::CARD_SEPARATE.text(),
                false => words::CARD_BUILT_IN.text(),
            })
        };
        let mut lines = Vec::new();
        for (n, field) in COLUMNS.iter().copied().enumerate() {
            // One card by itself is what all are.
            if matches!(field, Field::OfCard(n) if cards.len() < 2 || usize::from(n) >= cards.len())
            {
                continue;
            }
            let title = match field {
                Field::Name => Some(words::COLUMNS_USUAL),
                Field::Cards => Some(words::COLUMNS_CARDS),
                Field::Title => Some(words::COLUMNS_MORE),
                _ => None,
            };
            lines.extend(title.map(|title| {
                div()
                    .px(rems(0.6))
                    .pt(rems(0.35))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(faint)
                    .child(title.text())
                    .into_any_element()
            }));
            let name = field.title().text();
            let width = format!("{:.0}", self.width_now(field, window));
            let label = words::COLUMN_WIDTH.with(&[&field.name().text(), &width]);
            let id = format!("{OF_COLUMN}{}", field.key());
            let is_shown = shown.contains(&field);
            let beside = match field {
                Field::Traffic => Some(words::COLUMN_ABOUT.text()),
                Field::OfCard(n) => kind(n),
                _ => None,
            };
            // The first is always there: only its width can be changed.
            let line = match field {
                Field::Name => self.fixed_line(id.into(), (name, label), cx),
                _ => self.menu_check(id.into(), (name, label), is_shown, beside, cx, {
                    move |this, _, cx| {
                        this.show_by([(COLUMN + n - 1, usize::from(is_shown))], cx);
                    }
                }),
            };
            lines.push(line);
        }
        let back = self.menu_item(
            "columns-back".into(),
            words::COLUMNS_BACK.text(),
            None,
            cx,
            |this, window, cx| this.widths_back(window, cx),
        );
        self.popup_box()
            .role(Role::Dialog)
            .aria_label(words::COLUMNS_CHOOSE.text())
            .aria_description(words::COLUMNS_CHOOSE_WHAT.text())
            .w(rems(15.))
            .max_w(relative(0.94))
            .max_h(window.viewport_size().height - px(16.))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let by = match e.keystroke.key.as_str() {
                    "left" => -1.,
                    "right" => 1.,
                    _ => return,
                };
                this.widen_focused(by, window, cx);
                cx.stop_propagation();
            }))
            .children(lines)
            .child(self.divider())
            .child(back)
            .child(
                div()
                    .px(rems(0.6))
                    .py(rems(0.3))
                    .text_xs()
                    .text_color(faint)
                    .child(words_of("columns-what", words::COLUMNS_CHOOSE_WHAT.text())),
            )
    }

    /// As wide as it is seen. That of the names depends on the window, too.
    fn width_now(&self, field: Field, window: &Window) -> f32 {
        match field {
            Field::Name => self.name_width(window),
            _ => self.processes.width(field),
        }
    }

    fn widen_focused(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        let at = at.as_ref().and_then(|at| at.strip_prefix(OF_COLUMN));
        let Some(field) = COLUMNS.iter().find(|f| Some(f.key()) == at) else {
            return;
        };
        let to = self.width_now(*field, window) + by;
        self.widen(*field, to, window, cx);
        let width = format!("{:.0}", self.width_now(*field, window));
        self.read_aloud(&words::COLUMN_WIDTH.with(&[&field.name().text(), &width]));
    }
}

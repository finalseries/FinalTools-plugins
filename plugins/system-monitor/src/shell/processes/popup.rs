//! What comes over the page until something in it is chosen: what can be done with a row, which columns there are, and what
//! became of each process that was to be ended. Nothing here does anything to a process: [`super::ends`] asks first.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    anchored, deferred, div, point, px, relative, rems, AnyElement, Context, KeyDownEvent, Pixels,
    Point, Role, SharedString, Window,
};

use super::super::controls::{switched_off, Kind, Region};
use super::super::listed::on_pane;
use super::super::view::words_of;
use super::super::Shell;
use super::ends::{Kind as End, EACH};
use super::LIST;
use crate::processes::field::{Field, COLUMNS};
use crate::processes::table::{Key, Of};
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
    Columns,
    /// What became of each.
    Each,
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
                None => self.settings.columns(),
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
        self.open_popup(What::Columns, first.into(), window, cx);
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
            What::Columns => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.columns_view(cx))
                .into_any_element(),
            What::Each => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.each_view(window, cx))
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
            .p_1()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(color(colors.edge))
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
            let name = format!("menu-{}", items.len());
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
            .px_3()
            .py(rems(0.2))
            .rounded_md()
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
            .flex_none()
            .when_some(why_not, |d, why| switched_off(d).aria_description(why))
            .into_any_element()
    }

    /// Those there are, which of them are shown, and how wide they are. The command line is none of them (SM-REQ-406).
    fn columns_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.settings.columns();
        let columns = COLUMNS.iter().enumerate().map(|(n, field)| {
            let field = *field;
            let name = field.name().text();
            let width = format!("{:.0}", self.processes.width(field));
            let label = words::COLUMN_WIDTH.with(&[&name, &width]);
            let id = format!("{OF_COLUMN}{}", field.key());
            let region = Some(Region::Popup);
            if field == Field::Name {
                // Always there: only its width can be changed.
                let inside = div().px_3().py(rems(0.3)).child(label.clone());
                return self
                    .pressable(id.into(), Role::Button, label, region, cx, |_, _, _| ())
                    .child(inside)
                    .into_any_element();
            }
            let is_shown = shown.contains(&field);
            let kind = Kind::Check(is_shown);
            self.control(id, label, kind, region, cx, move |this, _, cx| {
                this.show_by([(COLUMN + n - 1, usize::from(is_shown))], cx);
            })
            .into_any_element()
        });
        let columns: Vec<_> = columns.collect();
        let back = self.button(
            "columns-back",
            words::WIDTHS_BACK.text(),
            Region::Popup,
            cx,
            |this, window, cx| this.widths_back(window, cx),
        );
        let close = self.button(
            "columns-close",
            words::CLOSE.text(),
            Region::Popup,
            cx,
            |this, window, cx| {
                this.close_popup(window, cx);
            },
        );
        let faint = color(self.colors().faint);
        self.popup_box()
            .role(Role::Dialog)
            .aria_label(words::COLUMNS_CHOOSE.text())
            .aria_description(words::COLUMNS_CHOOSE_WHAT.text())
            .p_3()
            .gap_1()
            .w(rems(24.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let by = match e.keystroke.key.as_str() {
                    "left" => -1.,
                    "right" => 1.,
                    _ => return,
                };
                this.widen_focused(by, window, cx);
                cx.stop_propagation();
            }))
            .child(self.heading("columns-title", words::COLUMNS_CHOOSE.text()))
            .child(
                div()
                    .text_xs()
                    .text_color(faint)
                    .child(words_of("columns-what", words::COLUMNS_CHOOSE_WHAT.text())),
            )
            .children(columns)
            .child(div().flex().flex_wrap().gap_1().child(back).child(close))
    }

    fn widen_focused(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.controls.get_mut().focused(window);
        let at = at.as_ref().and_then(|at| at.strip_prefix(OF_COLUMN));
        let Some(field) = COLUMNS.iter().find(|f| Some(f.key()) == at) else {
            return;
        };
        let to = self.processes.width(*field) + by;
        self.widen(*field, to, window, cx);
        let width = format!("{:.0}", self.processes.width(*field));
        self.read_aloud(&words::COLUMN_WIDTH.with(&[&field.name().text(), &width]));
    }
}

//! The list of what there is, with what each says now.

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{canvas, div, px, rems, AnyElement, Context, FontWeight, MouseButton, Role, Window};

use super::super::controls::Region;
use super::super::values::{full, named_quietly, spoken};
use super::super::view::words_of;
use super::super::{Down, End, Home, Shell, Up};
use crate::performance::items::Item;
use crate::performance::Entry;
use crate::processes::field::{members, Cell, Part};
use crate::theme::color;
use crate::words;

/// The list among the controls.
pub const ITEMS: &str = "performance-items";

/// What a row says in one line: states without their reasons, which are beside it and in what is chosen.
fn short(cell: &Cell) -> String {
    let part = |part: &Part| match part {
        Part::Small(text) | Part::Unseen(text) => text.to_string(),
        Part::Members(count) => members(*count).to_string(),
        Part::Own(text) => text.to_string(),
        Part::State(state) => state.text().to_string(),
        Part::Missing(count) => words::BESIDE
            .with(&[&words::MISSING_SHORT.with(&[&count.to_string()])])
            .to_string(),
        Part::Outside(of) => of.within(),
    };
    cell.iter().map(part).collect()
}

impl Shell {
    pub(super) fn items_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let is_split = self.is_split(window);
        let row = Some(self.performance.row.clone());
        let handle = self
            .controls
            .borrow_mut()
            .part(ITEMS, Region::Items, row, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Items)));
        let is_focused = handle.is_focused(window);
        let model = &self.performance.model;
        let rows = model.rows(self.performance.with_virtual);
        let count = rows.iter().filter(|r| matches!(r, Entry::Item(_))).count();
        let mut place = 0;
        let rows = rows.into_iter().map(|row| match row {
            Entry::Class(class) => div()
                .flex_none()
                .px_2()
                .pt_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(colors.faint))
                .child(words_of(format!("class-{class:?}"), class.name().text()))
                .into_any_element(),
            Entry::Note(class, text) => div()
                .flex_none()
                .px_2()
                .py_1()
                .text_color(color(colors.faint))
                .child(words_of(format!("note-{class:?}"), text))
                .into_any_element(),
            Entry::Virtual(count) => {
                let is_open = self.performance.with_virtual;
                let label = words::VIRTUAL_COUNT.with(&[&count.to_string()]);
                let sign = if is_open { "\u{25be} " } else { "\u{25b8} " };
                let shown = format!("{sign}{label}").into();
                let button = self.button("performance-virtual", shown, Region::Items, cx, {
                    |this, _, cx| this.show_or_hide_virtual(cx)
                });
                // To a screen reader this is something that is opened, and not pressed.
                let open = |is: bool| {
                    cx.listener(move |this, _: &(), _, cx| {
                        let is_reached = this.is_reached(Some(Region::Items));
                        if is_reached && this.performance.with_virtual != is {
                            this.show_or_hide_virtual(cx);
                        }
                    })
                };
                let (expand, collapse) = (open(true), open(false));
                let button = button
                    .aria_label(label)
                    .aria_expanded(is_open)
                    .on_a11y_action(Action::Expand, move |_, w, cx| expand(&(), w, cx))
                    .on_a11y_action(Action::Collapse, move |_, w, cx| collapse(&(), w, cx));
                div()
                    .flex_none()
                    .flex()
                    .py_1()
                    .child(button)
                    .into_any_element()
            }
            Entry::Item(id) => {
                let Some(item) = model.get(id) else {
                    return div().into_any_element();
                };
                let row = self.item_view(place, item, is_focused, cx);
                place += 1;
                row
            }
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id(ITEMS)
            .role(Role::ListBox)
            .aria_label(words::ITEMS.text())
            .aria_size_of_set(count)
            .track_focus(&handle)
            .map(|d| match is_split {
                true => d.w(rems(17.)).h_full().border_r_1(),
                // What is chosen stays in sight below it.
                false => d.w_full().max_h(rems(13.)).border_1().rounded_md(),
            })
            .flex_none()
            .p_1()
            .border_color(color(colors.line))
            .bg(color(colors.card))
            .overflow_y_scroll()
            .track_scroll(&self.performance.list)
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &Down, w, cx| this.go_to_item(|n| n + 1, w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| {
                this.go_to_item(|n| n.saturating_sub(1), w, cx);
            }))
            .on_action(cx.listener(|this, _: &Home, w, cx| this.go_to_item(|_| 0, w, cx)))
            .on_action(cx.listener(|this, _: &End, w, cx| {
                this.go_to_item(|_| usize::MAX, w, cx);
            }))
            .children(rows)
            .into_any_element()
    }

    fn item_view(
        &self,
        place: usize,
        item: &Item,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = item.id;
        let is_chosen = self.chosen_item().is_some_and(|i| i.id == id);
        let colors = match is_chosen {
            true => self.colors().of_chosen(),
            false => self.colors(),
        };
        let title = self.performance.model.title(item);
        let said = format!(
            "{}{}{}",
            spoken(&title),
            words::AND.text(),
            spoken(&item.main)
        );
        let come_to = cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Items)) {
                this.focus_on(ITEMS, window, cx);
                this.choose_item(id, window, cx);
            }
        });
        let press = cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Items)) {
                this.choose_item(id, window, cx);
            }
        });
        let all = self.colors();
        // All of the name, and why there is no value.
        let tip = {
            let (title, main) = (title.clone(), item.main.clone());
            self.tip(move || {
                let title = full(&title, all).font_weight(FontWeight::SEMIBOLD);
                div()
                    .child(title)
                    .child(full(&main, all))
                    .into_any_element()
            })
        };
        let mark = is_chosen.then(|| {
            let row = self.performance.row.clone();
            let mark = canvas(move |bounds, _, _| row.set(bounds), |_, _, _, _| ());
            mark.absolute().inset_0()
        });
        let option = div().id(("item", id)).role(Role::ListBoxOption);
        named_quietly(option, said)
            .aria_position_in_set(place)
            .aria_selected(is_chosen)
            .when(is_chosen, |d| d.aria_active_descendant())
            .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
            .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.focus_on(ITEMS, window, cx);
                    this.choose_item(id, window, cx);
                }),
            )
            .tooltip(tip)
            .relative()
            .flex_none()
            .w_full()
            .px_2()
            .py(rems(0.2))
            .rounded_md()
            .border_2()
            .border_color(match is_chosen && is_focused {
                true => color(colors.focus),
                false => gpui::transparent_black(),
            })
            .text_color(color(colors.text))
            .map(|d| match is_chosen {
                true => d.bg(color(colors.chosen)),
                false => d.hover(|d| d.bg(color(colors.hover))),
            })
            .children(mark)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .min_h(px(1.))
                    .when(is_chosen, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .map(|d| match item.name {
                        Some(_) => d.children(self.in_line(&title, true, colors)),
                        None => d.child(short(&title)),
                    }),
            )
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .truncate()
                    .child(short(&item.main)),
            )
            .into_any_element()
    }
}

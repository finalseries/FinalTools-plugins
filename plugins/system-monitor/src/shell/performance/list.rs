//! The list of what there is, with what each says now.

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, rems, AnyElement, Context, FontWeight, MouseButton, Role, SharedString, Window,
};

use super::super::controls::Region;
use super::super::values::{full, named_quietly, spoken};
use super::super::view::words_of;
use super::super::{Down, End, Home, Shell, Up};
use super::curves::{of_class, small, Look};
use crate::performance::items::{Item, Key};
use crate::performance::series::together;
use crate::performance::{Axis, Entry, View};
use crate::processes::field::{members, Cell, Part};
use crate::theme::{color, Palette};
use crate::words;

/// The list among the controls.
pub const ITEMS: &str = "performance-items";

/// How wide it is beside what is chosen, where there is much room and where there is little.
pub const WIDTH: [f32; 2] = [17., 13.5];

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
        let is_wide = window.viewport_size().width / window.rem_size() >= super::WIDE;
        let model = self.performance.seen();
        let rows = model.rows(self.performance.with_virtual);
        let count = rows.iter().filter(|r| matches!(r, Entry::Item(_))).count();
        let mut place = 0;
        let rows = rows.into_iter().map(|row| match row {
            // Each item says itself what it is. Where there is none, that is said of the class.
            Entry::Class(_) => div().into_any_element(),
            Entry::Note(class, text) => div()
                .flex_none()
                .px(rems(0.625))
                .py(rems(0.4))
                .text_color(color(colors.faint))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(words_of(format!("class-{class:?}"), class.name().text())),
                )
                .child(
                    div()
                        .text_xs()
                        .child(words_of(format!("note-{class:?}"), text)),
                )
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
                    .px(rems(0.4))
                    .py_1()
                    .child(button)
                    .into_any_element()
            }
            Entry::Item(id) => {
                let Some(item) = model.get(id) else {
                    return div().into_any_element();
                };
                let row = self.item_view(place, item, is_focused, is_wide, cx);
                place += 1;
                row
            }
        });
        let rows: Vec<_> = rows.collect();
        self.ground()
            .id(ITEMS)
            .role(Role::ListBox)
            .aria_label(words::ITEMS.text())
            .aria_size_of_set(count)
            .track_focus(&handle)
            .map(|d| match (is_split, is_wide) {
                (true, true) => d.w(rems(WIDTH[0])).h_full(),
                (true, false) => d.w(rems(WIDTH[1])).h_full(),
                // What is chosen stays in sight below it.
                _ => d.w_full().max_h(rems(13.)),
            })
            .flex_none()
            .p(rems(0.375))
            .gap(rems(0.06))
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
        is_wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = item.id;
        let is_chosen = self.chosen_item().is_some_and(|i| i.id == id);
        let all = self.colors();
        let colors = match is_chosen {
            true => all.of_chosen(),
            false => all,
        };
        let face = &item.face;
        let mut said = vec![spoken(&face.title)];
        said.extend(face.side.as_ref().map(ToString::to_string));
        said.extend(
            [&face.model, &item.main]
                .into_iter()
                .filter(|c| !c.is_empty())
                .map(spoken),
        );
        let said = said.join(&words::AND.text());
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
        // Why there is no value: in the row there is no room for that.
        let has_why = item.main.iter().any(|part| matches!(part, Part::State(_)));
        let tip = has_why.then(|| {
            let main = item.main.clone();
            self.tip(move || full(&main, all).into_any_element())
        });
        let mark = is_chosen.then(|| {
            let row = self.performance.row.clone();
            let mark = canvas(move |bounds, _, _| row.set(bounds), |_, _, _, _| ());
            mark.absolute().inset_0()
        });
        let side = face.side.clone().map(|side: SharedString| {
            div()
                .flex_none()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(colors.faint))
                .child(side)
        });
        let title = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(rems(0.35))
            .font_weight(FontWeight::SEMIBOLD)
            .child(full(&face.title, colors))
            .children(side);
        // The name its maker gave it is never cut short: it says which one it is.
        let model = (!face.model.is_empty()).then(|| {
            full(&face.model, colors)
                .text_xs()
                .text_color(color(colors.faint))
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .line_height(rems(1.08))
            .child(title)
            .children(model)
            .child(self.values_view(&item.main));
        let curve = (item.key != Key::Battery).then(|| {
            let (wide, high) = if is_wide { (5.5, 3.) } else { (3.6, 2.5) };
            self.small_curve(item, is_chosen, colors)
                .w(rems(wide))
                .h(rems(high))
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
            .when_some(tip, |d, tip| d.tooltip(tip))
            .relative()
            .flex_none()
            .w_full()
            .px(rems(0.5))
            .py(rems(0.4))
            .rounded(rems(0.6))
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
            .flex()
            .items_center()
            .gap(rems(0.6))
            .child(words)
            .children(curve)
            .into_any_element()
    }

    /// The values of a row. A number is never parted from what it is counted in.
    fn values_view(&self, main: &Cell) -> gpui::Div {
        let text = short(main);
        let dot = words::DOT.text();
        let space = words::SPACE.text();
        let parts: Vec<_> = text.split(&*dot).collect();
        let count = parts.len();
        let parts = parts.into_iter().enumerate().flat_map(|(n, part)| {
            let sign = if n + 1 < count { dot.trim_end() } else { "" };
            let mut parts: Vec<_> = part.split(&*space).map(str::to_owned).collect();
            if let Some(last) = parts.last_mut() {
                last.push_str(sign);
            }
            parts
        });
        let parts = parts.map(|part| div().whitespace_nowrap().child(part));
        let row = div().text_xs().flex().flex_wrap().gap_x(rems(0.2));
        row.children(parts.collect::<Vec<_>>())
    }

    /// How that went, as long as the curves beside it are. Of a network it is both directions together.
    fn small_curve(&self, item: &Item, is_chosen: bool, colors: Palette) -> gpui::Div {
        let model = self.performance.seen();
        let range = self.range();
        let chart = model.charts(item, View::Whole).into_iter().next();
        let lines = chart.map_or(Vec::new(), |chart| chart.lines);
        let mut lines = lines
            .iter()
            .map(|(line, _)| model.stretches(item, *line, range));
        let mut of = lines.next().unwrap_or_default();
        let is_network = matches!(item.key, Key::Total | Key::Network(..));
        if let Some(other) = lines.next().filter(|_| is_network) {
            of = together(of, &other);
        }
        let most = of.iter().filter_map(|s| s.what.ok()).map(|v| v.value);
        let top = match is_network {
            true => Axis::Rate.top(most.fold(0., f64::max)),
            false => 1.,
        };
        let own = match is_chosen {
            true => color(colors.on_chosen),
            false => color(of_class(item.class(), colors.of)),
        };
        let look = Look {
            shade: own,
            is_filled: true,
            gap: Some(color(colors.edge)),
        };
        div()
            .flex_none()
            .overflow_hidden()
            .rounded(rems(0.44))
            .border_1()
            .border_color(match colors.contrast {
                true => color(colors.edge),
                false => own.opacity(0.4),
            })
            .when(!colors.contrast, |d| d.bg(own.opacity(0.07)))
            .child(small(of, range, model.at(), top, look))
    }
}

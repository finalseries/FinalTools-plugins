//! The page of the computer as a whole (06): what is chosen, what is looked at in the curves, and what the person does there.
//! What there is to be shown is in [`crate::performance`]; [`list`], [`details`] and [`curves`] draw it.

pub(super) mod curves;
mod details;
mod list;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Bounds, Context, Pixels, ScrollHandle, SharedString, Window};

use super::controls::Region;
use super::{Page, Shell};
use crate::performance::items::Item;
use crate::performance::{Entry, Model, RANGES};
use crate::processes::copy;
use crate::settings::{EACH, RANGE};
use crate::words;
use curves::Probe;
use list::ITEMS;

/// From this width on, in lengths of the text, what is chosen is beside the list and not below it.
const WIDE: f32 = 62.;

#[derive(Default)]
pub struct Performance {
    pub model: Model,
    /// Whether the interfaces that are no hardware are shown. It is not kept (SM-REQ-629).
    with_virtual: bool,
    /// Which of the logical processors the keyboard is at.
    seat: usize,
    /// What is looked at in a curve.
    probe: Option<Probe>,
    list: ScrollHandle,
    /// The keyboard has gone to another row or curve, which is to be in sight.
    moved: Cell<bool>,
    row: Rc<Cell<Bounds<Pixels>>>,
    curve: Rc<Cell<Bounds<Pixels>>>,
    /// The last word on what was done here.
    pub word: SharedString,
}

impl Shell {
    fn range(&self) -> Duration {
        RANGES[self.settings.value(RANGE)]
    }

    fn is_each(&self) -> bool {
        self.settings.value(EACH) == 1
    }

    /// Whether the list stays where it is while the rest is scrolled.
    pub(super) fn is_split(&self, window: &Window) -> bool {
        self.page == Page::Performance
            && !self.broken.contains(&self.page)
            && window.viewport_size().width / window.rem_size() >= WIDE
    }

    pub(super) fn performance_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let list = self.items_view(window, cx);
        let details = self.details_view(window, cx);
        if self.is_split(window) {
            return div()
                .size_full()
                .flex()
                .child(list)
                .child(
                    div()
                        .id("performance-details")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.page_scroll)
                        .p_4()
                        .child(div().max_w(rems(56.)).child(details)),
                )
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(list)
            .child(details)
            .into_any_element()
    }

    /// Puts together what is shown until the next time.
    pub(super) fn show_computer(&mut self, now: Instant, cx: &mut Context<Self>) {
        let range = self.range();
        let performance = &mut self.performance;
        if let Some(hub) = &self.reader.hub {
            performance.model.look(hub, now);
        }
        // What was looked at has gone out at the left.
        let start = performance.model.at().checked_sub(range);
        let is_past = |probe: &Probe| probe.is_before(start);
        if performance.probe.as_ref().is_some_and(is_past) {
            performance.probe = None;
        }
        if let Some(name) = performance.model.take_told() {
            self.read_news(&words::DEVICE_GONE_SAID.with(&[&name]));
        }
        cx.notify();
    }

    /// The curve begins with nothing that was looked at in the other.
    fn show_curves_by(&mut self, item: usize, choice: usize, cx: &mut Context<Self>) {
        self.performance.probe = None;
        self.show_by([(item, choice)], cx);
    }

    fn choose_item(&mut self, id: u32, window: &Window, cx: &mut Context<Self>) {
        let is_split = self.is_split(window);
        let performance = &mut self.performance;
        if performance.model.choose(id) {
            performance.probe = None;
            performance.seat = 0;
            performance.word = SharedString::default();
            if is_split {
                self.page_scroll.set_offset(gpui::Point::default());
            }
        }
        self.performance.moved.set(true);
        cx.notify();
    }

    /// To another item, by where it is among all that can be chosen.
    fn go_to_item(
        &mut self,
        to: impl FnOnce(usize) -> usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let model = &self.performance.model;
        let rows = model.rows(self.performance.with_virtual);
        let ids: Vec<u32> = rows
            .iter()
            .filter_map(|row| match row {
                Entry::Item(id) => Some(*id),
                _ => None,
            })
            .collect();
        let at = model.chosen().map(|i| i.id);
        let at = ids.iter().position(|id| Some(*id) == at).unwrap_or(0);
        if let Some(id) = ids.get(to(at).min(ids.len().saturating_sub(1))) {
            self.choose_item(*id, window, cx);
        }
    }

    fn show_or_hide_virtual(&mut self, cx: &mut Context<Self>) {
        self.performance.with_virtual = !self.performance.with_virtual;
        cx.notify();
    }

    fn chosen_item(&self) -> Option<&Item> {
        self.performance.model.chosen()
    }

    /// All that is said of what is chosen (SM-REQ-635).
    pub(super) fn copy_item(&mut self) {
        let model = &self.performance.model;
        let Some(item) = model.chosen() else { return };
        let lines = model.copied(item, self.range(), self.is_each());
        self.copy(move |names| copy::lines(&lines, names));
    }

    /// Where the row or curve is that the keyboard has just gone to, if it is another.
    pub(super) fn place_to_show(&self, at: &str) -> Option<(Region, Bounds<Pixels>)> {
        match at {
            ITEMS => Some((Region::Items, self.performance.row.get())),
            curves::CURVES => Some((Region::Page, self.performance.curve.get())),
            _ => None,
        }
    }

    pub(super) fn has_moved(&self) -> bool {
        self.performance.moved.take()
    }

    pub(super) fn items_scroll(&self) -> &ScrollHandle {
        &self.performance.list
    }

    /// Escape: what was looked at in a curve is not shown any more (SM-REQ-625).
    pub(super) fn leave_curve(&mut self, cx: &mut Context<Self>) {
        self.performance.probe = None;
        cx.notify();
    }
}

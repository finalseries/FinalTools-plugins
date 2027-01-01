//! The page of the computer as a whole (06): what is chosen, what is looked at in the curves, and what the person does there.
//! What there is to be shown is in [`crate::performance`]; [`list`], [`details`] and [`curves`] draw it.

pub(super) mod curves;
mod details;
mod list;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Bounds, Context, Pixels, ScrollHandle, Window};

use super::controls::Region;
use super::processes::time_of;
use super::saying::Saying;
use super::view::PAGE;
use super::{Page, Shell};
use crate::performance::items::{Item, Key};
use crate::performance::{Entry, Model, View, RANGES};
use crate::processes::field::Field;
use crate::processes::{copy, Snapshot};
use crate::settings::{EACH, RANGE};
use crate::words;
use curves::Probe;
use list::ITEMS;

/// From this width on, in lengths of the text, what is chosen is beside the list and not below it.
const SPLIT: f32 = 38.;
/// And from this on there is room for more round everything.
const WIDE: f32 = 58.;

#[derive(Default)]
pub struct Performance {
    pub model: Model,
    /// What it was when the person stopped it, and the time then. What is read is still taken down in `model`.
    stopped: Option<(Box<Model>, i64)>,
    /// Which curves of a card are shown. It begins with the busiest engine each time.
    engines: View,
    /// What the programs do, for those that do the most of what is chosen.
    programs: Option<Arc<Snapshot>>,
    /// How the numbers come about is told below them.
    is_explained: bool,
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
    pub word: Saying,
}

impl Performance {
    /// What is on the page.
    pub fn seen(&self) -> &Model {
        self.stopped.as_ref().map_or(&self.model, |(of, _)| of)
    }

    /// Whether it is another.
    fn choose(&mut self, id: u32) -> bool {
        let is_other = self.model.choose(id);
        let stopped = self.stopped.as_mut().map(|(of, _)| of.choose(id));
        stopped.unwrap_or(is_other)
    }

    /// Whether programs do anything with what is chosen, and that goes on.
    pub fn has_programs(&self) -> bool {
        let is_battery = |i: &Item| i.key == Key::Battery;
        self.stopped.is_none() && !self.model.chosen().is_some_and(is_battery)
    }

    /// Nobody looks at them any more.
    pub fn forget_programs(&mut self) {
        self.programs = None;
    }
}

impl Shell {
    fn range(&self) -> Duration {
        RANGES[self.settings.value(RANGE)]
    }

    fn is_each(&self) -> bool {
        self.settings.value(EACH) == 1
    }

    fn view(&self) -> View {
        match self.chosen_item().map(|i| &i.key) {
            Some(Key::Processors) if self.is_each() => View::Each,
            Some(Key::Card(_)) => self.performance.engines,
            _ => View::Whole,
        }
    }

    /// Whether the list stays where it is while the rest is scrolled.
    pub(super) fn is_split(&self, window: &Window) -> bool {
        matches!(self.page, Page::Performance | Page::Overview)
            && !self.broken.contains(&self.page)
            && window.viewport_size().width / window.rem_size() >= SPLIT
    }

    /// How wide what is chosen can be, in lengths of the text.
    fn room_for_details(&self, window: &Window) -> f32 {
        let wide = window.viewport_size().width / window.rem_size() - 2. * PAGE;
        match (self.is_split(window), wide + 2. * PAGE >= WIDE) {
            (true, true) => wide - list::WIDTH[0] - 0.75 - 2.8,
            (true, false) => wide - list::WIDTH[1] - 0.625 - 2.,
            _ => wide - 2.,
        }
    }

    pub(super) fn performance_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let list = self.items_view(window, cx);
        let details = self.details_view(window, cx);
        if self.is_split(window) {
            let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
            let (beside, above) = if is_wide { (1.4, 1.1) } else { (1., 0.875) };
            return div()
                .size_full()
                .px(rems(PAGE))
                .pb_4()
                .flex()
                .gap(rems(if is_wide { 0.75 } else { 0.625 }))
                .child(list)
                .child(
                    self.ground()
                        .id("performance-details")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.page_scroll)
                        .px(rems(beside))
                        .py(rems(above))
                        .child(details),
                )
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(list)
            .child(self.ground().p_4().child(details))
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
        let start = performance.seen().at().checked_sub(range);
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
        if performance.choose(id) {
            performance.probe = None;
            performance.engines = View::Whole;
            performance.seat = 0;
            performance.word = Saying::default();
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
        let model = self.performance.seen();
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
        self.performance.seen().chosen()
    }

    /// It stays as it is until the person has it go on. Nothing is missing in the curves then.
    fn stop_or_go_on(&mut self, cx: &mut Context<Self>) {
        let performance = &mut self.performance;
        performance.stopped = match performance.stopped {
            Some(_) => None,
            None => Some((Box::new(performance.model.clone()), crate::time::now())),
        };
        performance.probe = None;
        let word = match &performance.stopped {
            Some((_, at)) => words::PERFORMANCE_PAUSED.with(&[&time_of(*at)]),
            None => words::RESUMED.text(),
        };
        self.read_aloud(&word);
        cx.notify();
    }

    fn show_engines(&mut self, view: View, cx: &mut Context<Self>) {
        self.performance.engines = view;
        self.performance.probe = None;
        self.performance.seat = 0;
        cx.notify();
    }

    fn explain_or_not(&mut self, cx: &mut Context<Self>) {
        self.performance.is_explained = !self.performance.is_explained;
        cx.notify();
    }

    /// Takes in what the programs do now.
    pub(super) fn show_programs(&mut self, now: Instant) {
        let Some(hub) = &self.reader.hub else { return };
        if self.performance.stopped.is_none() {
            self.performance.programs = Snapshot::read(hub, now).value().map(Arc::new);
        }
    }

    /// The programs with those first that do the most of it.
    fn go_to_those_with_most(&mut self, of: Field, window: &mut Window, cx: &mut Context<Self>) {
        self.order_by(of, cx);
        self.go(Page::Processes, window, cx);
    }

    /// All that is said of what is chosen (SM-REQ-635).
    pub(super) fn copy_item(&mut self) {
        let model = self.performance.seen();
        let Some(item) = model.chosen() else { return };
        let lines = model.copied(item, self.range(), self.view());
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

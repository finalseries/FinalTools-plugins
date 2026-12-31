//! How the page of the history is drawn, and what of it is on the page of the settings.

use std::collections::HashMap;
use std::ops::Range;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, rems, uniform_list, AnyElement, Context, FontWeight, MouseButton, Role,
    SharedString, Window,
};

use super::super::controls::{Kind as Look, Region};
use super::super::values::{named_quietly, spoken};
use super::super::view::words_of;
use super::super::{Down, End, Home, Notice, Page, Shell, Up};
use super::{Busier, Move, PARTS};
use crate::history::said::{self, size};
use crate::history::shelf::Waits;
use crate::history::talk::{Place, Stop};
use crate::history::track::{Spot, SPANS};
use crate::history::{Key, FOLDER};
use crate::originals::KEPT;
use crate::settings::{HISTORY, ITEMS, KEEP, MINUTES};
use crate::shell::Does;
use crate::theme::color;
use crate::words::{self, Word};

const SPAN_NAMES: [Word; SPANS.len()] = [
    words::SPAN_HOUR,
    words::SPAN_DAY,
    words::SPAN_WEEK,
    words::SPAN_ALL,
];

/// From this width on, in lengths of the text, what is shown of an item is beside the list of them.
const WIDE: f32 = 54.;
/// So high is a row of the list of parts, in lengths of the text.
const ROW: f32 = 1.75;
/// The same where there is no room for its text in one line.
const TWO: f32 = 3.5;
/// So many of them are to be seen at once.
const ROWS: f32 = 8.;

/// Why nothing is recorded, as part of a sentence.
fn stop_text(of: Stop) -> SharedString {
    match of {
        Stop::Off => words::STOP_OFF.text(),
        Stop::Settings => words::STOP_SETTINGS.text(),
        Stop::Locked => words::STOP_LOCKED.text(),
        Stop::Full => words::STOP_FULL.text(),
        Stop::Busy(why) => words::STOP_BUSY.with(&[&why.why()]),
        Stop::Failed(why) => words::STOP_FAILED.with(&[&why.why()]),
    }
}

impl Shell {
    /// What is wrong with it, wherever the person is (SM-REQ-1042).
    pub(in super::super) fn notice_of_history(&self) -> Option<Notice> {
        let now = self.history.now.as_ref()?;
        let (key, text) = match now.stop? {
            Stop::Locked => ("history-locked", words::HISTORY_LOCKED_NOTICE.text()),
            stop @ (Stop::Full | Stop::Failed(_) | Stop::Busy(_)) => {
                let text = words::HISTORY_STOPPED_NOTICE.with(&[&stop_text(stop)]);
                ("history-stopped", text)
            }
            Stop::Off | Stop::Settings => return None,
        };
        let is_here = self.page == Page::History;
        let does = match is_here {
            true => vec![Does::Dismiss],
            false => vec![Does::History, Does::Dismiss],
        };
        Some(Notice { key, text, does })
    }

    /// For who reports a mistake: how much there is, and whether it goes on. Nothing of what is in it (SM-REQ-1044).
    pub(in super::super) fn info_of_history(&self) -> Option<SharedString> {
        let now = self.history.now.as_ref()?;
        let (count, bytes) = now.all.map_or((0, 0), |a| (a.count(), a.bytes));
        let state = match now.stop {
            None => words::RECORDS.text(),
            Some(stop) => words::RECORDS_NOT.with(&[&stop_text(stop)]),
        };
        Some(words::INFO_HISTORY.with(&[&count.to_string(), &size(bytes), &state]))
    }

    /// How it is with the recording, in words.
    fn history_words(&self) -> Vec<SharedString> {
        let Some(now) = &self.history.now else {
            return vec![words::HISTORY_READING.text()];
        };
        let mut all = vec![match (now.stop, now.waiting) {
            (Some(stop), _) => words::RECORDS_NOT.with(&[&stop_text(stop)]),
            (None, 0) => words::RECORDS.text(),
            (None, waiting) => words::RECORDS_WAIT.with(&[&waiting.to_string()]),
        }];
        match (now.place, now.all) {
            (Place::Unread, _) => all.push(words::HISTORY_READING.text()),
            (Place::Busy(why), _) => {
                // It is said only once.
                if !matches!(now.stop, Some(Stop::Busy(_))) {
                    all.push(words::HISTORY_BUSY.with(&[&why.why()]));
                }
            }
            (Place::Broken, _) => all.push(words::HISTORY_BROKEN.text()),
            (Place::Newer, _) => all.push(words::HISTORY_NEWER.text()),
            (Place::Ready, None) => {
                all.push(words::HISTORY_NONE.text());
                if now.stop.is_none() {
                    all.push(words::HISTORY_FIRST_SOON.text());
                }
            }
            (Place::Ready, Some(is)) => {
                let [from, to, long, large] = said::stretch(&is);
                all.push(words::HISTORY_IS.with(&[&from, &to, &long, &large]));
                if now.stop == Some(Stop::Off) {
                    all.push(words::HISTORY_STAYS.with(&[&long]));
                }
                if now.weighed.is_short && now.weighed.waits.is_none() {
                    all.push(words::HISTORY_SHORT.with(&[&long]));
                }
            }
        }
        let plan = self.settings.plan();
        if plan.on == Some(true) && plan.keep.is_none() && !self.settings.is_locked() {
            all.push(words::KEEP_SUBSTITUTE.text());
        }
        all
    }

    /// The same on both pages: how it is, what waits for the person, and what they can do. `on` sets the controls of one
    /// apart from those of the other.
    fn history_state(&self, on: &'static str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let to_settings = |cx: &mut Context<Self>| {
            let does = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.go_to_history_settings(window, cx);
            };
            let label = words::HISTORY_TO_SETTINGS.text();
            (self.page == Page::History)
                .then(|| self.button("history-settings", label, Region::Page, cx, does))
        };
        let named = |name: &str| SharedString::from(format!("{on}-{name}"));
        let line = |n: usize, text: SharedString| {
            div()
                .child(words_of(named(&format!("state-{n}")), text))
                .max_w(rems(44.))
                .into_any_element()
        };
        let history = &self.history;
        if history.waits {
            let wake = self.button(
                named("wake"),
                words::HISTORY_WAKE.text(),
                Region::Page,
                cx,
                |this, _, cx| this.wake_for_history(cx),
            );
            return vec![
                line(0, words::HISTORY_ASLEEP.text()),
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(wake)
                    .children(to_settings(cx))
                    .into_any_element(),
            ];
        }
        let mut all: Vec<_> = self
            .history_words()
            .into_iter()
            .enumerate()
            .map(|(n, text)| line(n, text))
            .collect();
        let mut buttons = Vec::new();
        let Some(now) = &history.now else {
            all.extend(to_settings(cx).map(|b| div().flex().child(b).into_any_element()));
            return all;
        };
        if now.place.is_locked() {
            buttons.push(self.button(
                named("restart"),
                words::HISTORY_RESTART.text(),
                Region::Page,
                cx,
                |this, window, cx| this.restart_history(window, cx),
            ));
        }
        if let Some(waits) = now.weighed.waits {
            let text = match waits {
                Waits::Range => words::OVER_RANGE,
                Waits::Space => words::OVER_SPACE,
            };
            all.push(line(100, text.text()));
            let locked = self.settings.is_locked();
            let why = locked.then(|| words::OVER_SETTINGS_LOCKED.text());
            if let Some(why) = &why {
                all.push(line(101, why.clone()));
            }
            buttons.push(self.button_or_why(
                named("over"),
                words::OVER_LOOK.text(),
                why.clone(),
                Region::Page,
                cx,
                |this, _, _| this.look_at_what_is_over(),
            ));
            if waits == Waits::Range {
                let count = now.all.map_or(0, |a| a.count());
                let at = MINUTES[self.settings.value(KEEP)];
                let larger = |n: &usize| MINUTES[*n] > at;
                let fits = |n: &usize| larger(n) && u64::from(MINUTES[*n]) >= count;
                let all_of = 0..MINUTES.len();
                let to = all_of
                    .clone()
                    .find(fits)
                    .or_else(|| all_of.rev().find(larger));
                let is_none = to.is_none();
                let label = match to {
                    Some(n) => words::OVER_WIDEN.with(&[&ITEMS[KEEP].choices[n].name.text()]),
                    None => words::OVER_WIDEN_NONE.text(),
                };
                if is_none || to.is_some_and(|n| u64::from(MINUTES[n]) < count) {
                    all.push(line(102, words::OVER_LARGEST.text()));
                }
                let why = why.or_else(|| is_none.then(|| words::OVER_IS_LARGEST.text()));
                buttons.push(self.button_or_why(
                    named("widen"),
                    label,
                    why,
                    Region::Page,
                    cx,
                    move |this, _, cx| {
                        if let Some(to) = to {
                            this.choose_range(to, cx);
                        }
                    },
                ));
            }
        }
        let is_there = now.all.is_some() || now.waiting > 0 || now.place.is_locked();
        if is_there {
            let why = now.place.is_locked();
            let why = why.then(|| words::HISTORY_CLEAR_LOCKED.text());
            if let Some(why) = &why {
                all.push(line(103, why.clone()));
            }
            buttons.push(self.button_or_why(
                named("clear"),
                words::HISTORY_CLEAR.text(),
                why,
                Region::Page,
                cx,
                |this, _, _| {
                    let now = this.history.now.as_ref();
                    if now.is_some_and(|n| !n.place.is_locked()) {
                        this.clear_history();
                    }
                },
            ));
        }
        buttons.extend(to_settings(cx));
        if !buttons.is_empty() {
            let row = div().flex().flex_wrap().gap_1().children(buttons);
            all.push(row.into_any_element());
        }
        if !history.word.is_empty() {
            let word = words_of(named("word"), history.word.clone());
            let word = div().font_weight(FontWeight::SEMIBOLD).child(word);
            all.push(word.into_any_element());
        }
        all
    }

    /// On the page of the settings: `items` are the two of the settings.
    pub(in super::super) fn history_card(
        &self,
        items: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let place = format!(r"{}\{FOLDER}", self.shown_as);
        let state = self.history_state("settings-history", cx);
        let go = self.button(
            "history-go",
            words::HISTORY_GO.text(),
            Region::Page,
            cx,
            |this, window, cx| this.go(Page::History, window, cx),
        );
        self.card()
            .child(self.heading("history-title", words::HISTORY_PAGE.text()))
            .children(items)
            .child(self.faint("history-where", words::HISTORY_WHERE.with(&[&place])))
            .children(state)
            .child(div().flex().child(go))
            .children(self.history_originals(cx))
    }

    /// Those that were put aside (SM-REQ-1040).
    fn history_originals(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = vec![
            self.heading("history-originals", words::HISTORY_ORIGINALS.text())
                .into_any_element(),
            self.faint(
                "history-originals-what",
                words::HISTORY_ORIGINALS_WHAT.text(),
            )
            .into_any_element(),
        ];
        let mut add = |name: String, text: SharedString| {
            all.push(div().child(words_of(name, text)).into_any_element());
        };
        let now = self.history.now.as_ref();
        let originals = match now.map(|n| &n.originals) {
            None => {
                add("history-original".into(), words::LOADING.text());
                return all;
            }
            Some(None) => {
                add("history-original".into(), words::UNAVAILABLE.text());
                return all;
            }
            Some(Some(originals)) if originals.is_empty() => {
                add("history-original".into(), words::KEPT_NONE.text());
                return all;
            }
            Some(Some(originals)) => originals,
        };
        for original in originals {
            let path = format!(r"{}\{KEPT}\{}", self.shown_as, original.name);
            let text = words::KEPT_IS.with(&[&path, &size(original.bytes)]);
            add(format!("history-original-{}", original.name), text);
        }
        let clear = self.button(
            "history-originals-clear",
            words::HISTORY_ORIGINALS_CLEAR.text(),
            Region::Page,
            cx,
            |this, window, cx| this.clear_history_originals(window, cx),
        );
        all.push(div().flex().child(clear).into_any_element());
        all
    }

    pub(in super::super) fn history_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let history = &self.history;
        let is_on = self.settings.plan().on == Some(true);
        let state = self
            .card()
            .child(self.heading("history-state", words::HISTORY.text()))
            .when(!is_on, |d| {
                d.child(self.faint("history-about", words::HISTORY_ABOUT.text()))
            })
            .children(self.history_state("history", cx));
        let page = div().flex().flex_col().gap_4().child(state);
        if history.waits {
            return page.into_any_element();
        }
        if let Some(why) = history.failed {
            let text = words::HISTORY_BUSY.with(&[&why.why()]);
            return page
                .child(self.card().child(words_of("history-failed", text)))
                .into_any_element();
        }
        if !history.is_read {
            let text = words_of("history-loading", words::HISTORY_READING.text());
            return page.child(self.card().child(text)).into_any_element();
        }
        if history.index.is_empty() {
            return page.into_any_element();
        }
        let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
        let items = self.history_items(is_wide, cx);
        let shown = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.history_curves(window, cx))
            .child(self.history_chosen());
        if !is_wide {
            let page = page.child(items).child(shown);
            return page.child(self.history_parts(false, cx)).into_any_element();
        }
        let items = div().flex_none().w(rems(18.)).child(items);
        let both = div().flex().items_start().gap_4();
        let both = both.child(items).child(shown.flex_1().min_w_0());
        // Its lines are too long to be beside anything.
        page.child(both)
            .child(self.history_parts(true, cx))
            .into_any_element()
    }

    /// The setting itself, where it is.
    fn go_to_history_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::Settings, window, cx);
        let name = match self.settings.is_locked() {
            // There is no control of the setting itself then.
            true => "history-go".to_owned(),
            false => format!("{}-{}", ITEMS[HISTORY].key, self.settings.value(HISTORY)),
        };
        let controls = self.controls.get_mut();
        controls.brings();
        let handle = controls.handle(name, cx);
        window.focus(&handle, cx);
    }

    /// One below the other when `is_list`, beside what is shown of the one that is chosen.
    fn history_items(&self, is_list: bool, cx: &mut Context<Self>) -> AnyElement {
        let history = &self.history;
        let items = &history.index.items;
        let labels: Vec<String> = items
            .iter()
            .map(|(key, name)| {
                let title = said::title(*key, name);
                title.iter().map(super::super::values::within).collect()
            })
            .collect();
        let count = items.len();
        let mut named: HashMap<&str, usize> = HashMap::new();
        let items = items.iter().zip(&labels).enumerate();
        let items = items.map(|(n, ((key, _), label))| {
            let key: Key = *key;
            // Two of one name are two.
            let same = named.entry(label).or_default();
            *same += 1;
            let label = match *same {
                1 => label.clone(),
                same => format!("{label} ({same})"),
            };
            let label = match self.is_item_there(key) {
                Some(word) => words::WITH_SHARE.with(&[&label, &word.text()]),
                None => label.into(),
            };
            let is_it = key == history.key;
            self.control(
                format!("history-item-{n}"),
                label,
                Look::Choice(is_it),
                Some(Region::Page),
                cx,
                move |this, _, cx| this.choose_history_item(key, cx),
            )
            .aria_position_in_set(n)
        });
        let items: Vec<_> = items.collect();
        self.card()
            .child(self.heading("history-items-title", words::HISTORY_ITEMS.text()))
            .child(
                div()
                    .id("history-items")
                    .role(Role::RadioGroup)
                    .aria_label(words::HISTORY_ITEMS.text())
                    .aria_size_of_set(count)
                    .flex()
                    .when(is_list, |d| d.flex_col())
                    .when(!is_list, |d| d.flex_wrap())
                    .gap_1()
                    .children(items),
            )
            .child(self.faint("history-names", words::HISTORY_NOT_ALL.text()))
            .into_any_element()
    }

    /// How long it is that is shown, and where.
    pub(super) fn history_moves(&self, cx: &mut Context<Self>) -> AnyElement {
        let history = &self.history;
        let spans = SPAN_NAMES.iter().enumerate().map(|(n, name)| {
            self.control(
                format!("history-span-{n}"),
                name.text(),
                Look::Choice(n == history.span),
                Some(Region::Page),
                cx,
                move |this, _, cx| this.choose_span(n, cx),
            )
            .aria_position_in_set(n)
        });
        let spans: Vec<_> = spans.collect();
        let spans = div()
            .id("history-spans")
            .role(Role::RadioGroup)
            .aria_label(words::SPAN.text())
            .aria_description(words::SPAN_WHAT.text())
            .aria_size_of_set(SPANS.len())
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_color(color(self.colors().faint))
                    .child(words::SPAN.text()),
            )
            .children(spans);
        let (first, last) = history.index.range();
        let shown = history.shown();
        let is_first = (shown.0 <= first).then(|| words::IS_EARLIEST.text());
        let is_last = (shown.1 >= last).then(|| words::IS_NEWEST.text());
        // It is there already, but would not go on with what comes.
        let follows = is_last.clone().filter(|_| history.end.is_none());
        let moves = [
            (
                "earliest",
                words::EARLIEST,
                is_first.clone(),
                Move::Earliest,
            ),
            ("earlier", words::GO_EARLIER, is_first, Move::Earlier),
            ("later", words::LATER, is_last, Move::Later),
            ("newest", words::NEWEST, follows, Move::Newest),
        ];
        let moves = moves.map(|(name, word, why, to)| {
            self.button_or_why(
                format!("history-{name}"),
                word.text(),
                why,
                Region::Page,
                cx,
                move |this, _, cx| this.move_history(to, cx),
            )
        });
        let copy = self.button(
            "history-copy",
            words::COPY_ITEM.text(),
            Region::Page,
            cx,
            |this, _, _| this.copy_history(),
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(spans)
            .child(div().flex().flex_wrap().gap_1().children(moves).child(copy))
            .into_any_element()
    }

    /// What is chosen, and what was busiest then (SM-REQ-1008, 1020).
    fn history_chosen(&self) -> AnyElement {
        let colors = self.colors();
        let card = self
            .card()
            .child(self.heading("history-chosen", words::HISTORY_CHOSEN.text()));
        let lines = self.spot_lines();
        if lines.is_empty() {
            let none = words_of("history-none-chosen", words::HISTORY_NOT_CHOSEN.text());
            return card.child(none).into_any_element();
        }
        let told = |name: String, cell: &crate::processes::field::Cell| {
            div()
                .id(SharedString::from(name))
                .role(Role::Label)
                .aria_value(spoken(cell))
                .child(self.in_full(cell))
        };
        let lines: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(n, cell)| {
                let line = told(format!("history-spot-{n}"), cell);
                line.when(n == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
            })
            .collect();
        let card = card.child(div().flex().flex_col().gap_1().children(lines));
        let Some(busiest) = self.busiest_lines() else {
            return card.into_any_element();
        };
        let card = card
            .child(self.heading("history-busiest", words::BUSIEST.text()))
            .child(self.faint("history-busiest-what", words::BUSIEST_WHAT.text()));
        let busiest = match busiest {
            Ok(all) => all,
            Err(why) => {
                return card
                    .child(words_of("history-no-busiest", why))
                    .into_any_element()
            }
        };
        let parts = busiest
            .into_iter()
            .enumerate()
            .map(|(n, (name, rows, uncounted))| {
                let is_none = rows.is_empty();
                let rows = rows.iter().enumerate();
                let rows: Vec<_> = rows
                    .map(|(row, one)| self.busy_row(format!("history-busy-{n}-{row}"), one))
                    .collect();
                let none = is_none.then(|| {
                    let word = words::BUSIEST_NONE.text();
                    words_of(format!("history-busy-{n}-none"), word)
                });
                let uncounted = (uncounted > 0).then(|| {
                    let word = words::BUSIEST_UNCOUNTED.with(&[&uncounted.to_string()]);
                    let word = words_of(format!("history-busy-{n}-uncounted"), word);
                    div().text_xs().text_color(color(colors.faint)).child(word)
                });
                let title = words_of(format!("history-busy-{n}"), name.text());
                div()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .children(rows)
                    .children(none)
                    .children(uncounted)
            });
        let parts: Vec<_> = parts.collect();
        let place = self.history.chosen.map(Spot::place);
        let boot = place.and_then(|p| self.history.index.time(p));
        let boot = boot.map(|t| {
            let began = said::second(crate::time::since_1970(t.boot));
            self.faint("history-boots", words::BUSY_BOOTS.with(&[&began]))
        });
        card.children(parts).children(boot).into_any_element()
    }

    fn busy_row(&self, name: String, one: &Busier) -> AnyElement {
        let first = div()
            .flex()
            .gap_4()
            .child(div().flex_1().min_w_0().child(self.in_full(&one.name)))
            .child(div().flex_none().child(one.used.clone()));
        let which = div()
            .text_xs()
            .text_color(color(self.colors().faint))
            .child(one.which.clone());
        div()
            .id(SharedString::from(name))
            .role(Role::Label)
            .aria_value(spoken(&one.said()))
            .py_0p5()
            .child(first)
            .child(which)
            .into_any_element()
    }

    /// Every part of what is shown, and every gap in it, one below the other: here all of it is told however little room
    /// the curves have (SM-REQ-1018).
    fn history_parts(&self, is_wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let history = &self.history;
        let Some(seen) = &history.seen else {
            return div().into_any_element();
        };
        let row = Some(history.row.clone());
        let handle = self
            .controls
            .borrow_mut()
            .part(PARTS, Region::Page, row, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let count = seen.track.pieces.len();
        let row_high = if is_wide { ROW } else { TWO };
        let rows = cx.processor(move |this: &mut Shell, range: Range<usize>, window, cx| {
            let handle = this.controls.borrow_mut().handle(PARTS, cx);
            let is_focused = handle.is_focused(window);
            range
                .filter_map(|n| this.history_part(n, row_high, is_focused, cx))
                .collect::<Vec<_>>()
        });
        let high = row_high * ROWS.min(count as f32) + 0.75;
        let list = uniform_list("history-part-rows", count, rows)
            .track_scroll(&history.parts)
            .size_full();
        self.card()
            .child(self.heading("history-parts-title", words::TIMELINE.text()))
            .child(self.faint("history-parts-what", words::TIMELINE_WHAT.text()))
            .child(
                div()
                    .id(PARTS)
                    .role(Role::ListBox)
                    .aria_label(words::TIMELINE.text())
                    .aria_size_of_set(count)
                    .track_focus(&handle)
                    .h(rems(high))
                    .p_1()
                    .rounded_md()
                    .border_2()
                    .border_color(color(colors.line))
                    .focus(|d| d.border_color(color(colors.focus)))
                    .on_action(cx.listener(|this, _: &Down, _, cx| {
                        this.step_part(|n| n + 1, cx);
                    }))
                    .on_action(cx.listener(|this, _: &Up, _, cx| {
                        this.step_part(|n| n.saturating_sub(1), cx);
                    }))
                    .on_action(cx.listener(|this, _: &Home, _, cx| this.step_part(|_| 0, cx)))
                    .on_action(cx.listener(|this, _: &End, _, cx| {
                        this.step_part(|_| usize::MAX, cx);
                    }))
                    .child(list),
            )
            .into_any_element()
    }

    fn history_part(
        &self,
        n: usize,
        high: f32,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let history = &self.history;
        let track = &history.seen.as_ref()?.track;
        let piece = *track.pieces.get(n)?;
        let is_at = history.chosen.and_then(|spot| track.row(spot)) == Some(n);
        let colors = match is_at {
            true => self.colors().of_chosen(),
            false => self.colors(),
        };
        let text = said::part(piece.what, piece.first, piece.count, &history.index);
        let is_minutes = matches!(piece.spot(), Spot::Minute(_));
        let come_to = cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.focus_on(PARTS, window, cx);
                this.choose_spot(piece.spot(), cx);
            }
        });
        let come_to = std::rc::Rc::new(come_to);
        let press = come_to.clone();
        let mark = is_at.then(|| {
            let row = history.row.clone();
            let mark = canvas(move |bounds, _, _| row.set(bounds), |_, _, _, _| ());
            mark.absolute().inset_0()
        });
        let option = div().id(("history-part", n)).role(Role::ListBoxOption);
        Some(
            named_quietly(option, text.to_string())
                .aria_position_in_set(n)
                .aria_selected(is_at)
                .when(is_at, |d| d.aria_active_descendant())
                .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
                .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.focus_on(PARTS, window, cx);
                        this.choose_spot(piece.spot(), cx);
                    }),
                )
                .relative()
                .w_full()
                .h(rems(high))
                .px_2()
                .flex()
                .items_center()
                .rounded_md()
                .border_2()
                .border_color(match is_at && is_focused {
                    true => color(colors.focus),
                    false => gpui::transparent_black(),
                })
                .text_color(color(match is_minutes {
                    true => colors.text,
                    false => colors.faint,
                }))
                .map(|d| match is_at {
                    true => d.bg(color(colors.chosen)),
                    false => d.hover(|d| d.bg(color(colors.hover))),
                })
                .children(mark)
                .child(match high == ROW {
                    true => div().min_w_0().truncate().child(text),
                    false => div().min_w_0().line_clamp(2).child(text),
                })
                .into_any_element(),
        )
    }
}

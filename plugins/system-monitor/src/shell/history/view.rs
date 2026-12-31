//! How the page of the history is drawn, and what of it is on the page of the settings.

use std::collections::HashMap;
use std::ops::Range;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, relative, rems, uniform_list, AnyElement, Context, FontWeight, MouseButton, Role,
    SharedString, Window,
};

use super::super::controls::{switched_off, together, Kind as Look, Region};
use super::super::icons::{self, icon};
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
use crate::processes::field::Part;
use crate::settings::{HISTORY, ITEMS, KEEP, MINUTES};
use crate::shell::Does;
use crate::theme::{color, display};
use crate::words::{self, Word};

/// How wide each of the three lists of what was busiest is at least.
const BUSY: f32 = 15.;

const SPAN_NAMES: [Word; SPANS.len()] = [
    words::SPAN_HOUR,
    words::SPAN_DAY,
    words::SPAN_WEEK,
    words::SPAN_ALL,
];

/// From this width on, in lengths of the text, a part of the timeline has room in one line.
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

    fn history_to_settings(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.button(
            "history-settings",
            words::HISTORY_TO_SETTINGS.text(),
            Region::Page,
            cx,
            |this, window, cx| this.go_to_history_settings(window, cx),
        )
    }

    /// The same on both pages: how it is, what waits for the person, and what they can do. `on` sets the controls of one
    /// apart from those of the other.
    fn history_state(&self, on: &'static str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // From the one page to the other.
        let to_other = |cx: &mut Context<Self>| match self.page {
            Page::History => self.history_to_settings(cx),
            _ => self.button(
                "history-go",
                words::HISTORY_GO.text(),
                Region::Page,
                cx,
                |this, window, cx| this.go(Page::History, window, cx),
            ),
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
                    .child(to_other(cx))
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
            all.push(div().flex().child(to_other(cx)).into_any_element());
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
        buttons.push(to_other(cx));
        let row = div().flex().flex_wrap().gap_1().children(buttons);
        all.push(row.into_any_element());
        // On its own page it is said at the top.
        if !history.word.is_empty() && self.page != Page::History {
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
        let state = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .child(self.faint("history-where", words::HISTORY_WHERE.with(&[&place]))),
            )
            .children(state);
        let mut rows = items;
        rows.push(state.into_any_element());
        rows.push(self.history_originals(cx));
        self.group_of("history-title", words::HISTORY_PAGE.text(), rows)
    }

    /// Those that were put aside (SM-REQ-1040).
    fn history_originals(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.history.now.as_ref();
        let originals = now.map(|n| &n.originals);
        let (none, originals) = match originals {
            None => (Some(words::LOADING), &[][..]),
            Some(None) => (Some(words::UNAVAILABLE), &[][..]),
            Some(Some(all)) if all.is_empty() => (Some(words::KEPT_NONE), &[][..]),
            Some(Some(all)) => (None, &all[..]),
        };
        let mut lines = Vec::new();
        lines.extend(none.map(|none| words_of("history-original", none.text())));
        for original in originals {
            let path = format!(r"{}\{KEPT}\{}", self.shown_as, original.name);
            let text = words::KEPT_IS.with(&[&path, &size(original.bytes)]);
            lines.push(words_of(
                format!("history-original-{}", original.name),
                text,
            ));
        }
        let clear = (!originals.is_empty()).then(|| {
            self.button(
                "history-originals-clear",
                words::HISTORY_ORIGINALS_CLEAR.text(),
                Region::Page,
                cx,
                |this, window, cx| this.clear_history_originals(window, cx),
            )
        });
        self.row_of(
            "history-originals",
            words::HISTORY_ORIGINALS,
            words::HISTORY_ORIGINALS_WHAT.text(),
            lines,
            clear.map(IntoElement::into_any_element),
        )
    }

    pub(in super::super) fn history_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let history = &self.history;
        if history.waits || history.failed.is_some() {
            return self.history_alone(cx);
        }
        let now = history.now.as_ref();
        let is_well = now.is_none_or(|n| n.place == Place::Ready);
        if history.is_read && history.index.is_empty() && is_well {
            return self.history_empty(cx);
        }
        if !history.is_read || history.index.is_empty() {
            return self.history_alone(cx);
        }
        // What waits for the person, or is not as they want it, is the first thing they see.
        let is_quiet = now.is_some_and(|n| {
            n.stop.is_none() && n.place == Place::Ready && n.weighed.waits.is_none()
        });
        let is_wide = window.viewport_size().width / window.rem_size() >= WIDE;
        let state = self.history_how_it_is(is_quiet, cx);
        let (first, last) = match is_quiet {
            true => (None, Some(state)),
            false => (Some(state), None),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems(0.9))
            .children(first)
            .child(self.history_moves(cx))
            .child(self.history_headline())
            .child(self.history_curves(window, cx))
            .children(self.history_busiest())
            .child(self.history_parts(is_wide, cx))
            .children(last)
            .into_any_element()
    }

    /// How it is with the recording, and what can be done: `is_quiet` where nothing is asked of the person.
    fn history_how_it_is(&self, is_quiet: bool, cx: &mut Context<Self>) -> AnyElement {
        let state = self.history_state("history", cx);
        let faint = color(self.colors().faint);
        self.card()
            .child(self.heading("history-state", words::HISTORY.text()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(is_quiet, |d| d.text_color(faint))
                    .children(state),
            )
            .into_any_element()
    }

    /// The word of what was done last, which is the first thing on the page.
    fn history_word(&self) -> Option<AnyElement> {
        let word = self.history.word.clone();
        (!word.is_empty()).then(|| self.band("history-word", word).into_any_element())
    }

    /// There is something else to say than what was recorded.
    fn history_alone(&self, cx: &mut Context<Self>) -> AnyElement {
        let history = &self.history;
        let page = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(rems(0.9))
            .children(self.history_word())
            .child(div().w_full().child(self.history_how_it_is(false, cx)));
        if history.waits {
            return page.into_any_element();
        }
        let text = match history.failed {
            Some(why) => words::HISTORY_BUSY.with(&[&why.why()]),
            None if !history.is_read => words::HISTORY_READING.text(),
            None => return page.into_any_element(),
        };
        let name = match history.failed {
            Some(_) => "history-failed",
            None => "history-loading",
        };
        page.child(self.card().w_full().child(words_of(name, text)))
            .into_any_element()
    }

    /// Nothing is there yet: what it is for, and how it begins (SM-REQ-1001, 1002).
    fn history_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let is_on = self.settings.plan().on == Some(true);
        let title = match is_on {
            true => words::HISTORY_NONE,
            false => words::HISTORY_WHO,
        };
        let title = title.text();
        let heading = div()
            .id("history-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .font(display())
            .font_weight(FontWeight::BOLD)
            .text_size(rems(1.45))
            .line_height(relative(1.3))
            .child(title);
        let start = (!is_on).then(|| {
            let is_locked = self.settings.is_locked();
            let why = is_locked.then(|| words::OVER_SETTINGS_LOCKED.text());
            let kind = match why {
                Some(_) => Look::Off,
                None => Look::Main,
            };
            let label = words::HISTORY_START.text();
            let region = Some(Region::Page);
            let button = self.control(
                "history-start",
                label,
                kind,
                region,
                cx,
                |this, window, cx| this.change(HISTORY, 1, window, cx),
            );
            match why {
                Some(why) => switched_off(button).aria_description(why),
                None => button.aria_description(words::HISTORY_WHAT.text()),
            }
        });
        let what = (!is_on).then(|| {
            let place = format!(r"{}\{FOLDER}", self.shown_as);
            div()
                .w_full()
                .pt_2()
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .child(self.faint("history-what", words::HISTORY_WHAT.text()))
                .child(self.faint("history-where", words::HISTORY_WHERE.with(&[&place])))
        });
        let text = div()
            .text_color(faint)
            .flex()
            .flex_col()
            .items_center()
            .text_center();
        let about = text.child(words_of("history-about", words::HISTORY_ABOUT.text()));
        // Where it was only never switched on there is nothing else to say than that.
        let now = self.history.now.as_ref();
        let is_new = now.is_some_and(|n| {
            n.stop == Some(Stop::Off) && n.waiting == 0 && n.weighed.waits.is_none()
        });
        let state = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .text_color(faint)
            .text_center()
            .map(|d| match is_new {
                true => d.child(words_of("history-state-0", words::HISTORY_NONE.text())),
                false => d.children(self.history_state("history", cx)),
            });
        let to_settings = is_new.then(|| self.history_to_settings(cx));
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_1()
            .children(start)
            .children(to_settings);
        let inside = div()
            .w_full()
            .max_w(rems(34.))
            .flex()
            .flex_col()
            .items_center()
            .gap(rems(0.75))
            .child(icon(icons::history, 3., faint))
            .child(heading)
            .children(self.history_word())
            .child(about)
            .child(buttons)
            .child(state)
            .children(what);
        div()
            .w_full()
            .pt(rems(3.))
            .flex()
            .justify_center()
            .child(inside)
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

    /// What there is to look at, of which one is.
    pub(super) fn history_items(&self, cx: &mut Context<Self>) -> AnyElement {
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
        together(self.colors())
            .id("history-items")
            .role(Role::RadioGroup)
            .aria_label(words::HISTORY_ITEMS.text())
            .aria_size_of_set(count)
            .children(items)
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
        let spans = together(self.colors())
            .id("history-spans")
            .role(Role::RadioGroup)
            .aria_label(words::SPAN.text())
            .aria_description(words::SPAN_WHAT.text())
            .aria_size_of_set(SPANS.len())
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
                icons::first,
                is_first.clone(),
                Move::Earliest,
            ),
            (
                "earlier",
                words::GO_EARLIER,
                icons::before,
                is_first,
                Move::Earlier,
            ),
            ("later", words::LATER, icons::closed, is_last, Move::Later),
            ("newest", words::NEWEST, icons::last, follows, Move::Newest),
        ];
        let moves = moves.map(|(name, word, picture, why, to)| {
            self.tool_or_why(
                format!("history-{name}"),
                word.text(),
                picture,
                why,
                cx,
                move |this, _, cx| this.move_history(to, cx),
            )
        });
        let most = history.seen.as_ref().and_then(|s| s.lines.first());
        let name = most.map_or_else(SharedString::default, |(line, ..)| line.name.text());
        let is_none = most.is_none_or(|(_, summary, _)| summary.range.is_none());
        let why = is_none.then(|| words::HISTORY_NO_VALUES.text());
        let is_told = why.is_none();
        let peak = self
            .button_or_why(
                "history-peak",
                words::HISTORY_PEAK.text(),
                why,
                Region::Page,
                cx,
                |this, _, cx| this.go_to_peak(cx),
            )
            .when(is_told, |d| {
                d.aria_description(words::HISTORY_PEAK_WHAT.with(&[&name]))
            });
        let copy = self.tool(
            "history-copy",
            words::COPY_ITEM.text(),
            icons::copy,
            false,
            cx,
            |this, _, _| this.copy_history(),
        );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems(0.3))
            .child(spans)
            .child(div().flex().children(moves))
            .child(peak)
            .child(copy.ml_auto())
            .into_any_element()
    }

    /// When it is that is chosen, and who was busiest then; or what is shown (SM-REQ-1020).
    fn history_headline(&self) -> AnyElement {
        let colors = self.colors();
        let history = &self.history;
        let lines = self.spot_lines();
        let mut items = history.index.items.iter();
        let name = items.find(|(key, _)| *key == history.key);
        let title = said::title(history.key, name.map_or(&None, |(_, name)| name));
        let time = match history.chosen {
            Some(Spot::Minute(place)) => history.index.time(place),
            _ => None,
        };
        // In the large line there may be only that it was today.
        let is_dated =
            time.is_some_and(|t| said::day(t.at, crate::time::now()) == said::minute(t.at));
        let title = match time {
            None => title,
            Some(time) => {
                let when = said::day(time.at, crate::time::now());
                let first = match self.busiest_lines() {
                    // By the processor, which is the first of them.
                    Some(Ok(all)) => {
                        let mut rows = all.into_iter().next().map(|(_, rows, _)| rows);
                        rows.as_mut()
                            .and_then(|rows| rows.drain(..).next())
                            .map(|one| one.name)
                    }
                    _ => None,
                };
                match first {
                    None => vec![Part::Own(when)],
                    Some(name) => {
                        let mut all = vec![Part::Own(words::HISTORY_THEN.with(&[&when]))];
                        all.extend(name);
                        all.push(Part::Own(words::HISTORY_BUSIEST.text()));
                        all
                    }
                }
            }
        };
        let heading = div()
            .id("history-item")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(spoken(&title))
            .font(display())
            .font_weight(FontWeight::BOLD)
            .text_size(rems(1.45))
            .line_height(relative(1.3))
            .child(self.in_full(&title));
        let faint = color(colors.faint);
        let told = lines.iter().enumerate().map(|(n, cell)| {
            div()
                .id(SharedString::from(format!("history-spot-{n}")))
                .role(Role::Label)
                .aria_value(spoken(cell))
                .when(n == 0, |d| d.text_color(faint))
                .child(match n == 0 && is_dated {
                    true => div().child(words::HISTORY_PAST.text()),
                    false => self.in_full(cell),
                })
        });
        let told: Vec<_> = told.collect();
        let none = told.is_empty().then(|| {
            let how = words_of("history-how", words::HISTORY_HOW.text());
            div().text_color(faint).child(how)
        });
        div()
            .px(rems(0.4))
            .flex()
            .flex_col()
            .gap(rems(0.2))
            .child(heading)
            .child(div().flex().flex_wrap().gap_x(rems(1.2)).children(told))
            .children(none)
            .children(self.history_word().map(|word| div().flex().child(word)))
            .into_any_element()
    }

    /// What was busiest in the minute that is chosen (SM-REQ-1008).
    fn history_busiest(&self) -> Option<AnyElement> {
        let colors = self.colors();
        let busiest = self.busiest_lines()?;
        let faint = || div().text_xs().text_color(color(colors.faint));
        let card = self
            .card()
            .child(self.heading("history-busiest", words::BUSIEST.text()));
        let busiest = match busiest {
            Ok(all) => all,
            Err(why) => {
                let why = words_of("history-no-busiest", why);
                return Some(card.child(why).into_any_element());
            }
        };
        let shades = [colors.of.processor, colors.of.memory, colors.of.disk];
        let parts = busiest.into_iter().zip(shades).enumerate();
        let parts = parts.map(|(n, ((name, rows, uncounted), shade))| {
            let is_none = rows.is_empty();
            let whole = rows.first().map_or(1., |one| one.amount);
            let is_like = |a: &Busier, b: &Busier| a.name == b.name && a.short == b.short;
            let rows: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(row, one)| {
                    let which = match rows.iter().filter(|other| is_like(one, other)).count() {
                        1 => one.short.clone(),
                        _ => one.which.clone(),
                    };
                    let name = format!("history-busy-{n}-{row}");
                    self.busy_row(name, one, which, (one.amount / whole, shade))
                })
                .collect();
            let none = is_none.then(|| {
                let word = words::BUSIEST_NONE.text();
                faint().child(words_of(format!("history-busy-{n}-none"), word))
            });
            let uncounted = (uncounted > 0).then(|| {
                let word = words::BUSIEST_UNCOUNTED.with(&[&uncounted.to_string()]);
                let word = words_of(format!("history-busy-{n}-uncounted"), word);
                faint().pt_1().child(word)
            });
            let title = words_of(format!("history-busy-{n}"), name.text());
            div()
                .flex_1()
                .min_w(rems(BUSY))
                .flex()
                .flex_col()
                .gap(rems(0.3))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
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
        let card = card
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(rems(1.6))
                    .gap_y(rems(1.))
                    .children(parts),
            )
            .child(
                div()
                    .text_xs()
                    .child(self.faint("history-busiest-what", words::BUSIEST_WHAT.text()))
                    .children(boot)
                    .child(self.faint("history-names", words::HISTORY_NOT_ALL.text())),
            );
        Some(card.into_any_element())
    }

    /// `part` is how much it was of the first of them.
    fn busy_row(
        &self,
        name: String,
        one: &Busier,
        which: SharedString,
        (part, shade): (f32, u32),
    ) -> AnyElement {
        let colors = self.colors();
        let first = div()
            .flex()
            .gap_2()
            .child(div().flex_1().min_w_0().child(self.in_full(&one.name)))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(one.used.clone()),
            );
        let bar = div()
            .h(rems(0.19))
            .my(rems(0.1))
            .rounded_full()
            .bg(color(shade))
            .w(relative(part.clamp(0.01, 1.)));
        let which = div().text_xs().text_color(color(colors.faint)).child(which);
        let whole = one.which.clone();
        div()
            .id(SharedString::from(name))
            .tooltip(self.tip(move || div().child(whole.clone()).into_any_element()))
            .role(Role::Label)
            .aria_value(spoken(&one.said()))
            .child(first)
            .child(bar)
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
        let high = row_high * ROWS.min(count as f32) + 0.25;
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
                    .mx(rems(-0.5))
                    .rounded(rems(0.7))
                    .border_2()
                    .border_color(gpui::transparent_black())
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
                    true => color(colors.on_chosen),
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

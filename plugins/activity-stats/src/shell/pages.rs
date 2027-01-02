//! The pages: what is asked before anything is recorded, how things are, the settings, and what there is to know about privacy
//! and about the program.

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Context, Role, SharedString};

use super::controls::{switch, together, Kind, Region};
use super::view::words_of;
use super::{distance, grouped, length, parts, Question, Shell};
use crate::between::ToResident;
use crate::stats::day::Count;
use crate::status::{Appearance, State, Today};
use crate::theme::color;
use crate::words::{self, Word};

const RECORDS: [Word; 4] = [
    words::RECORDS_INPUT,
    words::RECORDS_KEYS,
    words::RECORDS_APPS,
    words::RECORDS_PC,
];
const NEVER: [Word; 4] = [
    words::NEVER_TEXT,
    words::NEVER_BY_APP,
    words::NEVER_CONTENT,
    words::NEVER_ONLINE,
];

impl Shell {
    /// Before anything is recorded: what will be, what never is, where it goes, and how to stop it (AS-REQ-103).
    pub(super) fn welcome_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let with_host = self.with_host_row(self.with_host, cx, |this| {
            this.with_host = !this.with_host;
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.part(
                words::WELCOME,
                vec![words::WELCOME_WHAT.text(), words::NOT_YET.text()],
            ))
            .child(self.list(words::WILL_RECORD, &RECORDS))
            .child(self.list(words::NEVER_RECORDS, &NEVER))
            .child(self.part(
                words::WHERE_DATA,
                vec![words::DATA_PLACE.with(&[&self.shown_as])],
            ))
            .child(self.part(words::HOW_TO_STOP, vec![words::HOW_TO_STOP_WHAT.text()]))
            .child(self.card().child(with_host))
    }

    pub(super) fn overview_page(&self) -> impl IntoElement {
        let what = match self.now.state {
            State::NotStarted => words::NOT_STARTED_WHAT,
            State::Recording => words::RECORDING_WHAT,
            State::Paused => words::PAUSED_WHAT,
            State::Unable => words::UNABLE_WHAT,
        };
        let state = self.part(
            words::of_state(self.now.state),
            vec![what.text(), words::NOT_YET.text()],
        );
        // Who has never agreed is shown no numbers that could only be nothing.
        let has_agreed = self.now.state != State::NotStarted;
        let today = self.now.today.as_deref();
        let today = today.filter(|today| has_agreed || **today != Today::default());
        div()
            .flex()
            .flex_col()
            .gap(rems(1.4))
            .child(state)
            .children(today.map(|today| self.today(today)))
    }

    /// What was counted today.
    fn today(&self, today: &Today) -> AnyElement {
        const NOTCH: u64 = 120;
        let of = |count| today.counts.get(count);
        let all = |counts: &[Count]| counts.iter().fold(0, |n: u64, c| n.saturating_add(of(*c)));
        let clicks = [
            Count::Left,
            Count::Right,
            Count::Middle,
            Count::Back,
            Count::Forward,
        ];
        let scrolls = [
            Count::ScrollUp,
            Count::ScrollDown,
            Count::ScrollLeft,
            Count::ScrollRight,
        ];
        let each = clicks.map(|c| grouped(of(c)));
        let each: Vec<_> = each.iter().map(String::as_str).collect();
        let ways = scrolls.map(|c| parts(of(c), NOTCH));
        let ways: Vec<_> = ways.iter().map(String::as_str).collect();
        let row = |name, title, is: SharedString, what| {
            let is = div()
                .text_size(rems(1.125))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(words_of(format!("{name}-is"), is));
            self.row_of(name, title, what, None, Some(is.into_any_element()))
        };
        let mut rows = vec![
            row(
                "today-keys",
                words::KEYS_TODAY,
                grouped(of(Count::Keys)).into(),
                words::KEYS_ARE.text(),
            ),
            row(
                "today-clicks",
                words::CLICKS_TODAY,
                grouped(all(&clicks)).into(),
                words::CLICKS_ARE.with(&each),
            ),
            row(
                "today-scrolls",
                words::SCROLLS_TODAY,
                words::NOTCHES.with(&[&parts(all(&scrolls), NOTCH)]),
                words::SCROLLS_ARE.with(&ways),
            ),
            row(
                "today-distance",
                words::DISTANCE_TODAY,
                distance(of(Count::Distance)),
                words::DISTANCE_IS.text(),
            ),
        ];
        let unheard = [
            (words::UNHEARD_KEYBOARD, today.no_keyboard),
            (words::UNHEARD_MOUSE, today.no_mouse),
        ];
        let unheard = unheard.into_iter().filter(|(_, many)| *many > 0);
        let unheard: Vec<_> = unheard
            .map(|(word, many)| word.with(&[&grouped(many)]).to_string())
            .collect();
        if !unheard.is_empty() {
            let is = unheard.join(" · ").into();
            rows.push(row(
                "today-unheard",
                words::UNHEARD,
                is,
                words::UNHEARD_IS.text(),
            ));
        }
        self.group_of("today", words::TODAY.text(), rows)
    }

    pub(super) fn settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_on = self.now.settings.with_host;
        let with_host = self.with_host_row(is_on, cx, move |this| {
            // The first page may still be there, and its answer is to go with what was chosen last.
            this.with_host = !is_on;
            this.say(ToResident::WithHost(!is_on));
        });
        let running = vec![with_host, self.background_row(cx)];
        let looks = vec![self.appearance_row(cx)];
        let others = vec![self.log_row(cx), self.info_row(cx)];
        div()
            .flex()
            .flex_col()
            .gap(rems(1.4))
            .child(self.group_of("running", words::RUNNING.text(), running))
            .child(self.group_of("looks", words::APPEARANCE.text(), looks))
            .child(self.group_of("diagnostics", words::DIAGNOSTICS.text(), others))
    }

    fn with_host_row(
        &self,
        is_on: bool,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell) + 'static,
    ) -> AnyElement {
        let (title, what) = (words::WITH_HOST.text(), words::WITH_HOST_WHAT.text());
        let (name, region) = ("with-host".into(), Some(Region::Page));
        let control = self.pressable(
            name,
            Role::Switch,
            title.clone(),
            region,
            cx,
            move |this, _, cx| {
                does(this);
                cx.notify();
            },
        );
        let control = control
            .aria_toggled(is_on.into())
            .aria_description(what.clone())
            .child(switch(is_on, self.colors()))
            .into_any_element();
        self.sides(title, what, Some(control)).into_any_element()
    }

    /// Whether the program goes on without its window. FinalTools has the say: it is only asked from here (C4).
    fn background_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_agreed = self.now.state != State::NotStarted;
        let is = match self.now.stays {
            None => words::BACKGROUND_NONE,
            _ if !has_agreed => words::BACKGROUND_FIRST,
            _ if self.now.asks => words::BACKGROUND_ASKS,
            Some(true) => words::BACKGROUND_IS,
            Some(false) => words::BACKGROUND_NOT,
        };
        let can_ask = has_agreed && self.now.stays == Some(false) && !self.now.asks;
        let allow = can_ask.then(|| {
            let label = words::ALLOW.text();
            let allow = self.button("allow", label, Region::Page, cx, |this, _, _| {
                this.say(ToResident::Stay)
            });
            allow.into_any_element()
        });
        self.row_of("background", words::BACKGROUND, is.text(), None, allow)
    }

    fn appearance_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.now.settings.appearance;
        let choices = Appearance::ALL.into_iter().enumerate().map(|(n, of)| {
            let (name, label) = match of {
                Appearance::System => ("appearance-system", words::SYSTEM),
                Appearance::Light => ("appearance-light", words::LIGHT),
                Appearance::Dark => ("appearance-dark", words::DARK),
            };
            let (kind, region) = (Kind::Choice(of == chosen), Some(Region::Page));
            self.control(name, label.text(), kind, region, cx, move |this, _, _| {
                this.say(ToResident::Appearance(of))
            })
            .aria_position_in_set(n)
        });
        let choices = together(self.colors()).children(choices.collect::<Vec<_>>());
        let (title, what) = (words::APPEARANCE.text(), words::APPEARANCE_WHAT.text());
        div()
            .id("appearance")
            .role(Role::RadioGroup)
            .aria_label(title.clone())
            .aria_description(what.clone())
            .aria_size_of_set(Appearance::ALL.len())
            .child(self.sides(title, what, Some(choices.into_any_element())))
            .into_any_element()
    }

    fn log_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let is = match &self.log {
            Some(Some(log)) => words::LOG_IS.with(&[&log.files.to_string(), &length(log.bytes)]),
            Some(None) => words::UNAVAILABLE.text(),
            None => words::LOADING.text(),
        };
        let clear = self.button(
            "log-clear",
            words::LOG_CLEAR.text(),
            Region::Page,
            cx,
            |this, window, cx| this.ask(Question::ClearLog, window, cx),
        );
        let clear = Some(clear.into_any_element());
        let is = Some(words_of("log-is", is));
        self.row_of("log", words::LOG, words::LOG_WHAT.text(), is, clear)
    }

    fn info_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let copy = self.button(
            "info-copy",
            words::INFO_COPY.text(),
            Region::Page,
            cx,
            |this, _, _| this.collect_info(),
        );
        let copy = Some(copy.into_any_element());
        self.row_of("info-row", words::INFO, words::INFO_WHAT.text(), None, copy)
    }

    /// Several settings that belong together, one below the other, with what they are of above them.
    fn group_of(
        &self,
        name: &'static str,
        title: SharedString,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        let colors = self.colors();
        let rows = rows.into_iter().enumerate().map(|(n, row)| {
            div()
                .py(rems(0.75))
                .when(n > 0, |d| d.border_t_1().border_color(color(colors.line)))
                .child(row)
        });
        let title = div()
            .id(name)
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .px(rems(1.))
            .pb(rems(0.35))
            .text_color(color(colors.faint))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(title);
        let rows = rows.collect::<Vec<_>>();
        div()
            .child(title)
            .child(self.ground().px(rems(1.)).children(rows))
            .into_any_element()
    }

    /// What it is called and what it does at the left, and what is done with it at the right as far as there is room.
    fn sides(
        &self,
        title: impl IntoElement,
        what: SharedString,
        control: Option<AnyElement>,
    ) -> gpui::Div {
        let faint = color(self.colors().faint);
        let about = div()
            .flex_1()
            .min_w(rems(17.))
            .child(title)
            .child(div().text_xs().text_color(faint).child(what));
        let control = control.map(|control| div().flex_none().max_w_full().child(control));
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(rems(1.5))
            .gap_y(rems(0.5))
            .child(about)
            .children(control)
    }

    /// One that is no setting itself, with how it is now below.
    fn row_of(
        &self,
        name: &'static str,
        title: Word,
        what: SharedString,
        line: Option<gpui::Text>,
        control: Option<AnyElement>,
    ) -> AnyElement {
        let title = title.text();
        let title = div()
            .id(name)
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(title.clone())
            .aria_description(what.clone())
            .child(title);
        self.sides(title, what, control)
            .children(line.map(|line| div().w_full().child(line)))
            .into_any_element()
    }

    /// What is written here is what is done: whoever changes the one changes the other (AS-REQ-124).
    pub(super) fn privacy_page(&self) -> impl IntoElement {
        let mut place = vec![words::DATA_PLACE.with(&[&self.shown_as])];
        if !self.private {
            place.push(words::NOT_PRIVATE.text());
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.part(words::PRIVACY, vec![words::PRIVACY_TEST.text()]))
            .child(
                self.list(words::WILL_RECORD, &RECORDS)
                    .child(words_of("keys-show", words::KEYS_SHOW.text()))
                    .child(words_of("passwords-too", words::PASSWORDS_TOO.text()))
                    .child(words_of("others-too", words::OTHERS_TOO.text())),
            )
            .child(self.list(words::NEVER_RECORDS, &NEVER))
            .child(self.part(words::WHERE_DATA, place))
            .child(self.part(
                words::HOW_LONG,
                vec![
                    words::HOW_LONG_WHAT.text(),
                    words::HOW_SAVED.text(),
                    words::HOW_COPIED.text(),
                ],
            ))
            .child(self.part(words::WHO_CAN_READ, vec![words::WHO_CAN_READ_WHAT.text()]))
            .child(self.part(words::ONLINE, vec![words::ONLINE_WHAT.text()]))
            .child(self.part(words::LOG, vec![words::LOG_WHAT.text()]))
    }

    pub(super) fn about_page(&self) -> impl IntoElement {
        let version = words::VERSION.with(&[env!("CARGO_PKG_VERSION")]);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.part(words::NAME, vec![version]))
            .child(self.part(words::NEW_VERSION, vec![words::NEW_VERSION_WHAT.text()]))
            .child(self.part(words::RIGHTS, vec![words::RIGHTS_WHAT.text()]))
    }

    /// The same as [`Shell::part`], of things that are each for themselves.
    fn list(&self, title: Word, all: &[Word]) -> gpui::Div {
        let faint = color(self.colors().faint);
        let count = all.len();
        let name = title.text();
        let all = all.iter().enumerate().map(|(n, word)| {
            let word = word.text();
            div()
                .id((name.clone(), n))
                .role(Role::ListItem)
                .aria_label(word.clone())
                .aria_position_in_set(n)
                .flex()
                .gap_2()
                .child(div().flex_none().text_color(faint).child("•"))
                .child(div().flex_1().min_w_0().child(word))
        });
        let list = div()
            .id(SharedString::from(format!("{name}-list")))
            .role(Role::List)
            .aria_label(name.clone())
            .aria_size_of_set(count)
            .flex()
            .flex_col()
            .gap_1()
            .children(all.collect::<Vec<_>>());
        self.part(title, Vec::new()).child(list)
    }

    fn part(&self, title: Word, lines: Vec<SharedString>) -> gpui::Div {
        let title = title.text();
        let lines = lines.into_iter().enumerate().map(|(n, line)| {
            div()
                .child(words_of(format!("{title}-{n}"), line))
                .max_w(rems(44.))
        });
        self.card()
            .child(
                div()
                    .id(title.clone())
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(title.clone())
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .children(lines.collect::<Vec<_>>())
    }
}

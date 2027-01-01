//! The pages of the shell itself: the settings, what there is to know about privacy, and about the program.

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Context, Role, SharedString, Window};

use super::controls::{together, Kind, Region};
use super::view::words_of;
use super::{length, Question, Shell};
use crate::settings::store::{FILE, KEPT, PREVIOUS};
use crate::settings::{
    Item, COLUMN, HISTORY, ITEMS, KEEP, LINKS_SORT, RANGE, SERVICES_SORT, SHORTCUT, VIEW,
};
use crate::source::Shown;
use crate::startup::records;
use crate::theme::color;
use crate::words::{self, Word};
use crate::{diagnostics, frame, running};

impl Shell {
    pub(super) fn settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut general: Vec<_> = ITEMS
            .iter()
            .enumerate()
            .take(SHORTCUT)
            .map(|(n, item)| self.item(n, item, cx).into_any_element())
            .collect();
        let of_links = general.split_off(LINKS_SORT);
        let of_services = general.split_off(SERVICES_SORT);
        let of_performance = general.split_off(RANGE);
        let of_processes = general.split_off(VIEW);
        let of_history = [HISTORY, KEEP];
        let of_history = of_history.map(|n| self.item(n, &ITEMS[n], cx).into_any_element());
        let of_history = of_history.into_iter().collect();
        let locked = self.settings.is_locked();
        if locked {
            let word = words_of("locked", words::LOCKED.text());
            general.insert(0, div().child(word).into_any_element());
        }
        let mut of_processes = of_processes;
        of_processes.push(self.columns_item(cx).into_any_element());
        let mut others = vec![self.log_row(cx)];
        others.extend(self.kept_rows(cx));
        if !locked {
            let reset = self.button(
                "reset",
                words::RESET.text(),
                Region::Page,
                cx,
                |this, window, cx| this.ask(Question::Reset, window, cx),
            );
            others.push(self.row_of(
                "reset-title",
                words::RESET,
                words::RESET_WHAT.text(),
                Vec::new(),
                Some(reset.into_any_element()),
            ));
        }
        let of_lists: Vec<_> = of_services.into_iter().chain(of_links).collect();
        let of_reader = vec![self.reader_row(cx), self.heat_row(cx)];
        div()
            .flex()
            .flex_col()
            .gap(rems(1.4))
            .child(self.group_of("reader-group", words::READER_BADGE.text(), of_reader))
            .child(self.group_of("general", words::LOOKS.text(), general))
            .child(self.background_card(cx))
            .child(self.group_of(
                "processes-title",
                words::PROCESSES_PAGE.text(),
                of_processes,
            ))
            .child(self.group_of(
                "performance-title",
                words::PERFORMANCE_PAGE.text(),
                of_performance,
            ))
            .child(self.group_of("lists-title", words::SERVICES_AND_LINKS.text(), of_lists))
            .child(self.history_card(of_history, cx))
            .child(self.group_of("others-title", words::OTHERS.text(), others))
    }

    /// Several settings that belong together, one below the other, with what they are of above them.
    pub(super) fn group_of(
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
    pub(super) fn sides(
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
    pub(super) fn row_of(
        &self,
        name: &'static str,
        title: Word,
        what: SharedString,
        lines: Vec<gpui::Text>,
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
            .child(
                div()
                    .w_full()
                    .children(lines.into_iter().map(|l| div().child(l))),
            )
            .into_any_element()
    }

    fn item(&self, n: usize, item: &'static Item, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let value = self.settings.value(n);
        let locked = self.settings.is_locked();
        let default = words::DEFAULT_IS.with(&[&item.choices[item.default].name.text()]);
        let count = item.choices.len();
        let faces = item.choices.iter().enumerate().map(|(c, choice)| {
            let kind = Kind::Choice(c == value);
            let label = choice.name.text();
            if locked {
                // To be read and not to be changed: no control at all, so that none has to refuse.
                let mark = |d: gpui::Div| d.font_weight(gpui::FontWeight::SEMIBOLD).underline();
                let shown = div().px_3().py_1().when(c == value, mark).child(label);
                return shown.into_any_element();
            }
            let name = format!("{}-{c}", item.key);
            let change = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.change(n, c, window, cx)
            };
            self.control(name, label, kind, Some(Region::Page), cx, change)
                .aria_position_in_set(c)
                .into_any_element()
        });
        let faces = faces.collect::<Vec<_>>();
        let name = item.name.text();
        let now = words::IS_NOW.with(&[&name, &item.choices[value].name.text()]);
        let unsaved = self.settings.is_unsaved(n);
        let mut about = format!("{} {default}", item.what.text());
        if unsaved {
            about = format!("{} {about}", words::UNSAVED.text());
        }
        let title = self.title_of(name.clone(), unsaved);
        let what = format!("{}{}{default}", item.what.text(), lang::gap());
        let choices = match locked {
            true => div().flex().flex_wrap(),
            false => together(colors),
        };
        let choices = choices.children(faces).into_any_element();
        div()
            .id(item.key)
            .role(Role::RadioGroup)
            .aria_label(if locked { now } else { name.clone() })
            .aria_description(about)
            .aria_size_of_set(count)
            .child(self.sides(title, what.into(), Some(choices)))
    }

    /// The name of a setting, and that it could not be kept.
    fn title_of(&self, name: SharedString, unsaved: bool) -> gpui::Div {
        let word = unsaved.then(|| {
            let word = div().text_color(color(self.colors().danger));
            word.child(words::UNSAVED.text())
        });
        let title = div().flex().flex_wrap().gap_2();
        title.child(name).children(word)
    }

    /// The columns of the processes, which are a setting each.
    fn columns_item(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.settings.is_locked();
        let columns = ITEMS.iter().enumerate().skip(COLUMN).map(|(n, item)| {
            let is_shown = self.settings.value(n) == 0;
            let label = item.name.text();
            if locked {
                let word = item.choices[self.settings.value(n)].name.text();
                let shown = words_of(item.key, words::IS_NOW.with(&[&label, &word]));
                return div().px_3().py_1().child(shown).into_any_element();
            }
            let kind = Kind::Check(is_shown);
            let region = Some(Region::Page);
            self.control(
                item.key,
                label,
                kind,
                region,
                cx,
                move |this, window, cx| {
                    this.change(n, usize::from(is_shown), window, cx);
                },
            )
            .into_any_element()
        });
        let columns: Vec<_> = columns.collect();
        let unsaved = (COLUMN..ITEMS.len()).any(|n| self.settings.is_unsaved(n));
        let usual = ITEMS[COLUMN..].iter().filter(|i| i.default == 0);
        let usual: Vec<_> = usual.map(|i| i.name.text().to_string()).collect();
        let default = words::DEFAULT_IS.with(&[&usual.join(&words::LIST.text())]);
        let name = words::COLUMNS.text();
        let title = self.title_of(name.clone(), unsaved);
        let what = format!("{}{}{default}", words::COLUMNS_WHAT.text(), lang::gap());
        div()
            .id("processes-columns-set")
            .role(Role::Group)
            .aria_label(name)
            .aria_description(what.clone())
            .child(self.sides(title, what.into(), None))
            .child(
                div()
                    .pt(rems(0.4))
                    .ml(rems(-0.75))
                    .flex()
                    .flex_wrap()
                    .children(columns),
            )
    }

    fn log_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let is = match &self.log {
            Shown::Value(log) => words::LOG_IS.with(&[&log.files.to_string(), &length(log.bytes)]),
            Shown::Reading => words::LOADING.text(),
            Shown::Unavailable(_) => words::UNAVAILABLE.text(),
        };
        let clear = self.button(
            "log-clear",
            words::LOG_CLEAR.text(),
            Region::Page,
            cx,
            |this, window, cx| this.ask(Question::ClearLog, window, cx),
        );
        let open = self.button(
            "log-open",
            words::OPEN_FOLDER.text(),
            Region::Page,
            cx,
            |this, _, cx| this.open_log(cx),
        );
        let buttons = div().flex().flex_wrap().gap_1().child(open).child(clear);
        self.row_of(
            "log-title",
            words::LOG,
            words::LOG_WHAT.text(),
            vec![words_of("log-is", is)],
            Some(buttons.into_any_element()),
        )
    }

    /// What was put aside before it was begun anew: of the settings, and of what the program had written down of what it
    /// switched off (SM-REQ-736).
    fn kept_rows(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let path = |name: &String| format!(r"{}\{KEPT}\{name}", self.shown_as).into();
        let lines = |of: &str, none: Option<Word>, kept: &[String]| {
            let none = none.map(|none| words_of(format!("{of}-none"), none.text()));
            let kept = kept
                .iter()
                .map(|name| words_of(format!("{of}-{name}"), path(name)));
            none.into_iter().chain(kept).collect::<Vec<_>>()
        };
        let kept = self.settings.kept();
        let none = match kept {
            Some([]) => Some(words::KEPT_NONE),
            Some(_) => None,
            None => Some(words::UNAVAILABLE),
        };
        let is_empty = kept.is_some_and(<[_]>::is_empty);
        let clear = (!is_empty && !self.settings.is_locked()).then(|| {
            let ask = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.ask(Question::ClearKept, window, cx)
            };
            let label = words::KEPT_CLEAR.text();
            let clear = self.button("kept-clear", label, Region::Page, cx, ask);
            clear.into_any_element()
        });
        let of_settings = self.row_of(
            "kept-title",
            words::KEPT,
            words::KEPT_WHAT.text(),
            lines("kept", none, kept.unwrap_or_default()),
            clear,
        );
        let (none, kept) = match &self.startup.kept {
            Shown::Value(kept) if kept.is_empty() => (Some(words::KEPT_NONE), &[][..]),
            Shown::Value(kept) => (None, &kept[..]),
            Shown::Reading => (Some(words::LOADING), &[][..]),
            Shown::Unavailable(_) => (Some(words::UNAVAILABLE), &[][..]),
        };
        // It may be that what cannot be listed can be deleted all the same.
        let can_be_cleared = !kept.is_empty() || matches!(self.startup.kept, Shown::Unavailable(_));
        let clear = can_be_cleared.then(|| {
            let ask = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.ask(Question::ClearRecords, window, cx)
            };
            let label = words::RECORDS_KEPT_CLEAR.text();
            let clear = self.button("records-clear", label, Region::Page, cx, ask);
            clear.into_any_element()
        });
        let of_records = self.row_of(
            "records-title",
            words::RECORDS_KEPT,
            words::RECORDS_KEPT_WHAT.text(),
            lines("records", none, kept),
            clear,
        );
        [of_settings, of_records]
    }

    /// What is written here is what is done: whoever changes the one changes the other (SM-REQ-125).
    pub(super) fn privacy_page(&self) -> impl IntoElement {
        let within = |name: &str| format!(r"{}\{name}", self.shown_as);
        let log = within(diagnostics::FOLDER);
        let kept = within(KEPT);
        let settings = format!("{}{}{PREVIOUS}", within(FILE), words::LIST.text());
        let place = match self.private {
            true => words::PRIVACY_WHERE_WHAT,
            false => words::PRIVACY_WHERE_UNSURE,
        };
        let running = within(&format!("{}*.txt", running::PREFIX));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.part(
                words::PRIVACY_NOTHING_SENT,
                vec![words::PRIVACY_NOTHING_SENT_WHAT.text()],
            ))
            .child(self.part(
                words::PRIVACY_KINDS,
                vec![
                    words::PRIVACY_SETTINGS.with(&[&settings]),
                    words::PRIVACY_FRAME.with(&[&within(frame::FILE)]),
                    words::PRIVACY_STARTUP.with(&[&within(records::FILE)]),
                    words::PRIVACY_HISTORY.with(&[&within(crate::history::FOLDER)]),
                    words::PRIVACY_HISTORY_KEPT.with(&[&kept]),
                    words::PRIVACY_LOG.with(&[&log]),
                    words::PRIVACY_KEPT.with(&[&kept]),
                    words::PRIVACY_RUNNING.with(&[&running]),
                    words::PRIVACY_CURVES.text(),
                    words::PRIVACY_LINKS.text(),
                    words::PRIVACY_BACKGROUND.text(),
                    words::PRIVACY_KEYS.text(),
                    words::PRIVACY_HEAT.text(),
                ],
            ))
            .child(self.part(words::PRIVACY_WHERE, vec![place.with(&[&self.shown_as])]))
            .child(self.part(
                words::PRIVACY_DELETE,
                vec![words::PRIVACY_DELETE_WHAT.text()],
            ))
            .child(self.part(
                words::PRIVACY_CLIPBOARD,
                vec![words::PRIVACY_CLIPBOARD_WHAT.text()],
            ))
    }

    pub(super) fn about_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let version = [env!("CARGO_PKG_VERSION"), &self.build.to_string()].map(str::to_owned);
        let version = words::VERSION_IS.with(&[&version[0], &version[1]]);
        let rights = match self.elevated {
            true => words::ADMINISTRATOR_WHY.text(),
            false => words::RIGHTS_NORMAL.text(),
        };
        let copy = self.button(
            "info-copy",
            words::INFO_COPY.text(),
            Region::Page,
            cx,
            |this, _, _| this.wants_info(),
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.part(words::NAME, vec![version]))
            .child(self.part(words::UPDATE, vec![words::UPDATE_WHAT.text()]))
            .child(self.part(words::RIGHTS, vec![rights, words::RIGHTS_WHAT.text()]))
            .child(
                self.part(words::INFO, vec![words::INFO_WHAT.text()])
                    .child(div().flex().child(copy)),
            )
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

    pub(super) fn faint(&self, name: &'static str, words: SharedString) -> impl IntoElement {
        div()
            .text_color(color(self.colors().faint))
            .child(words_of(name, words))
    }
}

//! The pages of the shell itself: the settings, what there is to know about privacy, and about the program.

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Context, Role, SharedString, Window};

use super::controls::{Kind, Region};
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
            .map(|(n, item)| self.item(n, item, cx))
            .collect();
        let of_links = general.split_off(LINKS_SORT);
        let of_services = general.split_off(SERVICES_SORT);
        let of_performance = general.split_off(RANGE);
        let of_processes = general.split_off(VIEW);
        let of_history = [HISTORY, KEEP];
        let of_history = of_history.map(|n| self.item(n, &ITEMS[n], cx).into_any_element());
        let of_history = of_history.into_iter().collect();
        let locked = self.settings.is_locked();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                self.card()
                    .child(self.heading("general", words::GENERAL.text()))
                    .when(locked, |d| {
                        d.child(words_of("locked", words::LOCKED.text()))
                    })
                    .children(general),
            )
            .child(self.background_card(cx))
            .child(
                self.card()
                    .child(self.heading("processes-title", words::PROCESSES_PAGE.text()))
                    .children(of_processes)
                    .child(self.columns_item(cx)),
            )
            .child(
                self.card()
                    .child(self.heading("performance-title", words::PERFORMANCE_PAGE.text()))
                    .children(of_performance),
            )
            .child(
                self.card()
                    .child(self.heading("services-title", words::SERVICES_PAGE.text()))
                    .children(of_services),
            )
            .child(
                self.card()
                    .child(self.heading("links-title", words::LINKS_PAGE.text()))
                    .children(of_links),
            )
            .child(self.history_card(of_history, cx))
            .child(self.log_card(cx))
            .child(self.kept_card(cx))
            .when(!locked, |d| {
                let reset = self.button(
                    "reset",
                    words::RESET.text(),
                    Region::Page,
                    cx,
                    |this, window, cx| this.ask(Question::Reset, window, cx),
                );
                d.child(
                    self.card()
                        .child(self.heading("reset-title", words::RESET.text()))
                        .child(self.faint("reset-what", words::RESET_WHAT.text()))
                        .child(div().flex().child(reset)),
                )
            })
    }

    fn item(&self, n: usize, item: &'static Item, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let value = self.settings.value(n);
        let locked = self.settings.is_locked();
        let default = words::DEFAULT_IS.with(&[&item.choices[item.default].name.text()]);
        let count = item.choices.len();
        let choices = item.choices.iter().enumerate().map(|(c, choice)| {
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
        let choices = choices.collect::<Vec<_>>();
        let name = item.name.text();
        let now = words::IS_NOW.with(&[&name, &item.choices[value].name.text()]);
        let unsaved = self.settings.is_unsaved(n);
        let mut about = format!("{} {default}", item.what.text());
        if unsaved {
            about = format!("{} {about}", words::UNSAVED.text());
        }
        div()
            .id(item.key)
            .role(Role::RadioGroup)
            .aria_label(if locked { now } else { name.clone() })
            .aria_description(about)
            .aria_size_of_set(count)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(name))
                    .when(unsaved, |d| {
                        d.child(
                            div()
                                .text_color(color(colors.danger))
                                .child(words::UNSAVED.text()),
                        )
                    }),
            )
            .child(
                div()
                    .text_color(color(colors.faint))
                    .child(item.what.text()),
            )
            .child(div().flex().flex_wrap().gap_1().children(choices))
            .child(
                div()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(default),
            )
    }

    /// The columns of the processes, which are a setting each.
    fn columns_item(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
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
        let title = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(name.clone()),
            )
            .when(unsaved, |d| {
                let word = div().text_color(color(colors.danger));
                d.child(word.child(words::UNSAVED.text()))
            });
        let faint = color(colors.faint);
        div()
            .id("processes-columns-set")
            .role(Role::Group)
            .aria_label(name)
            .aria_description(format!("{} {default}", words::COLUMNS_WHAT.text()))
            .flex()
            .flex_col()
            .gap_1()
            .child(title)
            .child(div().text_color(faint).child(words::COLUMNS_WHAT.text()))
            .child(div().flex().flex_wrap().gap_1().children(columns))
            .child(div().text_xs().text_color(faint).child(default))
    }

    fn log_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
        self.card()
            .child(self.heading("log-title", words::LOG.text()))
            .child(self.faint("log-what", words::LOG_WHAT.text()))
            .child(words_of("log-is", is))
            .child(div().flex().flex_wrap().gap_1().child(open).child(clear))
    }

    fn kept_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let kept = self.settings.kept();
        let is_empty = kept.is_some_and(<[_]>::is_empty);
        let clear = (!is_empty && !self.settings.is_locked()).then(|| {
            self.button(
                "kept-clear",
                words::KEPT_CLEAR.text(),
                Region::Page,
                cx,
                |this, window, cx| this.ask(Question::ClearKept, window, cx),
            )
        });
        let none = match kept {
            Some([]) => Some(words::KEPT_NONE),
            Some(_) => None,
            None => Some(words::UNAVAILABLE),
        };
        let lines: Vec<_> = kept
            .unwrap_or_default()
            .iter()
            .map(|name| {
                words_of(
                    format!("kept-{name}"),
                    format!(r"{}\{KEPT}\{name}", self.shown_as).into(),
                )
            })
            .collect();
        self.card()
            .child(self.heading("kept-title", words::KEPT.text()))
            .child(self.faint("kept-what", words::KEPT_WHAT.text()))
            .children(none.map(|none| words_of("kept-none", none.text())))
            .children(lines.into_iter().map(|l| div().child(l)))
            .children(clear.map(|c| div().flex().child(c)))
            .children(self.kept_records(cx))
    }

    /// The same of what the program had written down of what it switched off (SM-REQ-736).
    fn kept_records(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = vec![
            self.heading("records-title", words::RECORDS_KEPT.text())
                .into_any_element(),
            self.faint("records-what", words::RECORDS_KEPT_WHAT.text())
                .into_any_element(),
        ];
        let mut add = |id: String, word: SharedString| {
            all.push(div().child(words_of(id, word)).into_any_element());
        };
        let kept = match &self.startup.kept {
            Shown::Value(kept) if kept.is_empty() => {
                add("records-none".into(), words::KEPT_NONE.text());
                return all;
            }
            Shown::Value(kept) => &kept[..],
            Shown::Reading => {
                add("records-none".into(), words::LOADING.text());
                return all;
            }
            Shown::Unavailable(_) => {
                add("records-none".into(), words::UNAVAILABLE.text());
                &[]
            }
        };
        for name in kept {
            let path = format!(r"{}\{KEPT}\{name}", self.shown_as);
            add(format!("records-{name}"), path.into());
        }
        let clear = self.button(
            "records-clear",
            words::RECORDS_KEPT_CLEAR.text(),
            Region::Page,
            cx,
            |this, window, cx| this.ask(Question::ClearRecords, window, cx),
        );
        all.push(div().flex().child(clear).into_any_element());
        all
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
            |this, _, _| this.collect_info(),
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

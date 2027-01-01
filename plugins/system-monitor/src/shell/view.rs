//! How the window is drawn. All lengths are in the size of the text, which Windows may have at more than twice the usual
//! (SM-EDGE-114).

use std::panic::{catch_unwind, AssertUnwindSafe};

use gpui::accesskit::Live;
use gpui::prelude::*;
use gpui::{div, px, relative, rems, text, AnyElement, Context, Role, SharedString, Window};

use super::controls::{Kind, Region, CANCEL, CONFIRM, NOTICES, OTHER};
use super::links::OfLinks;
use super::services::OfServices;
use super::startup::OfStartup;
use super::*;
use crate::startup::change::Ask;
use crate::theme::color;

/// Narrower than this, in lengths of the text, the pages are listed at the top.
pub const NARROW: f32 = 46.;

/// A line of its own for a screen reader, by a name that is there once.
pub(super) fn words_of(name: impl Into<SharedString>, words: SharedString) -> gpui::Text {
    text!(id = name.into(), words)
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        self.controls.get_mut().begin();
        self.fit_search(window, cx);
        let narrow = window.viewport_size().width / window.rem_size() < NARROW;

        let list = self.list(narrow, cx);
        let notices = self.notices_view(cx);
        let page = self.page_view(window, cx);
        let popup = self.popup_view(window, cx);
        let question = self.question_view(window, cx);

        self.hears_keys(window);
        let focused = self.controls.get_mut().focused(window);
        let controls = self.controls.borrow();
        let instead = controls.instead(focused.as_ref(), |region| self.is_reached(region));
        drop(controls);
        if let Some(name) = instead {
            let handle = self.controls.get_mut().handle(name, cx);
            cx.defer_in(window, move |_, window, cx| window.focus(&handle, cx));
        }
        cx.on_next_frame(window, |this, window, cx| this.reveal(window, cx));
        self.said_is_drawn(cx);

        let content = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .children(notices)
            .child(page);
        div()
            // Without one none of the keys counts that are for wherever nobody types.
            .key_context("Shell")
            .size_full()
            .relative()
            .flex()
            .when(narrow, |d| d.flex_col())
            .bg(color(colors.paper))
            .text_color(color(colors.text))
            .font_family("Microsoft YaHei UI")
            .text_sm()
            .line_height(relative(1.5))
            .on_action(cx.listener(|_, _: &Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &Previous, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, w, cx| this.dismiss(w, cx)))
            .on_action(cx.listener(|this, _: &Find, w, cx| this.go_to_search(w, cx)))
            .on_action(cx.listener(|this, _: &CopyThis, w, cx| this.copy_usual(w, cx)))
            .on_action(
                cx.listener(|this, _: &Down, w, cx| match this.is_at_popup() {
                    true => w.focus_next(cx),
                    false => this.scroll(|_| px(-48.), w, cx),
                }),
            )
            .on_action(cx.listener(|this, _: &Up, w, cx| match this.is_at_popup() {
                true => w.focus_prev(cx),
                false => this.scroll(|_| px(48.), w, cx),
            }))
            .on_action(cx.listener(|this, _: &PageDown, w, cx| this.scroll(|h| -h / 2., w, cx)))
            .on_action(cx.listener(|this, _: &PageUp, w, cx| this.scroll(|h| h / 2., w, cx)))
            .on_action(cx.listener(|this, _: &Home, w, cx| this.scroll(|_| px(1e6), w, cx)))
            .on_action(cx.listener(|this, _: &End, w, cx| this.scroll(|_| px(-1e6), w, cx)))
            .child(list)
            .child(content)
            .children(popup)
            .children(question)
            .child(self.said_view())
    }
}

impl Shell {
    /// The pages, and the mark of an administrator, which is always to be seen (SM-REQ-107).
    fn list(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let tabs = PAGES.iter().enumerate();
        #[cfg(feature = "trial")]
        let tabs = tabs.filter(|(n, _)| *n > 1 || !crate::trial::wants("as-released"));
        let tabs = tabs.map(|(n, page)| {
            let page = *page;
            let kind = Kind::Tab(self.page == page);
            let go = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.go(page, window, cx)
            };
            self.control(page.key(), page.name().text(), kind, None, cx, go)
                .aria_position_in_set(n)
        });
        let tabs = div()
            .id("pages")
            .role(Role::TabList)
            .aria_label(words::PAGES.text())
            .aria_size_of_set(PAGES.len())
            .flex()
            .when(!narrow, |d| d.flex_col())
            .when(narrow, |d| d.flex_wrap())
            .gap_1()
            .children(tabs.collect::<Vec<_>>());
        let mark = self.elevated.then(|| {
            div()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(color(colors.edge))
                .text_xs()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(words_of("administrator", words::ADMINISTRATOR.text())),
                )
                .child(words_of(
                    "administrator-why",
                    words::ADMINISTRATOR_WHY.text(),
                ))
                .children(self.ends_although().then(|| {
                    let ends = words::ADMINISTRATOR_ENDS.text();
                    div().child(words_of("administrator-ends", ends))
                }))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(color(colors.side))
            .border_color(color(colors.line))
            .when(narrow, |d| d.w_full().border_b_1())
            .when(!narrow, |d| d.w(rems(12.)).h_full().border_r_1())
            .child(tabs)
            .children(mark)
    }

    fn notices_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let colors = self.colors();
        let notices = self.notices();
        if notices.is_empty() {
            return None;
        }
        // One without a button could not be scrolled to otherwise.
        let own = self.notices_are_long.then(|| {
            let mut controls = self.controls.borrow_mut();
            let handle = controls.part(NOTICES, Region::Notices, None, cx);
            handle.tab_stop(self.is_reached(Some(Region::Notices)))
        });
        let cards = notices.into_iter().map(|notice| {
            let key = notice.key;
            let buttons = notice.does.iter().map(|does| {
                let does = *does;
                let (name, label) = match does {
                    Does::Dismiss => ("dismiss", words::DISMISS.text()),
                    Does::Retry => ("retry", words::RETRY.text()),
                    Does::Choose(Pick::Defaults) => ("defaults", words::USE_DEFAULTS.text()),
                    Does::Choose(Pick::Previous) => ("previous", self.previous_label()),
                    Does::Each => ("each", words::END_EACH.text()),
                    Does::About => ("about", words::TO_ABOUT.text()),
                    Does::History => ("history", words::HISTORY_GO.text()),
                };
                self.button(
                    format!("{key}-{name}"),
                    label,
                    Region::Notices,
                    cx,
                    move |this, window, cx| this.does(does, key, window, cx),
                )
            });
            let buttons: Vec<_> = buttons.collect();
            div()
                .id(key)
                .role(Role::Note)
                .aria_label(notice.text.clone())
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(color(colors.edge))
                .bg(color(colors.notice))
                .flex()
                .flex_col()
                .gap_1()
                .child(div().px_1().child(notice.text))
                .when(!buttons.is_empty(), |d| {
                    d.child(div().flex().flex_wrap().gap_1().children(buttons))
                })
        });
        let cards = cards.collect::<Vec<_>>();
        Some(
            div()
                .id(NOTICES)
                .role(Role::Group)
                .aria_label(words::NOTICES.text())
                .when_some(own, |d, own| d.track_focus(&own))
                .border_2()
                .border_color(gpui::transparent_black())
                .focus(|d| d.border_color(color(colors.focus)))
                .flex_none()
                // The page stays in sight beside them.
                .max_h(relative(0.5))
                .overflow_y_scroll()
                .track_scroll(&self.notices_scroll)
                .p_3()
                .pb_0()
                .flex()
                .flex_col()
                .gap_2()
                .children(cards.into_iter().map(|c| c.flex_none())),
        )
    }

    fn previous_label(&self) -> SharedString {
        match &self.settings.state {
            State::Broken(b) => match b.previous {
                Offer::From(Some(at)) => {
                    let at = crate::time::text(system::local(at));
                    words::USE_PREVIOUS.with(&[&at])
                }
                _ => words::USE_PREVIOUS_UNDATED.text(),
            },
            _ => words::USE_PREVIOUS_UNDATED.text(),
        }
    }

    /// The page, or that it cannot be shown: what breaks one leaves the others and the settings alone (SM-REQ-109).
    fn page_view(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page;
        let made = if self.broken.contains(&page) {
            None
        } else {
            let seen = self.controls.borrow().count();
            let made = catch_unwind(AssertUnwindSafe(|| self.make(page, window, cx)));
            if made.is_err() {
                self.controls.get_mut().forget_after(seen);
                self.broke(page);
            }
            made.ok()
        };
        let made = made.unwrap_or_else(|| self.failed_view(page, cx));
        let is_split = self.is_split(window);
        div()
            .id("page")
            .role(Role::TabPanel)
            .aria_label(page.name().text())
            .flex_1()
            .min_h_0()
            // Its parts are scrolled each by itself.
            .when(!is_split, |d| {
                d.overflow_y_scroll().track_scroll(&self.page_scroll)
            })
            .map(|d| match page {
                Page::Performance if is_split => d.child(made),
                // As large as the window, and its list is scrolled by itself. In a small one the page is, too.
                Page::Processes | Page::Startup | Page::Services | Page::Links => d
                    .p_2()
                    .child(div().min_h_full().flex().flex_col().child(made)),
                _ => d
                    .p_4()
                    // The history has its items beside what is shown of one.
                    .child(
                        div()
                            .max_w(rems(if page == Page::History { 76. } else { 48. }))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(made),
                    ),
            })
    }

    fn make(&self, page: Page, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match page {
            #[cfg(feature = "trial")]
            Page::Trial => self.trial_page(cx).into_any_element(),
            #[cfg(feature = "trial")]
            Page::All => self.all_page(cx),
            Page::Processes => self.processes_page(window, cx),
            Page::Performance => self.performance_page(window, cx),
            Page::Startup => self.listed_page::<OfStartup>(window, cx),
            Page::Services => self.listed_page::<OfServices>(window, cx),
            Page::Links => self.listed_page::<OfLinks>(window, cx),
            Page::History => self.history_page(window, cx),
            Page::Settings => self.settings_page(cx).into_any_element(),
            Page::Privacy => self.privacy_page().into_any_element(),
            Page::About => self.about_page(cx).into_any_element(),
        }
    }

    fn failed_view(&self, page: Page, cx: &mut Context<Self>) -> AnyElement {
        let what = words::PAGE_FAILED.with(&[&page.name().text()]);
        let retry = self.button(
            "page-retry",
            words::RETRY.text(),
            Region::Page,
            cx,
            move |this, _, cx| this.retry_page(page, cx),
        );
        self.card()
            .child(self.heading("failed", what))
            .child(words_of("failed-why", words::PAGE_FAILED_WHY.text()))
            .child(div().flex().child(retry))
            .into_any_element()
    }

    fn question_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let colors = self.colors();
        let asking = self.asking.as_ref()?;
        let mut other = None;
        let of_history = match &asking.question {
            Question::History(asked) => Some(asked.words()),
            _ => None,
        };
        let ending = self.asked_to_end();
        let (title, what, confirm, cancel) = match &asking.question {
            Question::Reset => (
                words::RESET_ASK,
                words::RESET_ASK_WHAT.text(),
                Some(words::RESET),
                words::CANCEL,
            ),
            Question::ClearLog => (
                words::LOG_CLEAR_ASK,
                match &self.log {
                    Shown::Value(log) => {
                        words::LOG_CLEAR_WHAT.with(&[&log.files.to_string(), &length(log.bytes)])
                    }
                    _ => words::LOG_CLEAR_ALL.text(),
                },
                Some(words::LOG_CLEAR),
                words::CANCEL,
            ),
            Question::ClearKept => (
                words::KEPT_CLEAR_ASK,
                match self.settings.kept() {
                    Some(kept) => words::KEPT_CLEAR_WHAT.with(&[&kept.len().to_string()]),
                    None => words::KEPT_CLEAR_ALL.text(),
                },
                Some(words::KEPT_CLEAR),
                words::CANCEL,
            ),
            Question::ClearRecords => (
                words::RECORDS_KEPT_CLEAR_ASK,
                match &self.startup.kept {
                    Shown::Value(kept) => {
                        words::RECORDS_KEPT_CLEAR_WHAT.with(&[&kept.len().to_string()])
                    }
                    _ => words::KEPT_CLEAR_ALL.text(),
                },
                Some(words::RECORDS_KEPT_CLEAR),
                words::CANCEL,
            ),
            Question::Enable(of) => (
                words::SWITCH_ASK,
                match of.ask {
                    Ask::Changed => words::SWITCH_ASK_CHANGED.text(),
                    Ask::Unknown => words::SWITCH_ASK_UNKNOWN.text(),
                },
                Some(words::SWITCH_ON),
                words::CANCEL,
            ),
            Question::CopyInfo(_) => (
                words::INFO_ASK,
                words::INFO_ASK_WHAT.text(),
                Some(words::COPY),
                words::CANCEL,
            ),
            Question::CopyCommand(of) => {
                let (what, confirm, marked) = of.words();
                other = marked;
                (words::COPY_COMMAND_ASK, what, confirm, words::CANCEL)
            }
            // Its words are not the same each time.
            Question::History(_) => (
                words::HISTORY,
                of_history
                    .as_ref()
                    .map_or_else(SharedString::default, |w| w[1].clone()),
                Some(words::HISTORY_CLEAR),
                words::CANCEL,
            ),
            Question::End => (
                words::END_PROCESS,
                words::END_WHAT.text(),
                Some(words::END_CONFIRM),
                words::CANCEL,
            ),
            Question::Leave(why) => {
                let names: Vec<_> = self
                    .settings
                    .unsaved()
                    .iter()
                    .map(|w| w.text().to_string())
                    .collect();
                let names = names.join(&words::LIST.text());
                let what = words::LEAVE_WHAT.with(&[&why.why(), &names]);
                (words::LEAVE_ASK, what, Some(words::LEAVE), words::BACK)
            }
        };
        let info = match &asking.question {
            Question::CopyInfo(info) => Some(info.clone()),
            _ => None,
        };
        let info = info.map(|info| {
            let lines = info
                .split('\n')
                .map(|l| div().child(SharedString::from(l.to_owned())));
            div()
                .id("info")
                .role(Role::Document)
                .aria_label(words::INFO_TEXT.text())
                .aria_value(info.clone())
                .p_2()
                .border_1()
                .border_color(color(colors.line))
                .bg(color(colors.paper))
                .text_xs()
                .children(lines.collect::<Vec<_>>())
        });
        let command = match &asking.question {
            Question::Enable(of) => Some(&of.command),
            _ => None,
        };
        let command = command.map(|command| {
            div()
                .id("question-command")
                .role(Role::Document)
                .aria_label(words::SWITCH_ASK_COMMAND.text())
                .aria_value(command.spoken())
                .p_2()
                .border_1()
                .border_color(color(colors.line))
                .bg(color(colors.paper))
                .child(
                    div()
                        .text_xs()
                        .text_color(color(colors.faint))
                        .child(words::SWITCH_ASK_COMMAND.text()),
                )
                .child(self.long_text(command))
        });
        let cancel = self.button(
            CANCEL,
            cancel.text(),
            Region::Question,
            cx,
            |this, window, cx| this.cancel(window, cx),
        );
        // A key that was down before the question came up is no answer to it, not even this one (SM-REQ-515).
        let cancel = cancel.capture_key_down(|event, window, _| {
            if event.is_held && presses(&event.keystroke) {
                window.prevent_default();
            }
        });
        let answer = |name, word: Word, cx: &mut Context<Self>| {
            let is_other = name == OTHER;
            let (label, why) = match (&ending, &of_history) {
                (Some(ending), _) => (ending.confirm.clone(), ending.why_not.clone()),
                (None, Some(words)) => (words[2].clone(), None),
                (None, None) => (word.text(), None),
            };
            let button = self.button_or_why(
                name,
                label,
                why,
                Region::Question,
                cx,
                move |this, window, cx| this.confirm(is_other, window, cx),
            );
            // The press counts by when it began: one that was held down as the question came up is not an answer to it.
            button
                .capture_any_mouse_down(cx.listener(|this, event, _, _| {
                    this.arm(|armed, is_ready| armed.pointer_down(event, is_ready));
                }))
                .capture_any_mouse_up(cx.listener(|this, event, _, _| {
                    this.arm(|armed, _| armed.pointer_up(event));
                }))
                .capture_key_down(cx.listener(|this, event, _, _| {
                    this.arm(|armed, is_ready| armed.key_down(event, is_ready));
                }))
                .capture_key_up(cx.listener(|this, event, _, _| {
                    this.arm(|armed, _| armed.key_up(event));
                }))
        };
        let other = other.map(|word| answer(OTHER, word, cx));
        let confirm = confirm.map(|word| answer(CONFIRM, word, cx));
        let title = match &asking.question {
            Question::CopyCommand(of) => title.with(&[&of.name]),
            Question::Enable(of) => title.with(&[&of.name]),
            Question::History(_) => of_history
                .as_ref()
                .map_or_else(|| title.text(), |w| w[0].clone()),
            _ => title.text(),
        };
        let title = ending.as_ref().map_or(title, |e| e.title.clone());
        let whole = format!("{title} {what}");
        // Narrator says the name of a dialog as it comes up, and not what describes it: of what is to be ended, all.
        let name = match &ending {
            Some(ending) => format!("{title}{} {what}", ending.spoken).into(),
            None => title.clone(),
        };
        let lines = self.ends_lines(window, cx);
        let is_ending = lines.is_some();
        let frame = div()
            .id("question")
            .role(Role::AlertDialog)
            .aria_label(name)
            .aria_description(whole)
            .a11y_synthetic_children(|b| b.parent_node().set_modal())
            .occlude()
            .w(rems(if is_ending { 38. } else { 30. }))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .flex()
            .flex_col()
            .map(|d| match is_ending {
                true => d.p_3().gap_2(),
                false => d.p_4().gap_3(),
            })
            .rounded_lg()
            .border_1()
            .border_color(color(colors.edge))
            .bg(color(colors.card))
            .child(
                div()
                    .id("question-text")
                    // What is asked stays in sight, and what it is about is scrolled below it (SM-EDGE-508).
                    .map(|d| match is_ending {
                        true => d.flex_none(),
                        false => d.flex_1().min_h_0(),
                    })
                    .overflow_y_scroll()
                    .track_scroll(&self.question_scroll)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.heading("question-title", title))
                    .child(words_of("question-what", what))
                    .children(info)
                    .children(command),
            )
            .children(lines)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .child(cancel)
                    .children(other)
                    .children(confirm),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(0.4))
                .occlude()
                .child(frame),
        )
    }

    /// Nothing to be seen: what a screen reader reads out when it changes, wherever the keyboard is (SM-REQ-114).
    fn said_view(&self) -> impl IntoElement {
        let said = self.aloud.said();
        div()
            .id("said")
            .role(Role::Status)
            // Without a name nothing is read out, not even an empty text.
            .when(!said.is_empty(), |d| d.aria_label(said.clone()))
            .a11y_synthetic_children(|b| b.parent_node().set_live(Live::Polite))
            .absolute()
            .bottom_0()
            .left_0()
            .size(px(1.))
    }

    pub(super) fn card(&self) -> gpui::Div {
        let colors = self.colors();
        div()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(color(colors.line))
            .bg(color(colors.card))
    }

    pub(super) fn heading(&self, name: &'static str, words: SharedString) -> impl IntoElement {
        div()
            .id(name)
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(words.clone())
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(words)
    }
}

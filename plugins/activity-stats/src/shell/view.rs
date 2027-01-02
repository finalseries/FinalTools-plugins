//! How the window is drawn. All lengths are in the size of the text, which Windows may have at more than twice the usual
//! (AS-EDGE-116).

use std::panic::{catch_unwind, AssertUnwindSafe};

use gpui::accesskit::{Action, Live};
use gpui::prelude::*;
use gpui::{
    div, img, px, relative, rems, rgb, text, AnyElement, Context, FontWeight, Role, SharedString,
    Window, WindowControlArea,
};

use super::controls::{faced, round, together, Kind, Region, CANCEL, CONFIRM, NOTICES};
use super::icons::{self, icon, own};
use super::*;
use crate::theme::{color, font};

/// How high the bar at the top is, and how wide a button of the window. In lengths of the text, as all widths here.
const TOP: f32 = 3.5;
const CAPTION: f32 = 2.75;
/// Less high than this it is low: what is never scrolled otherwise would leave nothing of the page.
const LOW: f32 = 26.;
/// The room at both sides of a page.
const PAGE: f32 = 1.4;

/// A line of its own for a screen reader, by a name that is there once.
pub(super) fn words_of(name: impl Into<SharedString>, words: SharedString) -> gpui::Text {
    text!(id = name.into(), words)
}

/// The sign of it, the same as the icon in the taskbar has.
fn sign(of: State) -> &'static str {
    match of {
        State::NotStarted => icons::not_started,
        State::Recording => icons::recording,
        State::Paused => icons::paused,
        State::Unable => icons::unable,
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        self.controls.get_mut().begin();
        self.is_low = window.viewport_size().height / window.rem_size() < LOW;
        let top = self.top(window, cx);
        let state = self.state_view(cx).into_any_element();
        let more = self.is_low.then(|| self.more_view(cx).into_any_element());
        let notices = self.notices_view(cx).map(|n| n.into_any_element());
        let (made, is_made) = self.made_page(cx);
        // Nobody is asked about what they cannot read.
        let answers =
            (is_made && self.welcomes()).then(|| self.welcome_answers(cx).into_any_element());
        let rest: Vec<_> = match self.is_low {
            true => {
                let above = more.into_iter().chain(notices).collect();
                vec![state, self.page_view(above, made, answers, cx)]
            }
            false => {
                let page = self.page_view(Vec::new(), made, None, cx);
                let above = [Some(state), notices].into_iter().flatten();
                above.chain([page]).chain(answers).collect()
            }
        };
        let question = self.question_view(cx);

        let controls = self.controls.borrow();
        let focused = controls.focused(window);
        let instead = controls.instead(focused.as_ref(), |region| self.is_reached(region));
        drop(controls);
        if let Some(name) = instead {
            let handle = self.controls.get_mut().handle(name, cx);
            cx.defer_in(window, move |_, window, cx| window.focus(&handle, cx));
        }
        cx.on_next_frame(window, |this, window, cx| this.reveal(window, cx));
        self.said_is_drawn(cx);

        div()
            .key_context("Shell")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(color(colors.paper))
            .text_color(color(colors.text))
            .font(font())
            .text_size(rems(0.8125))
            .line_height(relative(1.5))
            .on_action(cx.listener(|_, _: &Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &Previous, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, w, cx| this.cancel(w, cx)))
            .on_action(cx.listener(|this, _: &Down, w, cx| this.scroll(|_| px(-48.), w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| this.scroll(|_| px(48.), w, cx)))
            .on_action(cx.listener(|this, _: &PageDown, w, cx| this.scroll(|h| -h * 0.8, w, cx)))
            .on_action(cx.listener(|this, _: &PageUp, w, cx| this.scroll(|h| h * 0.8, w, cx)))
            .on_action(cx.listener(|this, _: &Home, w, cx| this.scroll(|_| px(1e6), w, cx)))
            .on_action(cx.listener(|this, _: &End, w, cx| this.scroll(|_| px(-1e6), w, cx)))
            .child(top)
            .children(rest)
            .children(question)
            .child(self.said_view())
    }
}

/// How wide so many characters are at most, in lengths of the text: most are as wide as they are high.
fn long(text: &str) -> f32 {
    let of = |c: char| if c.is_ascii() { 0.47 } else { 0.84 };
    text.chars().map(of).sum()
}

impl Shell {
    /// The bar by which the window is moved: its name, the pages, and its own buttons. Where there is no room for the pages
    /// they have lines of their own below it.
    fn top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let wide = window.viewport_size().width / window.rem_size();
        let name = words::NAME.text();
        let pages: f32 = PAGES.iter().map(|p| long(&p.name().text()) + 1.7).sum();
        // As much at the left as at the right, so that the pages are in the middle.
        let side = f32::max(3. * CAPTION, 3.6 + long(&name)) + 0.5;
        let is_below = wide < pages + 2. * side;
        let tabs = PAGES.iter().enumerate().map(|(n, page)| {
            let page = *page;
            let kind = Kind::Tab(self.page == page);
            let go = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.go(page, window, cx)
            };
            self.control(page.key(), page.name().text(), kind, None, cx, go)
                .aria_position_in_set(n)
        });
        let tabs = together(colors)
            .id("pages")
            .role(Role::TabList)
            .aria_label(words::PAGES.text())
            .aria_size_of_set(PAGES.len())
            .occlude()
            .children(tabs.collect::<Vec<_>>());
        let name = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(img(own()).size(rems(1.5)).flex_none())
            .child(
                div()
                    .truncate()
                    .text_size(rems(0.875))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            );
        let (above, below) = match is_below {
            true => (None, Some(tabs)),
            false => (Some(tabs), None),
        };
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(TOP))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(div().flex_1().min_w_0().pl(rems(1.1)).child(name))
                    .children(above.map(|tabs| div().flex_none().child(tabs)))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .justify_end()
                            .child(self.captions(window, cx)),
                    ),
            )
            .children(below.map(|tabs| div().flex().px(rems(PAGE)).pb_2().child(tabs)))
    }

    /// Windows itself does what they do, by where they are. Only a screen reader presses them here.
    fn captions(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let is_large = window.is_maximized();
        let (size, picture) = match is_large {
            true => (words::AS_BEFORE, icons::as_before),
            false => (words::MAXIMIZE, icons::larger),
        };
        let all = [
            (WindowControlArea::Min, words::MINIMIZE, icons::smaller),
            (WindowControlArea::Max, size, picture),
            (WindowControlArea::Close, words::CLOSE, icons::close),
        ];
        let buttons = all.map(|(area, word, picture)| {
            let press = cx.listener(move |this, _: &(), window, _| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                _ => {
                    if this.may_close(window) {
                        window.remove_window();
                    }
                }
            });
            div()
                .id(("caption", picture.len()))
                .role(Role::Button)
                .aria_label(word.text())
                .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
                .window_control_area(area)
                .occlude()
                .w(rems(CAPTION))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(|d| match area {
                    WindowControlArea::Close => d.bg(rgb(0xc42b1c)),
                    _ => d.bg(color(colors.fill)),
                })
                .child(icon(picture, 0.8, color(colors.text)))
        });
        div().h_full().flex().children(buttons)
    }

    /// That something needs attention, if it does.
    fn attention(&self) -> Option<gpui::Div> {
        let colors = self.colors();
        self.now.needs_attention().then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(color(colors.attention))
                .child(icon(icons::attention, 1.1, color(colors.attention)))
                .child(words_of("attention", words::ATTENTION.text()))
        })
    }

    fn end_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.control(
            "end",
            words::END.text(),
            Kind::Button,
            self.beside(),
            cx,
            |this, _, _| this.say(ToResident::End),
        )
    }

    /// What is beside the state where there is room for it.
    fn more_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(rems(PAGE))
            .pb_2()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .children(self.attention())
            .child(div().flex_1())
            .child(self.end_button(cx))
    }

    /// Whether it is recorded, and what changes that: on every page, and never scrolled away (AS-REQ-109, 111). In a low window
    /// there is nothing else with it, so that something of the page is in sight as well.
    fn state_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let is_low = self.is_low;
        let state = self.now.state;
        let name = words::of_state(state).text();
        // It is answered on the first page, with what that says in sight.
        let switch = (!self.now.welcome).then(|| {
            let label = words::of_switch(state).text();
            let shown = match is_low {
                true => words::of_switch_short(state).text(),
                false => label.clone(),
            };
            self.pressable(
                "switch".into(),
                Role::Button,
                label,
                None,
                cx,
                |this, _, _| this.switch(),
            )
            .child(faced(shown, Kind::Main, colors))
        });
        let attention = if is_low { None } else { self.attention() };
        let end = (!is_low).then(|| self.end_button(cx));
        let is = div()
            .id("state")
            .role(Role::Group)
            .aria_label(words::STATE_IS.with(&[&name]))
            .flex()
            .items_center()
            .gap_2()
            .child(icon(sign(state), 1.15, color(colors.text)))
            .child(
                div()
                    .text_size(rems(if is_low { 0.8125 } else { 0.9375 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            );
        let below = if is_low { 0.4 } else { 0.9 };
        div().flex_none().px(rems(PAGE)).pb(rems(below)).child(
            self.ground()
                .px(rems(if is_low { 0.7 } else { 1. }))
                .py(rems(if is_low { 0.2 } else { 0.5 }))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_1()
                .child(is)
                .children(attention)
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(switch)
                        .children(end),
                ),
        )
    }

    fn notices_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let colors = self.colors();
        let notices = self.notices();
        if notices.is_empty() {
            return None;
        }
        // One without a button could not be scrolled to otherwise.
        let is_low = self.is_low;
        let own = (self.notices_are_long && !is_low).then(|| {
            let mut controls = self.controls.borrow_mut();
            let handle = controls.part(NOTICES, Region::Notices, None, cx);
            handle.tab_stop(self.is_reached(Some(Region::Notices)))
        });
        let cards = notices.into_iter().map(|notice| {
            let key = notice.key;
            let buttons = notice.does.iter().map(|does| {
                let does = *does;
                let (name, label) = match does {
                    Does::Dismiss => ("dismiss", words::DISMISS),
                    Does::Continue => ("continue", words::CONTINUE),
                    Does::KeepPaused => ("keep-paused", words::KEEP_PAUSED),
                    Does::Allow => ("allow", words::ALLOW),
                    Does::UseCopy => ("use-copy", words::USE_COPY),
                    Does::StartAnew => ("start-anew", words::START_ANEW),
                    Does::Later => ("later", words::LATER),
                    Does::Choose => ("choose", words::CHOOSE),
                    Does::ClockIsRight => ("clock-is-right", words::CLOCK_RIGHT),
                };
                self.button(
                    format!("{key}-{name}"),
                    label.text(),
                    self.beside().unwrap_or(Region::Notices),
                    cx,
                    move |this, window, cx| this.does(does, key, window, cx),
                )
            });
            let buttons: Vec<_> = buttons.collect();
            let mark = notice
                .is_problem
                .then(|| icon(icons::attention, 1.2, color(colors.attention)));
            let is_problem = notice.is_problem;
            div()
                .id(key)
                .role(Role::Note)
                .aria_label(notice.whole())
                .flex_none()
                .p_2()
                .rounded(rems(0.75))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
                .bg(color(colors.notice))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div().px_1().flex().gap_2().children(mark).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .when(is_problem, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .child(notice.title),
                            )
                            .children(notice.what),
                    ),
                )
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
                .when(!is_low, |d| {
                    d.max_h(relative(0.4))
                        .overflow_y_scroll()
                        .track_scroll(&self.notices_scroll)
                })
                .px(rems(PAGE - 0.15))
                .mb(rems(0.9))
                .flex()
                .flex_col()
                .gap_2()
                .children(cards),
        )
    }

    /// The page, or that it cannot be shown: what breaks one leaves the others and the recording alone (AS-REQ-128).
    /// And whether it is the page.
    fn made_page(&mut self, cx: &mut Context<Self>) -> (AnyElement, bool) {
        let page = self.page;
        if !self.broken.contains(&page) {
            let seen = self.controls.borrow().count();
            match catch_unwind(AssertUnwindSafe(|| self.make(page, cx))) {
                Ok(made) => return (made, true),
                Err(_) => {
                    self.controls.get_mut().forget_after(seen);
                    self.broke(page);
                }
            }
        }
        (self.failed_view(page, cx), false)
    }

    /// With what is scrolled together with it in a low window.
    fn page_view(
        &self,
        above: Vec<AnyElement>,
        made: AnyElement,
        below: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        // A page of text alone is scrolled with the keyboard as well.
        let own = {
            let mut controls = self.controls.borrow_mut();
            let handle = controls.part("page", Region::Page, None, cx);
            handle.tab_stop(self.is_reached(Some(Region::Page)))
        };
        div()
            .id("page")
            .role(Role::TabPanel)
            .aria_label(self.page.name().text())
            .track_focus(&own)
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|d| d.border_color(color(colors.focus)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.page_scroll)
            .children(above)
            .child(
                div().px(rems(PAGE - 0.15)).pb_4().child(
                    div()
                        .w_full()
                        .mx_auto()
                        .max_w(rems(46.))
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(made),
                ),
            )
            .children(below)
            .into_any_element()
    }

    /// That of what is beside the page, which is scrolled only in a low window.
    fn beside(&self) -> Option<Region> {
        self.is_low.then_some(Region::Page)
    }

    fn make(&self, page: Page, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(feature = "trial")]
        assert!(!crate::trial::wants("page-fails"), "the page is to fail");
        match page {
            Page::Overview if self.now.welcome => self.welcome_page(cx).into_any_element(),
            Page::Overview => self.overview_page().into_any_element(),
            Page::Settings => self.settings_page(cx).into_any_element(),
            Page::Privacy => self.privacy_page().into_any_element(),
            Page::About => self.about_page().into_any_element(),
        }
    }

    /// What is asked first is in sight.
    fn welcomes(&self) -> bool {
        self.now.welcome && self.page == Page::Overview
    }

    /// The answers to the first page. They stay in sight however long that is.
    fn welcome_answers(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let not_now = words::NOT_NOW.text();
        let not_now = self.control(
            "not-now",
            not_now,
            Kind::Button,
            self.beside(),
            cx,
            |this, _, _| this.say(ToResident::NotNow),
        );
        let start = words::START.text();
        let start = self.control(
            "start",
            start,
            Kind::Main,
            self.beside(),
            cx,
            |this, _, _| {
                let with_host = this.with_host;
                this.say(ToResident::Start { with_host })
            },
        );
        div()
            .flex_none()
            .px(rems(PAGE))
            .py_3()
            .border_t_1()
            .border_color(color(colors.line))
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_1()
            .child(not_now)
            .child(start)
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
            .child(words_of("failed-why", words::PAGE_FAILED_WHAT.text()))
            .child(div().flex().child(retry))
            .into_any_element()
    }

    /// The copies there are, of which one is chosen.
    fn copies_view(
        &self,
        copies: &[Copied],
        chosen: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.colors();
        let rows = copies.iter().enumerate().map(|(n, copy)| {
            let number = copy.number;
            let used = [copy.used / 3600, copy.used / 60 % 60].map(|n| n.to_string());
            let used = words::HOURS.with(&[&used[0], &used[1]]);
            let of = [copy.days, copy.keys, copy.clicks].map(|n| n.to_string());
            let made = when(copy.made);
            let label = words::COPY_IS.with(&[&made, &of[0], &of[1], &of[2], &used]);
            let is_chosen = number == chosen;
            self.pressable(
                format!("copy-{number}").into(),
                Role::RadioButton,
                label.clone(),
                Some(Region::Choices),
                cx,
                move |this, _, cx| this.choose_copy(number, cx),
            )
            .aria_toggled(is_chosen.into())
            .aria_position_in_set(n)
            .child(
                div()
                    .px(rems(0.3))
                    .py(rems(0.15))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(round(is_chosen, colors))
                    .child(div().flex_1().min_w_0().child(label)),
            )
        });
        div()
            .id("copies")
            .role(Role::RadioGroup)
            .aria_label(words::COPIES.text())
            .aria_size_of_set(copies.len())
            .flex()
            .flex_col()
            .gap_1()
            .children(rows.collect::<Vec<_>>())
    }

    /// What is asked, what comes of it, and the two answers, of which the first changes nothing.
    fn asked(&self, question: &Question) -> (Word, Vec<SharedString>, Word, Word, Kind) {
        // Where there is nothing any more, nothing stays.
        let is_missing = self.now.problems.contains(&Problem::StatsMissing);
        let stay = (!is_missing).then(|| words::FILES_STAY.with(&[&self.shown_as]));
        let (title, what, cancel, confirm, kind) = match question {
            Question::ClearLog => (
                words::LOG_ASK,
                words::LOG_ASK_WHAT.text(),
                words::CANCEL,
                words::LOG_CONFIRM,
                Kind::Warns,
            ),
            Question::CopyInfo(_) => (
                words::INFO_ASK,
                words::INFO_ASK_WHAT.text(),
                words::CANCEL,
                words::COPY,
                Kind::Button,
            ),
            Question::UseCopy(copies, chosen) => {
                let chosen = copies.iter().find(|c| c.number == *chosen);
                let made = chosen.map(|c| when(c.made)).unwrap_or_default();
                (
                    words::COPY_ASK,
                    words::COPY_ASK_WHAT.with(&[&made]),
                    words::CANCEL,
                    words::COPY_CONFIRM,
                    Kind::Button,
                )
            }
            Question::StartAnew => (
                words::ANEW_ASK,
                words::ANEW_ASK_WHAT.text(),
                words::CANCEL,
                words::ANEW_CONFIRM,
                Kind::Button,
            ),
            Question::Leave((from, to)) => (
                words::LEAVE_ASK,
                words::LEAVE_ASK_WHAT.with(&[&when(*from), &when(*to)]),
                words::RETURN,
                words::ABANDON,
                Kind::Warns,
            ),
        };
        let stay = stay.filter(|_| matches!(question, Question::UseCopy(..) | Question::StartAnew));
        let what = [Some(what), stay].into_iter().flatten().collect();
        (title, what, cancel, confirm, kind)
    }

    fn question_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let colors = self.colors();
        let asking = self.asking.as_ref()?;
        let (title, what, cancel, confirm, kind) = self.asked(&asking.question);
        let title = title.text();
        let whole = format!("{title} {}", what.join(" "));
        let lines = what.into_iter().enumerate();
        let what: Vec<_> = lines
            .map(|(n, line)| div().child(words_of(format!("question-what-{n}"), line)))
            .collect();
        let copies = match &asking.question {
            Question::UseCopy(copies, chosen) => Some(self.copies_view(copies, *chosen, cx)),
            _ => None,
        };
        let info = match &asking.question {
            Question::CopyInfo(info) => Some(info.clone()),
            _ => None,
        };
        let info = info.map(|info| {
            let lines = info.split('\n').map(|l| div().child(l.to_owned()));
            div()
                .id("info")
                .role(Role::Document)
                .aria_label(words::INFO_TEXT.text())
                .aria_value(info.clone())
                .p_3()
                .rounded(rems(0.6))
                .border_1()
                .border_color(color(colors.line))
                .bg(color(colors.paper))
                .text_xs()
                .children(lines.collect::<Vec<_>>())
        });
        // The one the keyboard is at is the one that stands out.
        let region = Some(Region::Question);
        let cancel = cancel.text();
        let cancel = self.control(
            CANCEL,
            cancel,
            Kind::Main,
            region,
            cx,
            |this, window, cx| this.cancel(window, cx),
        );
        // A key that was down before the question came up is no answer to it, not even this one.
        let cancel = cancel.capture_key_down(|event, window, _| {
            if event.is_held && presses(&event.keystroke) {
                window.prevent_default();
            }
        });
        let confirm = confirm.text();
        let confirm = self.control(CONFIRM, confirm, kind, region, cx, |this, window, cx| {
            this.confirm(window, cx)
        });
        // The press counts by when it began: one that was held down as the question came up is not an answer to it.
        let confirm = confirm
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
            }));
        let edge = match colors.contrast {
            true => colors.edge,
            false => colors.line,
        };
        let frame = div()
            .id("question")
            .role(Role::AlertDialog)
            .aria_label(title.clone())
            .aria_description(whole)
            .a11y_synthetic_children(|b| b.parent_node().set_modal())
            .occlude()
            .w(rems(30.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .flex()
            .flex_col()
            .p_5()
            .gap_4()
            .rounded(rems(1.25))
            .border_1()
            .border_color(color(edge))
            .bg(color(colors.card))
            .shadow_xl()
            .child(
                div()
                    .id("question-text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.question_scroll)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.heading("question-title", title))
                    .children(what)
                    .children(copies)
                    .children(info),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .child(cancel)
                    .child(confirm),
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

    /// Nothing to be seen: what a screen reader reads out when it changes, wherever the keyboard is (AS-REQ-139).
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

    /// What belongs together, on a ground of its own.
    pub(super) fn card(&self) -> gpui::Div {
        self.ground().p_4().flex().flex_col().gap_3()
    }

    pub(super) fn ground(&self) -> gpui::Div {
        let colors = self.colors();
        div()
            .rounded(rems(0.875))
            .bg(color(colors.card))
            .map(|d| match colors.contrast {
                true => d.border_1().border_color(color(colors.line)),
                false => d.shadow_xs(),
            })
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

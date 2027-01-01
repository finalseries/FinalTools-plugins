//! How the window is drawn. All lengths are in the size of the text, which Windows may have at more than twice the usual
//! (SM-EDGE-114).

use std::panic::{catch_unwind, AssertUnwindSafe};

use gpui::accesskit::{Action, Live};
use gpui::prelude::*;
use gpui::{
    div, img, linear_color_stop, linear_gradient, px, relative, rems, rgb, text, AnyElement,
    Context, FontWeight, Role, SharedString, Window, WindowControlArea,
};

use super::controls::{switched_off, together, Kind, Region, CANCEL, CONFIRM, NOTICES, OTHER};
use super::icons::{self, icon, own};
use super::links::OfLinks;
use super::services::OfServices;
use super::startup::OfStartup;
use super::*;
use crate::startup::change::Ask;
use crate::theme::{color, font};

/// The pages about the program itself have one place among the others.
const ITSELF: [Page; 3] = [Page::Settings, Page::Privacy, Page::About];

/// How high the bar at the top is, and how wide a button of the window. In lengths of the text, as all widths here.
const TOP: f32 = 3.5;
const CAPTION: f32 = 2.75;
/// The room at both sides of a page.
pub(super) const PAGE: f32 = 1.4;

/// How the pages are at the top, from the most room to the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Room {
    /// With the name of the program at the left.
    All,
    NoName,
    /// Without their pictures.
    Plain,
    /// In lines of their own.
    Below,
}

/// A line of its own for a screen reader, by a name that is there once.
pub(super) fn words_of(name: impl Into<SharedString>, words: SharedString) -> gpui::Text {
    text!(id = name.into(), words)
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        self.controls.get_mut().begin();
        self.fit_search(window, cx);
        let top = self.top(window, cx);
        let itself = ITSELF.contains(&self.page).then(|| self.itself(cx));
        let mark = self.administrator_view();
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
            .children(mark)
            .children(notices)
            .children(itself)
            .child(page);
        div()
            // Without one none of the keys counts that are for wherever nobody types.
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
            .child(top)
            .child(content)
            .children(popup)
            .children(question)
            .child(self.said_view())
    }
}

/// How wide so many characters are at most, in lengths of the text: most are as wide as they are high.
fn long(text: &str) -> f32 {
    let of = |c: char| if c.is_ascii() { 0.47 } else { 0.84 };
    text.chars().map(of).sum()
}

/// `beside` is how wide what is at the name is.
fn room(wide: f32, name: &str, beside: f32, pages: &[Page]) -> Room {
    let names: f32 = pages.iter().map(|p| long(&p.name().text())).sum();
    let count = pages.len() as f32;
    let (plain, pictures) = (names + count * 1.8, names + count * 3.3);
    // At the right, and as much at the left so that the pages are in the middle.
    let right = 2.5 + 3. * CAPTION;
    let left = 1.1 + 1.5 + 0.5 + long(name) + beside + 1.;
    match wide {
        _ if wide >= pictures + 2. * f32::max(right, left) => Room::All,
        _ if wide >= pictures + 3. + right => Room::NoName,
        _ if wide >= plain + 3. + right => Room::Plain,
        _ => Room::Below,
    }
}

/// The picture of a page on its own colour.
pub(super) fn tile(page: Page, size: f32) -> gpui::Div {
    let (name, from, to) = match page {
        Page::Overview => (icons::overview, 0x7f97ff, 0x4d4bd6),
        Page::Processes => (icons::processes, 0x4aa8ff, 0x0a6cff),
        Page::Performance => (icons::performance, 0x5fe07f, 0x17a647),
        Page::History => (icons::history, 0xffb84d, 0xf27a00),
        Page::Startup => (icons::startup, 0xc08bff, 0x7a3dff),
        Page::Services => (icons::services, 0xa9adb8, 0x6b707d),
        Page::Links => (icons::links, 0x5ad8e6, 0x0093b8),
        _ => (icons::more, 0xa2a2aa, 0x66666e),
    };
    badge_of(name, (from, to), size)
}

pub(super) fn badge_of(name: &'static str, (from, to): (u32, u32), size: f32) -> gpui::Div {
    let stop = |of: u32, at| linear_color_stop(color(of), at);
    div()
        .size(rems(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(size * 0.29))
        .bg(linear_gradient(180., stop(from, 0.), stop(to, 1.)))
        .child(icon(name, size * 0.62, gpui::white()))
}

impl Shell {
    /// The bar by which the window is moved: its name, the pages, and its own buttons.
    fn top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let pages = PAGES.iter().filter(|p| !ITSELF.contains(p));
        #[cfg(feature = "trial")]
        let pages = pages.filter(|p| {
            !matches!(p, Page::Trial | Page::All) || !crate::trial::wants("as-released")
        });
        let pages: Vec<Page> = pages.copied().collect();
        let wide = window.viewport_size().width / window.rem_size();
        let name = title(self.elevated);
        let badge = self.reader_badge();
        let beside = match badge {
            Some(_) => 2.4 + long(&words::READER_BADGE.text()),
            None => 0.,
        };
        let room = room(wide, &name, beside, &pages);
        let has_name = matches!(room, Room::All | Room::Below);
        let tabs = pages.iter().enumerate().map(|(n, page)| {
            self.tab(*page, room < Room::Plain, cx)
                .aria_position_in_set(n)
        });
        let tabs = together(colors)
            .id("pages")
            .role(Role::TabList)
            .aria_label(words::PAGES.text())
            .aria_size_of_set(pages.len())
            .occlude()
            .children(tabs.collect::<Vec<_>>());
        let gear = self.gear(cx);
        let name = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(img(own()).size(rems(1.5)).flex_none())
            .when(has_name, |d| {
                let of = div().truncate().text_size(rems(0.875));
                d.child(of.font_weight(FontWeight::SEMIBOLD).child(name))
                    .children(badge)
            });
        let (above, below) = match room {
            Room::Below => (None, Some(tabs)),
            _ => (Some(tabs), None),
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
                            .items_center()
                            .justify_end()
                            .gap_1()
                            // However close the pages come, it does not touch them.
                            .child(div().ml(rems(0.5)).child(gear))
                            .child(self.captions(window, cx)),
                    ),
            )
            .children(below.map(|tabs| div().flex().px_2().pb_2().child(tabs)))
    }

    fn tab(
        &self,
        page: Page,
        has_picture: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let colors = self.colors();
        let is_shown = self.page == page;
        let name = page.name().text();
        let picture = has_picture.then(|| tile(page, 1.3));
        let on_it = match (is_shown, colors.contrast) {
            (true, true) => colors.on_chosen,
            (true, false) => colors.text,
            _ => colors.faint,
        };
        let behind = match colors.contrast {
            true => colors.chosen,
            false => colors.raised,
        };
        let face = div()
            .h(rems(1.95))
            .px(rems(0.7))
            .when(has_picture, |d| d.pl(rems(0.4)))
            .flex()
            .items_center()
            .gap(rems(0.45))
            .rounded(rems(0.56))
            .text_color(color(on_it))
            .when(is_shown, |d| {
                d.bg(color(behind)).font_weight(FontWeight::SEMIBOLD)
            })
            .when(is_shown && !colors.contrast, |d| d.shadow_sm())
            .when(!is_shown, |d| d.hover(|d| d.text_color(color(colors.text))))
            .children(picture)
            .child(name.clone());
        let go = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            this.go(page, window, cx)
        };
        self.pressable(page.key().into(), Role::Tab, name, None, cx, go)
            .aria_selected(is_shown)
            .child(face)
    }

    /// To the pages about the program itself.
    fn gear(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let is_shown = ITSELF.contains(&self.page);
        let (behind, on_it) = match (is_shown, colors.contrast) {
            (true, true) => (color(colors.chosen), colors.on_chosen),
            (true, false) => (color(colors.fill_hover), colors.text),
            _ => (gpui::transparent_black(), colors.faint),
        };
        let face = div()
            .size(rems(2.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(rems(0.56))
            .bg(behind)
            .when(!is_shown, |d| d.hover(|d| d.bg(color(colors.fill))))
            .child(icon(icons::settings, 1.15, color(on_it)));
        let name = Page::Settings.name().text();
        let key = Page::Settings.key();
        let tip = name.clone();
        // It stands apart from the list of pages, and so it is none of its tabs.
        let role = Role::Button;
        self.pressable(key.into(), role, name, None, cx, |this, window, cx| {
            this.go(Page::Settings, window, cx);
        })
        .occlude()
        .when(is_shown, |d| {
            d.aria_description(words::NOW_IS.with(&[&self.page.name().text()]))
        })
        .tooltip(self.tip(move || div().child(tip.clone()).into_any_element()))
        .child(face)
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
            let press = cx.listener(move |this, _: &(), window, cx| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                _ => {
                    if this.may_close(window, cx) {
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

    /// The pages about the program itself, of which one is shown.
    fn itself(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = ITSELF.iter().enumerate().map(|(n, page)| {
            let page = *page;
            let (key, name) = match page {
                Page::Settings => ("page-general", words::GENERAL.text()),
                _ => (page.key(), page.name().text()),
            };
            let kind = Kind::Tab(self.page == page);
            self.control(key, name, kind, None, cx, move |this, window, cx| {
                this.go(page, window, cx);
            })
            .aria_position_in_set(n)
        });
        let tabs = together(self.colors())
            .id("pages-itself")
            .role(Role::TabList)
            .aria_label(Page::Settings.name().text())
            .aria_size_of_set(ITSELF.len())
            .children(tabs.collect::<Vec<_>>());
        let row = div().flex_none().flex().justify_center();
        row.px(rems(PAGE)).pb(rems(0.9)).child(tabs)
    }

    /// The mark of an administrator, which is always to be seen (SM-REQ-107).
    fn administrator_view(&self) -> Option<impl IntoElement> {
        let colors = self.colors();
        self.elevated.then(|| {
            div().flex_none().px(rems(PAGE)).pb_2().child(
                div()
                    .px_3()
                    .py(rems(0.3))
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .rounded(rems(0.6))
                    .bg(color(colors.fill))
                    .when(colors.contrast, |d| {
                        d.border_1().border_color(color(colors.edge))
                    })
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(words_of("administrator", words::ADMINISTRATOR.text())),
                    )
                    .child(words_of(
                        "administrator-why",
                        words::ADMINISTRATOR_WHY.text(),
                    ))
                    .children(self.ends_although().then(|| {
                        let ends = words::ADMINISTRATOR_ENDS.text();
                        words_of("administrator-ends", ends)
                    })),
            )
        })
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
                .rounded(rems(0.75))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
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
                .px(rems(PAGE - 0.15))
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
                Page::Performance | Page::Overview if is_split => d.child(made),
                // As large as the window, and its list is scrolled by itself. In a small one the page is, too.
                Page::Processes | Page::Startup | Page::Services | Page::Links => d
                    .px(rems(PAGE))
                    .pb_4()
                    .child(div().min_h_full().flex().flex_col().child(made)),
                _ => d
                    .px(rems(PAGE))
                    .pb_4()
                    // History needs extra room for its details.
                    .child(
                        div()
                            .w_full()
                            .when(page != Page::History, |d| d.mx_auto())
                            .max_w(rems(match page {
                                Page::History => 76.,
                                _ => 46.,
                            }))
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
            Page::Overview => self.overview_page(window, cx),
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
            Question::Reader { .. } => (
                words::READER_ASK,
                words::READER_ASK_WHAT.text(),
                Some(words::READER_GO),
                words::READER_LATER,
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
                .p_3()
                .rounded(rems(0.6))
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
                .p_3()
                .rounded(rems(0.6))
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
        // The one the keyboard is at is the one that stands out.
        let reader = match &asking.question {
            Question::Reader { heat, is_there } => Some(self.reader_lines(*heat, *is_there, cx)),
            _ => None,
        };
        let is_offer = reader.is_some();
        let cancel = self.control(
            CANCEL,
            cancel.text(),
            if is_offer { Kind::Button } else { Kind::Main },
            Some(Region::Question),
            cx,
            |this, window, cx| this.cancel(window, cx),
        );
        // A key that was down before the question came up is no answer to it, not even this one (SM-REQ-515).
        let cancel = cancel.capture_key_down(|event, window, _| {
            if event.is_held && presses(&event.keystroke) {
                window.prevent_default();
            }
        });
        let is_harmless = matches!(
            asking.question,
            Question::Enable(_) | Question::CopyInfo(_) | Question::CopyCommand(_)
        );
        let answer = |name, word: Word, cx: &mut Context<Self>| {
            let is_other = name == OTHER;
            let (label, why) = match (&ending, &of_history) {
                (Some(ending), _) => (ending.confirm.clone(), ending.why_not.clone()),
                (None, Some(words)) => (words[2].clone(), None),
                (None, None) => (word.text(), None),
            };
            let kind = match why {
                Some(_) => Kind::Off,
                None if is_offer => Kind::Main,
                None if is_harmless => Kind::Button,
                None => Kind::Warns,
            };
            let region = Some(Region::Question);
            let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.confirm(is_other, window, cx)
            };
            let button = self.control(name, label, kind, region, cx, does);
            let button = match why {
                Some(why) => switched_off(button).aria_description(why),
                None => button,
            };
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
            Question::CopyCommand(of) => title.with(&[&of.name()]),
            Question::Enable(of) => title.with(&[&of.name()]),
            Question::History(_) => of_history
                .as_ref()
                .map_or_else(|| title.text(), |w| w[0].clone()),
            _ => title.text(),
        };
        let title = ending.as_ref().map_or(title, |e| e.title.clone());
        let whole = match is_offer {
            true => {
                let all = [
                    words::READER_ALL,
                    words::READER_ALL_WHAT,
                    words::READER_LINKS,
                    words::READER_LINKS_WHAT,
                    words::READER_ONLY,
                    words::READER_ONLY_WHAT,
                    super::heat::once(matches!(
                        asking.question,
                        Question::Reader { is_there: true, .. }
                    )),
                ];
                let all: Vec<_> = all.iter().map(|w| w.text().to_string()).collect();
                format!("{title} {what} {}", all.join(" "))
            }
            false => format!("{title} {what}"),
        };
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
            .w(rems(if is_ending { 38. } else { 27. }))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .flex()
            .flex_col()
            .map(|d| match is_ending {
                true => d.p_4().gap_2(),
                false => d.p_5().gap_4(),
            })
            .rounded(rems(1.25))
            .border_1()
            .border_color(color(if colors.contrast {
                colors.edge
            } else {
                colors.line
            }))
            .bg(color(colors.card))
            .shadow_xl()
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
                    .children(reader)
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

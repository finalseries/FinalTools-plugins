//! The window that comes up when the person is about to remove the plug-in (SM-REQ-133, 135, 737 to 740): what stays switched
//! off, and whether their data is to stay. Nothing is started for it but this: no log, no mark, nothing is written, and
//! until the person has said so nothing is deleted.

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, px, relative, rems, AnyElement, App, Bounds, Context, FocusHandle, KeyDownEvent, Pixels,
    Role, ScrollHandle, SharedString, Stateful, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};

use super::controls::{as_chosen, faced, round, Kind};
use super::heat::why_not;
use super::values::full;
use super::view::words_of;
use super::{presses, scroll_by, Armed, Down, Next, PageDown, PageUp, Previous, Up, READY};
use super::{Dismiss, End, Home};
use crate::disk::Folder;
use crate::frame::{middle, Screen};
use crate::heat::ask::Outcome;
use crate::heat::setup::listed_as;
use crate::mail::Mail;
use crate::metrics::outside::{Outside, LONG};
use crate::own_data;
use crate::processes::field::Part;
use crate::startup::left::{All, Left};
use crate::startup::table::place_name;
use crate::system::{self, Look, News};
use crate::theme::{color, display, font, palette, Palette};
use crate::words::{self, Word};

/// What cannot be deleted is named, up to so many.
const NAMED: usize = 20;

const KEEP: &str = "keep";
const DELETE: &str = "delete";
const CANCEL: &str = "cancel";
const REMOVE: &str = "remove";
const DONE: &str = "done";
const AGAIN: &str = "again";
const ANYWAY: &str = "anyway";

pub enum Letter {
    /// What stays switched off, and whether there is a service for the temperature of the processor.
    Found(All, bool),
    /// What gives the temperature of the processor was taken away, or not.
    HeatDone(Outcome),
    /// The data was deleted, but for these.
    Deleted(own_data::Left),
    Look,
    Show,
}

/// Whether the plug-in is to be removed. It is said once, and is the last thing of all.
type Answer = Box<dyn FnOnce(bool)>;

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Asking,
    /// The service and the driver for the temperature are on their way out, for which Windows asks the person.
    Cooling,
    /// They are still there, and why.
    HeatLeft(Outcome),
    Deleting,
    /// Something is left, which the person is told before the program goes.
    Left(own_data::Left),
}

pub struct Start {
    pub folder: Folder,
    pub shown_as: String,
    pub look: Look,
    pub mail: Mail<Letter>,
    pub answer: Answer,
    /// Takes what gives the temperature of the processor away. The window is the one Windows asks the person at.
    pub cools: fn(Option<isize>) -> Outcome,
}

pub struct Farewell {
    folder: Folder,
    shown_as: String,
    look: Look,
    mail: Mail<Letter>,
    answer: Option<Answer>,
    cools: fn(Option<isize>) -> Outcome,
    found: Option<All>,
    has_heat: bool,
    deletes: bool,
    step: Step,
    /// When an answer counts: it could be read by then. None as long as it was not drawn.
    ready: Option<Instant>,
    armed: Armed,
    controls: RefCell<HashMap<&'static str, FocusHandle>>,
    /// What the keyboard was at in the last frame.
    at: Option<&'static str>,
    scroll: ScrollHandle,
    dressed: Cell<Option<bool>>,
}

/// Opens it.
pub fn open(start: Start, cx: &mut App) {
    let usual = (600., 660.);
    let least = (420., 320.);
    let screens = system::screens();
    let only: Vec<Screen> = screens.iter().map(|(_, s)| *s).collect();
    let (bounds, display) = match middle(usual, least, &only) {
        Some((at, a)) => {
            let bounds = Bounds::new(
                gpui::point(px(a.x), px(a.y)),
                gpui::size(px(a.width), px(a.height)),
            );
            (bounds, Some(gpui::DisplayId::new(screens[at].0)))
        }
        None => {
            let size = gpui::size(px(usual.0), px(usual.1));
            (Bounds::centered(None, size, cx), None)
        }
    };
    #[cfg(not(feature = "trial"))]
    let focus = true;
    #[cfg(feature = "trial")]
    let focus = !crate::trial::wants("behind");
    let options = WindowOptions {
        focus,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some(words::REMOVE_TITLE.text()),
            ..Default::default()
        }),
        window_min_size: Some(gpui::size(px(least.0), px(least.1))),
        ..Default::default()
    };
    let opening = cx.open_window(options, |window, cx| {
        cx.new(|cx| Farewell::new(start, window, cx))
    });
    cx.spawn(async move |cx| {
        if opening.await.is_err() {
            // Without an answer FinalTools asks in its own words.
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

impl Farewell {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Farewell {
        let mut this = Farewell {
            folder: start.folder,
            shown_as: start.shown_as,
            look: start.look,
            mail: start.mail.clone(),
            answer: Some(start.answer),
            cools: start.cools,
            found: None,
            has_heat: false,
            deletes: false,
            step: Step::Asking,
            ready: None,
            armed: Armed::default(),
            controls: RefCell::default(),
            at: None,
            scroll: ScrollHandle::new(),
            dressed: Cell::new(None),
        };
        this.dress(window);
        this.shows_something_new(REMOVE, window, cx);
        if let Some(own) = system::handle(window) {
            let to = start.mail.clone();
            system::listen(own, move |news| {
                if matches!(news, News::Look) {
                    to.send(Letter::Look);
                }
            });
        }
        let own = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let may = own.update(cx, |this, cx| this.leaves(window, cx));
            may.unwrap_or(true)
        });
        let letters = start.mail;
        cx.spawn_in(window, async move |this, cx| loop {
            let letter = letters.next().await;
            let taken = this.update_in(cx, |this, window, cx| this.take(letter, window, cx));
            if taken.is_err() {
                return;
            }
        })
        .detach();
        this
    }

    fn colors(&self) -> Palette {
        palette(0, &self.look)
    }

    fn dress(&self, window: &mut Window) {
        window.set_rem_size(px(16. * self.look.text));
        let dark = self.colors().dark;
        if self.dressed.replace(Some(dark)) != Some(dark) {
            own_window::dress(window, dark, include_bytes!("../window.png"));
        }
    }

    fn take(&mut self, letter: Letter, window: &mut Window, cx: &mut Context<Self>) {
        match letter {
            Letter::Found(all, has_heat) => {
                self.found = Some(all);
                self.has_heat = has_heat;
                self.shows_something_new(REMOVE, window, cx);
            }
            Letter::HeatDone(outcome) if outcome.is_good() => self.go_on(window, cx),
            Letter::HeatDone(outcome) => {
                self.step = Step::HeatLeft(outcome);
                self.scroll.set_offset(gpui::Point::default());
                self.shows_something_new(AGAIN, window, cx);
            }
            Letter::Deleted(left) if left.is_empty() => self.say(true, window),
            Letter::Deleted(left) => {
                self.step = Step::Left(left);
                self.scroll.set_offset(gpui::Point::default());
                self.shows_something_new(DONE, window, cx);
            }
            Letter::Look => {
                self.look = Look::now();
                self.dress(window);
            }
            Letter::Show => {
                if let Some(own) = system::handle(window) {
                    system::bring_forward(own);
                }
                self.ready = self.ready.map(|_| Instant::now() + READY);
                self.armed = Armed::default();
            }
        }
        cx.notify();
    }

    /// It counts from when it can be seen: the second frame begins when the first is there.
    fn shows_something_new(
        &mut self,
        at: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ready = None;
        self.armed = Armed::default();
        window.focus(&self.handle(at, cx), cx);
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, _, _| this.is_drawn());
            cx.notify();
        });
    }

    fn is_drawn(&mut self) {
        self.ready.get_or_insert_with(|| Instant::now() + READY);
    }

    fn is_ready(&self) -> bool {
        self.ready.is_some_and(|at| Instant::now() >= at)
    }

    /// The last thing. The host ends the process then.
    fn say(&mut self, go: bool, window: &mut Window) {
        if let Some(answer) = self.answer.take() {
            answer(go);
        }
        window.remove_window();
    }

    /// The window is to close. Whether it does so at once.
    fn leaves(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.step {
            // The data is still there, and so is the plug-in.
            Step::Asking | Step::HeatLeft(_) => self.say(false, window),
            // The program goes all the same: the data is not there any more.
            Step::Left(_) => self.say(true, window),
            Step::Cooling | Step::Deleting => cx.notify(),
        }
        self.answer.is_none()
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let counts = self.armed.take() && self.is_ready() && self.found.is_some();
        if !counts || self.step != Step::Asking {
            return;
        }
        match self.has_heat {
            true => self.cool(window, cx),
            false => self.go_on(window, cx),
        }
    }

    /// First, while nothing else has been done: whoever does not agree can still think better of it all.
    fn cool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Cooling;
        let (mail, cools) = (self.mail.clone(), self.cools);
        let owner = system::handle(window).map(|own| own.0 as isize);
        std::thread::spawn(move || mail.send(Letter::HeatDone(cools(owner))));
        cx.notify();
    }

    /// An answer to what is left of the temperature.
    fn after_heat(&mut self, is_again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let counts = self.armed.take() && self.is_ready();
        if !counts || !matches!(self.step, Step::HeatLeft(_)) {
            return;
        }
        match is_again {
            true => self.cool(window, cx),
            false => self.go_on(window, cx),
        }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.deletes {
            return self.say(true, window);
        }
        self.step = Step::Deleting;
        let (mail, folder) = (self.mail.clone(), self.folder.clone());
        std::thread::spawn(move || mail.send(Letter::Deleted(own_data::delete(&folder))));
        cx.notify();
    }

    fn handle(&self, name: &'static str, cx: &mut App) -> FocusHandle {
        let mut controls = self.controls.borrow_mut();
        let handle = controls.entry(name).or_insert_with(|| cx.focus_handle());
        handle.clone()
    }

    fn focused(&self, window: &Window) -> Option<&'static str> {
        let controls = self.controls.borrow();
        let mut all = controls.iter();
        all.find(|(_, h)| h.is_focused(window)).map(|(n, _)| *n)
    }

    fn control(
        &self,
        name: &'static str,
        label: Word,
        kind: Kind,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Farewell, &mut Window, &mut Context<Farewell>) + 'static,
    ) -> Stateful<gpui::Div> {
        let colors = self.colors();
        let handle = self.handle(name, cx);
        let (does, to) = (Rc::new(does), handle.clone());
        let read = does.clone();
        let pressed = cx.listener(move |this, _: &(), window, cx| {
            let is_ready = this.is_ready();
            this.armed.at_once(is_ready);
            read(this, window, cx);
        });
        let role = match kind {
            Kind::Choice(_) => Role::RadioButton,
            _ => Role::Button,
        };
        div()
            .id(name)
            .role(role)
            .aria_label(label.text())
            .track_focus(&handle.tab_stop(true))
            .relative()
            .max_w_full()
            .p(rems(0.06))
            .rounded(rems(0.7))
            .border_2()
            .border_color(gpui::transparent_black())
            .focus(|d| d.border_color(color(colors.focus)))
            .cursor_pointer()
            // The press counts by when it began, and a key that is held down is not one.
            .capture_any_mouse_down(cx.listener(|this, event, _, _| {
                let is_ready = this.is_ready();
                this.armed.pointer_down(event, is_ready);
            }))
            .capture_any_mouse_up(cx.listener(|this, event, _, _| this.armed.pointer_up(event)))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, _| {
                let is_ready = this.is_ready();
                this.armed.key_down(event, is_ready);
                if event.is_held && presses(&event.keystroke) {
                    window.prevent_default();
                }
            }))
            .capture_key_up(cx.listener(|this, event, _, _| this.armed.key_up(event)))
            .on_click(cx.listener(move |this, _, window, cx| does(this, window, cx)))
            .on_a11y_action(Action::Click, move |_, window, cx| pressed(&(), window, cx))
            .on_a11y_action(Action::Focus, move |_, window, cx| window.focus(&to, cx))
            .child(match kind {
                Kind::Choice(is_chosen) => div()
                    .px(rems(0.3))
                    .py(rems(0.15))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(round(is_chosen, colors))
                    .child(label.text()),
                _ => faced(label.text(), kind, colors),
            })
            .when_some(as_chosen(kind), |d, chosen| d.aria_toggled(chosen.into()))
    }

    fn heading(&self, name: &'static str, words: SharedString) -> AnyElement {
        div()
            .id(name)
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(words.clone())
            .map(|d| match name {
                "title" => d
                    .font(display())
                    .text_size(rems(1.25))
                    .line_height(relative(1.35)),
                _ => d.pt_2(),
            })
            .font_weight(gpui::FontWeight::BOLD)
            .child(words)
            .into_any_element()
    }

    fn row(&self, n: usize, count: usize, left: &Left) -> AnyElement {
        let colors = self.colors();
        let place = place_name(left.origin);
        let mut notes = vec![SharedString::from(place)];
        notes.extend(note(left).map(Word::text));
        let notes = notes.join(&words::AND.text());
        let label = format!("{}{}{notes}", left.name.spoken(), words::AND.text());
        div()
            .id(("left", n))
            .role(Role::ListItem)
            .aria_label(label)
            .aria_position_in_set(n)
            .aria_size_of_set(count)
            .px_2()
            .py(rems(0.2))
            .when(n > 0, |d| d.border_t_1().border_color(color(colors.line)))
            .child(full(&vec![Part::Outside(left.name.clone())], colors))
            .child(
                div()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(SharedString::from(notes)),
            )
            .into_any_element()
    }

    fn line(&self, name: &'static str, words: SharedString) -> AnyElement {
        div().child(words_of(name, words)).into_any_element()
    }

    /// What is asked, and all that belongs to it. Each is a child of what is scrolled, so that it can be found there.
    fn asking(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = self.colors();
        let mut all = vec![self.heading("title", words::REMOVE_TITLE.text())];
        let Some(found) = &self.found else {
            all.push(self.line("reading", words::REMOVE_READING.text()));
            return all;
        };
        let count = found.items.len();
        if count > 0 {
            let what = words::REMOVE_STAY_OFF.with(&[&count.to_string()]);
            all.push(self.line("stay-off", what));
            let rows = found.items.iter().enumerate();
            let rows = rows.map(|(n, left)| self.row(n, count, left));
            let list = div()
                .id("stay-off-list")
                .role(Role::List)
                .aria_label(words::REMOVE_LIST.text())
                .flex_none()
                .px_2()
                .rounded(rems(0.875))
                .bg(color(colors.card))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.line))
                })
                .children(rows.collect::<Vec<_>>());
            all.push(list.into_any_element());
        }
        if found.has_more {
            all.push(self.line("has-more", words::REMOVE_HAS_MORE.text()));
        }
        if self.has_heat {
            all.push(self.line("heat", words::REMOVE_HEAT.text()));
        }
        all.push(self.heading("data", words::REMOVE_DATA.text()));
        let keep = words::REMOVE_KEEP_WHAT.with(&[&self.shown_as]);
        let choices = [
            (KEEP, words::REMOVE_KEEP, keep, false),
            (
                DELETE,
                words::REMOVE_DELETE,
                words::REMOVE_DELETE_WHAT.text(),
                true,
            ),
        ];
        for (name, label, what, deletes) in choices {
            let kind = Kind::Choice(self.deletes == deletes);
            let choice = self.control(name, label, kind, cx, move |this, _, cx| {
                this.deletes = deletes;
                cx.notify();
            });
            let what_of = div()
                .pl(rems(1.9))
                .text_xs()
                .text_color(color(colors.faint))
                .child(words_of(
                    SharedString::from(format!("{name}-what")),
                    what.clone(),
                ));
            let both = div()
                .flex_none()
                .flex()
                .flex_col()
                .child(div().flex().child(choice.aria_description(what)))
                .child(what_of);
            all.push(both.into_any_element());
        }
        all.push(self.line("others", words::REMOVE_OTHERS.text()));
        all
    }

    fn told_what_is_left(&self, left: &own_data::Left) -> Vec<AnyElement> {
        let mut all = vec![self.heading("title", words::REMOVE_LEFT.text())];
        let is_unsure = left.is_unsure;
        let left = &left.names;
        let what = words::REMOVE_LEFT_WHAT.with(&[&left.len().to_string(), &self.shown_as]);
        all.push(self.line("left-what", what));
        let named = left.iter().take(NAMED).enumerate().map(|(n, name)| {
            let name = match name.is_empty() {
                true => self.shown_as.clone(),
                false => Outside::of(name, LONG).shown(),
            };
            let id = SharedString::from(format!("left-{n}"));
            div().pl_4().child(words_of(id, name.into()))
        });
        all.push(
            div()
                .flex_none()
                .children(named.collect::<Vec<_>>())
                .into_any_element(),
        );
        if left.len() > NAMED {
            let more = (left.len() - NAMED).to_string();
            all.push(self.line("left-more", words::REMOVE_LEFT_MORE.with(&[&more])));
        }
        if is_unsure {
            all.push(self.line("left-unsure", words::REMOVE_LEFT_UNSURE.text()));
        }
        all
    }

    /// The choice the keyboard has come to is brought into sight. The answers always are.
    fn follow(&mut self, window: &Window) {
        let at = self.focused(window);
        if std::mem::replace(&mut self.at, at) == at {
            return;
        }
        let last = self.scroll.children_count();
        match at {
            Some(KEEP) if last > 2 => self.scroll.scroll_to_item(last - 3),
            Some(DELETE) if last > 2 => self.scroll.scroll_to_item(last - 2),
            _ => {}
        }
    }

    fn move_by(&self, by: impl Fn(Pixels) -> Pixels, cx: &mut Context<Self>) {
        scroll_by(&self.scroll, by);
        cx.notify();
    }
}

/// What else is to be known of one.
fn note(of: &Left) -> impl Iterator<Item = Word> {
    let there = match of.is_there {
        Some(true) => None,
        Some(false) => Some(words::REMOVE_GONE),
        None => Some(words::REMOVE_UNKNOWN),
    };
    let unsure = of.is_unsure.then_some(words::REMOVE_UNSURE);
    there.into_iter().chain(unsure)
}

impl Render for Farewell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        self.follow(window);
        let (inside, buttons) = match self.step.clone() {
            Step::Asking => {
                let cancel = self.control(
                    CANCEL,
                    words::CANCEL,
                    Kind::Button,
                    cx,
                    |this, window, _| this.say(false, window),
                );
                let is_known = self.found.is_some();
                // It is what the person came for, and where the keyboard is: Enter keeps the data (SM-REQ-133).
                let kind = match (is_known, self.deletes) {
                    (false, _) => Kind::Off,
                    (true, false) => Kind::Main,
                    (true, true) => Kind::Ends,
                };
                let remove = self.control(REMOVE, words::REMOVE, kind, cx, Farewell::remove);
                let remove = match is_known {
                    true => remove,
                    false => super::controls::switched_off(remove)
                        .aria_description(words::REMOVE_READING.text()),
                };
                (self.asking(cx), vec![cancel, remove])
            }
            Step::Cooling => (
                vec![self.line("cooling", words::REMOVE_HEAT_GOING.text())],
                Vec::new(),
            ),
            Step::HeatLeft(outcome) => {
                let why = why_not(outcome).unwrap_or_default();
                let inside = vec![
                    self.heading("title", words::REMOVE_HEAT_LEFT.text()),
                    self.line(
                        "heat-left",
                        words::REMOVE_HEAT_LEFT_WHAT.with(&[&why, &listed_as()]),
                    ),
                ];
                let buttons = [
                    (CANCEL, words::CANCEL, Kind::Button),
                    (ANYWAY, words::REMOVE_ANYWAY, Kind::Button),
                    (AGAIN, words::REMOVE_HEAT_AGAIN, Kind::Main),
                ];
                let buttons = buttons.map(|(name, label, kind)| {
                    self.control(name, label, kind, cx, move |this, window, cx| match name {
                        CANCEL => this.say(false, window),
                        _ => this.after_heat(name == AGAIN, window, cx),
                    })
                });
                (inside, buttons.into())
            }
            Step::Deleting => (
                vec![self.line("deleting", words::REMOVE_DELETING.text())],
                Vec::new(),
            ),
            Step::Left(left) => {
                let done = self.control(DONE, words::DONE, Kind::Main, cx, |this, window, _| {
                    this.say(true, window)
                });
                (self.told_what_is_left(&left), vec![done])
            }
        };
        let line = window.rem_size() * 3.;
        div()
            .id("farewell")
            .role(Role::Dialog)
            .aria_label(words::REMOVE_TITLE.text())
            .key_context("Farewell")
            .size_full()
            .flex()
            .flex_col()
            .bg(color(colors.paper))
            .text_color(color(colors.text))
            .font(font())
            .text_size(rems(0.8125))
            .line_height(relative(1.5))
            .on_action(cx.listener(|_, _: &Next, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &Previous, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                this.leaves(window, cx);
            }))
            .on_action(cx.listener(move |this, _: &Down, _, cx| this.move_by(|_| -line, cx)))
            .on_action(cx.listener(move |this, _: &Up, _, cx| this.move_by(|_| line, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.move_by(|h| -h * 0.8, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.move_by(|h| h * 0.8, cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.move_by(|_| px(1e6), cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.move_by(|_| px(-1e6), cx)))
            .child(
                div()
                    .id("text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(inside),
            )
            .child(
                div()
                    .flex_none()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(color(colors.line))
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .children(buttons),
            )
    }
}

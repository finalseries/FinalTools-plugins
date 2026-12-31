//! One process looked at closer: all that is known of it, or why something is not (SM-REQ-420). The fields are one stop of
//! the keyboard; from there each can be come to, read and copied.

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, px, rems, AnyElement, Bounds, Context, FontWeight, HighlightStyle, KeyDownEvent,
    MouseButton, Pixels, Role, ScrollHandle, SharedString, StyledText, Window,
};

use super::super::controls::Region;
use super::super::values::{named_quietly, spoken};
use super::super::view::words_of;
use super::super::{scroll_by, Down, End, Home, PageDown, PageUp, Shell, Up};
use super::{name_of_process, time_of};
use crate::metrics::outside::{mark, Outside};
use crate::processes::field::{cell, Cell, Field, Part, State, ALL};
use crate::processes::table::Of;
use crate::processes::{Entry, Found, Snapshot};
use crate::services::Key;
use crate::source::{Lack, Shown};
use crate::theme::color;
use crate::words::{self, Word};

/// How the names of the controls here begin.
pub const PREFIX: &str = "closer-";
/// The fields, among the controls.
pub const FIELDS: &str = "closer-fields";

/// What has become of the process, and when that was found, in milliseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Here,
    Ended(i64),
    /// One has its number, and it cannot be told whether it is the same.
    Unsure(i64),
}

pub struct Closer {
    pub of: Arc<Entry>,
    pub fate: Fate,
    /// The field the keyboard is at.
    pub at: usize,
    scroll: ScrollHandle,
    /// The one of its services the keyboard is at.
    pub service: RefCell<Option<Key>>,
    pub services: ScrollHandle,
}

impl Closer {
    pub fn new(of: Arc<Entry>) -> Closer {
        Closer {
            of,
            fate: Fate::Here,
            at: 0,
            scroll: ScrollHandle::new(),
            service: RefCell::default(),
            services: ScrollHandle::new(),
        }
    }

    /// It is always the same one, whoever has its number by now (SM-REQ-422).
    pub fn follow(&mut self, snapshot: &Snapshot) {
        if matches!(self.fate, Fate::Ended(_)) {
            return;
        }
        match snapshot.find(self.of.id()) {
            Found::There(of) => {
                self.of = of.clone();
                self.fate = Fate::Here;
            }
            Found::Gone => self.fate = Fate::Ended(snapshot.clock),
            Found::Unsure(_) if self.fate == Fate::Here => {
                self.of = Arc::new(self.of.without_now(Some(Lack::Unknown)));
                self.fate = Fate::Unsure(snapshot.clock);
            }
            Found::Unsure(_) => {}
        }
    }

    /// Nothing is known of any process, because of `lack` or since it is still to come.
    pub fn wait(&mut self, lack: Option<Lack>) {
        self.of = Arc::new(self.of.without_now(lack));
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.fate, Fate::Ended(_))
    }

    pub fn cell(&self, field: Field, cards: &[Outside]) -> Cell {
        cell(&self.of, field, cards, self.has_ended())
    }

    /// Where the field the keyboard is at is in the window.
    pub fn place(&self) -> Option<Bounds<Pixels>> {
        place_in(self.at, &self.scroll)
    }

    pub fn field(&self) -> Field {
        ALL[self.at]
    }
}

/// How high all that is known of one thing is at least.
pub const ROOM: f32 = 12.;

/// What Enter does with one of them.
type Enter = fn(&mut Shell, usize, &mut Window, &mut Context<Shell>);

/// A list of fields, whatever they are of.
#[derive(Clone, Copy)]
pub struct FieldList {
    /// How high it is at least, in lengths of the text.
    pub least: f32,
    /// Among the controls.
    pub name: &'static str,
    /// What a screen reader calls it.
    pub title: Word,
    pub count: fn(&Shell) -> usize,
    /// Which one the keyboard is at, and how they are scrolled. None when there are none.
    pub at: fn(&Shell) -> Option<(usize, &ScrollHandle)>,
    /// The keyboard goes to that one.
    pub go: fn(&mut Shell, usize),
    /// What Enter does at that one. Without this it does nothing.
    pub enter: Option<Enter>,
}

/// One of them.
pub struct OneField {
    pub key: SharedString,
    pub name: SharedString,
    pub what: Option<Word>,
    pub value: Cell,
    /// It may be very long.
    pub is_long: bool,
}

const LISTED: FieldList = FieldList {
    least: ROOM,
    name: FIELDS,
    title: words::DETAILS,
    count: |_| ALL.len(),
    at: |this| {
        let closer = this.processes.closer.as_ref()?;
        Some((closer.at, &closer.scroll))
    },
    go: |this, to| {
        if let Some(closer) = &mut this.processes.closer {
            closer.at = to;
            this.processes.moved.set(true);
        }
    },
    enter: None,
};

/// Where the field the keyboard is at is in the window.
pub fn place_in(at: usize, scroll: &ScrollHandle) -> Option<Bounds<Pixels>> {
    let mut place = scroll.bounds_for_item(at)?;
    place.origin += scroll.offset();
    // It may be longer than there is room for.
    Some(place.intersect(&scroll.bounds()))
}

/// The text with its marks, and where those are.
fn marked(of: &Outside) -> (String, Vec<Range<usize>>) {
    let (mut text, mut marks) = (String::new(), Vec::new());
    for (c, of) in of.letters() {
        let Some(of) = of else {
            text.push(c);
            continue;
        };
        let from = text.len();
        text.push_str(&mark(of));
        marks.push(from..text.len());
    }
    (text, marks)
}

/// Why something cannot be done with a text that is not there.
fn lacking(of: Shown<&Outside>, has_ended: bool) -> Option<SharedString> {
    match of {
        Shown::Reading | Shown::Unavailable(_) if has_ended => Some(State::Ended.whole()),
        Shown::Reading => Some(State::Reading.whole()),
        Shown::Unavailable(lack) => Some(State::Unavailable(lack).whole()),
        Shown::Value(of) => (of.is_empty()).then(|| words::COPY_COMMAND_NOTHING.text()),
    }
}

impl Shell {
    fn cards(&self) -> &[Outside] {
        let snapshot = self.processes.table.snapshot();
        snapshot.map_or(&[], |s| &s.cards)
    }

    pub(super) fn closer_cell(&self) -> Option<(Field, Cell)> {
        let closer = self.processes.closer.as_ref()?;
        let field = closer.field();
        Some((field, closer.cell(field, self.cards())))
    }

    fn go_to_field(
        &mut self,
        list: FieldList,
        to: impl Fn(usize) -> usize,
        cx: &mut Context<Self>,
    ) {
        let Some((at, scroll)) = (list.at)(self) else {
            return;
        };
        let to = to(at).min((list.count)(self).saturating_sub(1));
        scroll.scroll_to_item(to);
        (list.go)(self, to);
        cx.notify();
    }

    fn scroll_fields(
        &self,
        list: FieldList,
        by: impl Fn(Pixels) -> Pixels,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, scroll)) = (list.at)(self) {
            scroll_by(scroll, by);
            cx.notify();
        }
    }

    pub(super) fn closer_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let closer = self.processes.closer.as_ref()?;
        let colors = self.colors();
        let created = cell(&closer.of, Field::Created, &[], false);
        let fate = match closer.fate {
            Fate::Here => None,
            Fate::Ended(at) => Some(words::HAS_ENDED.with(&[&time_of(at)])),
            Fate::Unsure(at) => Some(words::IS_UNSURE.with(&[&time_of(at)])),
        };
        let fate = fate.map(|fate| {
            div()
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.danger))
                .text_color(color(colors.danger))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of("closer-fate", fate))
        });
        let name = name_of_process(&closer.of);
        let title = div()
            .id("closer-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(format!("{}{}{}", name, words::AND.text(), spoken(&created)))
            .flex()
            .flex_col()
            .child(
                self.in_full(&vec![
                    Part::Outside(closer.of.of.name.as_ref().clone()),
                    Part::Own(words::NUMBER_IS.with(&[&closer.of.id().pid.to_string()])),
                ])
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                self.in_full(&created)
                    .text_xs()
                    .text_color(color(colors.faint)),
            );
        Some(
            div()
                .id("closer")
                .role(Role::Group)
                .aria_label(words::DETAILS.text())
                .flex_1()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(color(colors.line))
                .bg(color(colors.card))
                .child(title)
                .children(fate)
                .child(self.closer_buttons(cx))
                .children(self.fields_view(window, cx))
                .children(self.services_view(window, cx))
                .into_any_element(),
        )
    }

    /// What can be done with it, or why it cannot.
    fn closer_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let of = self.processes.closer.as_ref().map(|c| c.of.clone());
        let has_ended = self
            .processes
            .closer
            .as_ref()
            .is_some_and(|c| c.has_ended());
        let mut buttons = Vec::new();
        let mut reasons = Vec::new();
        let command = of.as_ref().map(|of| of.text(|d| &d.command));
        match command.and_then(|of| lacking(of, has_ended)) {
            None => buttons.push(self.button(
                "closer-command",
                words::COPY_COMMAND.text(),
                Region::Page,
                cx,
                |this, window, cx| this.ask_or_copy_command(window, cx),
            )),
            Some(why) => reasons.push(words::COPY_COMMAND_NOT.with(&[&why])),
        }
        let path = of.as_ref().map(|of| of.text(|d| &d.path));
        match path.and_then(|of| lacking(of, has_ended)) {
            None => buttons.push(self.button(
                "closer-place",
                words::OPEN_PLACE.text(),
                Region::Page,
                cx,
                |this, _, cx| {
                    let of = this.processes.closer.as_ref().map(|c| c.of.clone());
                    if let Some(of) = of {
                        this.open_place(&of, cx);
                    }
                },
            )),
            Some(why) => reasons.push(words::OPEN_PLACE_NOT.with(&[&why])),
        }
        match self.parent() {
            Some(_) => buttons.push(self.button(
                "closer-parent",
                words::GO_TO_PARENT.text(),
                Region::Page,
                cx,
                |this, window, cx| this.go_to_parent(window, cx),
            )),
            None => {
                let why = words::NO_PARENT.text();
                reasons.push(words::GO_TO_PARENT_NOT.with(&[&why]));
            }
        }
        if let Some(of) = of {
            let of = Of::Process(of);
            buttons.extend(self.end_buttons("closer", &of, has_ended, cx));
        }
        buttons.push(self.button(
            "closer-copy",
            words::COPY_FIELD.text(),
            Region::Page,
            cx,
            |this, _, cx| this.copy_field(cx),
        ));
        buttons.push(self.button(
            "closer-close",
            words::CLOSE.text(),
            Region::Page,
            cx,
            |this, window, cx| this.close_closer(window, cx),
        ));
        let faint = color(self.colors().faint);
        let reasons = reasons.into_iter().enumerate().map(|(n, why)| {
            let why = words_of(format!("closer-not-{n}"), why);
            div().text_xs().text_color(faint).child(why)
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().flex_wrap().gap_1().children(buttons))
            .children(reasons)
    }

    fn fields_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let closer = self.processes.closer.as_ref()?;
        let fields = ALL.iter().map(|field| OneField {
            key: field.key().into(),
            name: field.name().text(),
            what: match matches!(field, Field::Description | Field::Company | Field::Version) {
                true => Some(words::CLAIMED),
                false => field.what(),
            },
            value: closer.cell(*field, self.cards()),
            is_long: *field == Field::Command,
        });
        self.fields_of(LISTED, fields.collect(), window, cx)
    }

    /// All that is known of one thing, one below the other. It is one stop of the keyboard.
    pub(in super::super) fn fields_of(
        &self,
        of: FieldList,
        fields: Vec<OneField>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (at, scroll) = (of.at)(self)?;
        let colors = self.colors();
        let (handle, mark) = self.controls.borrow_mut().part_in_page(of.name, cx);
        let handle = handle.tab_stop(self.is_reached(Some(Region::Page)));
        let is_focused = handle.is_focused(window);
        let fields = fields.into_iter().enumerate().map(|(n, field)| {
            let is_at = n == at;
            self.field_view(of, n, field, is_at, is_at && is_focused, cx)
        });
        let fields: Vec<_> = fields.collect();
        // What is marked is where the list is, and not what is in it.
        let list = div().id(of.name);
        Some(
            // However much is in it, it is no longer than the room there is, and makes the page no longer.
            div()
                .flex_1()
                .min_h(rems(of.least))
                .relative()
                .child(mark)
                .child(
                    list.role(Role::ListBox)
                        .aria_label(of.title.text())
                        .aria_size_of_set((of.count)(self))
                        .track_focus(&handle)
                        .absolute()
                        .inset_0()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .flex()
                        .flex_col()
                        .on_action(cx.listener(move |this, _: &Down, _, cx| {
                            this.go_to_field(of, |n| n + 1, cx);
                        }))
                        .on_action(cx.listener(move |this, _: &Up, _, cx| {
                            this.go_to_field(of, |n| n.saturating_sub(1), cx);
                        }))
                        .on_action(cx.listener(move |this, _: &Home, _, cx| {
                            this.go_to_field(of, |_| 0, cx);
                        }))
                        .on_action(cx.listener(move |this, _: &End, _, cx| {
                            this.go_to_field(of, |_| usize::MAX, cx);
                        }))
                        .on_action(cx.listener(move |this, _: &PageDown, _, cx| {
                            this.scroll_fields(of, |h| -h * 0.8, cx);
                        }))
                        .on_action(cx.listener(move |this, _: &PageUp, _, cx| {
                            this.scroll_fields(of, |h| h * 0.8, cx);
                        }))
                        // Enter is no button here, and does nothing to anything.
                        .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                            if e.keystroke.key != "enter" {
                                return;
                            }
                            cx.stop_propagation();
                            let at = (of.at)(this).map(|(at, _)| at);
                            if let (Some(enter), Some(at), false) = (of.enter, at, e.is_held) {
                                enter(this, at, window, cx);
                            }
                        }))
                        .border_1()
                        .border_color(color(colors.line))
                        .rounded_md()
                        .children(fields),
                ),
        )
    }

    fn field_view(
        &self,
        of: FieldList,
        n: usize,
        field: OneField,
        is_at: bool,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let OneField {
            key, what, value, ..
        } = &field;
        let what = *what;
        let name = field.name.clone();
        let said = words::IS.with(&[&name, &spoken(value)]);
        let come_to = cx.listener(move |this, _: &(), window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.focus_on(of.name, window, cx);
                this.go_to_field(of, |_| n, cx);
            }
        });
        let shown = match &value[..] {
            // It may be very long, and is one element for that reason.
            [Part::Outside(of)] if field.is_long && !of.is_empty() => {
                self.long_text(of).into_any_element()
            }
            _ => self.in_full(value).into_any_element(),
        };
        let option = div().id(key.clone()).role(Role::ListBoxOption);
        named_quietly(option, said.to_string())
            .aria_position_in_set(n)
            .aria_selected(is_at)
            .when_some(what, |d, what| d.aria_description(what.text()))
            .when(is_at, |d| d.aria_active_descendant())
            .on_a11y_action(Action::Focus, move |_, window, cx| {
                come_to(&(), window, cx);
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.focus_on(of.name, window, cx);
                    (of.go)(this, n);
                }),
            )
            .flex_none()
            .px_2()
            .py(rems(0.2))
            .border_2()
            .rounded_sm()
            .border_color(match is_focused {
                true => color(colors.focus),
                false => gpui::transparent_black(),
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .children(what.map(|what| div().min_w_0().child(what.text()))),
            )
            .child(shown)
            .into_any_element()
    }

    pub(in super::super) fn long_text(&self, of: &Outside) -> impl IntoElement {
        let colors = self.colors();
        let (text, marks) = marked(of);
        let style = HighlightStyle {
            background_color: Some(color(colors.hover)),
            underline: Some(gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(color(colors.edge)),
                wavy: false,
            }),
            ..Default::default()
        };
        let marks = marks.into_iter().map(|at| (at, style));
        let cut = Cell::from([Part::Own(words::CUT.text())]);
        div()
            .min_w_0()
            .child(StyledText::new(text).with_highlights(marks))
            .when(of.is_cut(), |d| {
                d.children(self.in_line(&cut, true, colors))
            })
    }
}
